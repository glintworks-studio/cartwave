//! Phase A spec §7 part 2 (T53): the exported NSF played by NSFPlay against
//! our render of the same file, to a stated tolerance (a release check on one
//! machine; internal tool, docs/nsfplay/NSFPLAY.md).
//!
//!   NSFPLAY_NSF2WAV=<path to nsf2wav> \
//!   cargo run --release -p ui --example nsfplay_compare -- <out dir> [project.chipdaw ...]
//!
//! NSFPlay is an external oracle: never built, linked or vendored here. Its
//! command-line renderer (`contrib/nsf2wav` in the NSFPlay repository, with a
//! `-o KEY=VALUE` option to set NSFPlay's own config keys; see the doc) is
//! found through `NSFPLAY_NSF2WAV`. Without it the tool says so and exits 0.
//!
//! For each project (default: the export corpus of `tests/engine6502.rs`):
//! export the NSF (`nsf::build` + `nsf::write_nsf`, as the export does), then
//! render it twice per view (the mix, then each channel the song plays alone):
//! - ours: the file's bytes in our NSF player (`nsf::Player`), each frame's
//!   writes into our emulator (`chip::synth::Synth`, output filter Off);
//! - NSFPlay: `nsf2wav` at 48 kHz mono, its filters off (LPF=0, HPF=256), its
//!   master volume at 64 (its DC, unfiltered, would clip 16 bits at 256),
//!   PLAY at 60.0988 Hz (`VSYNC_ADJUST=1`, our frame rate), no stop on
//!   silence or fade; a solo through its channel mask (`MASK`), ours
//!   through `Synth::set_mask` (the other channels' DAC inputs read 0 in both).
//!
//! The renders are aligned by cross-correlation (the mix's time map: a lag
//! and a drift, as NSFPlay runs PLAY at the header's 16,639 us and we at
//! 29,780.5 cycles; used for its solos too) and compared per NTSC frame:
//! - onsets: the frames where a note starts (level up >= 6 dB on the frame
//!   before, or pitch moved > 40 cents across the tick), on each solo: an
//!   onset with no counterpart within +-2 frames in the other render is
//!   `onset_absent` (gated); one the other render puts on a neighbouring
//!   frame counts in `onset_miss` only (the detector's frame boundary: APU
//!   envelope and length clocks run on the APU's own 240 Hz grid, not the
//!   frame tick, so a frame-level detector can't place them to the frame);
//! - pitch per note (pulses, triangle, VRC6) within +-1 cent: the mean
//!   period between rising crossings over the note's frames after its first;
//! - level per frame (RMS, the frame's mean removed) within +-1.0 dB per solo
//!   and +-1.5 dB on the mix, on frames above -40 dBFS, after one global
//!   gain (NSFPlay's output scale against ours: the median least-squares gain
//!   over every pulse 1 solo); "steady" frames leave out a frame on either
//!   side of a level step > 3 dB (sub-frame write timing differs: our player
//!   writes at the frame's start, NSFPlay's 6502 writes as PLAY runs);
//! - the null residual (both DC-blocked, aligned, least-squares gain),
//!   reported, not gated.
//!
//! Output: `<out>/results.tsv` (one row per project and view), `<out>/notes.tsv`
//! (per note: frame, cents), `<out>/frames/<project>.<view>.tsv` (per frame:
//! ours dB, NSFPlay dB, difference) and the renders as WAVs for analysis.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use chip::filter::FilterMode;
use chip::synth::Synth;
use chip::tables::CPU_HZ_NTSC;

const SR: f64 = 48_000.0;
const FRAME_CYCLES: f64 = 29_780.5;
const TAIL_S: f64 = 0.5;
const LOUD_DB: f64 = -40.0;
const TOL_SOLO_DB: f64 = 1.0;
const TOL_MIX_DB: f64 = 1.5;
const TOL_CENTS: f64 = 1.0;

/// The export corpus (crates/ui/tests/engine6502.rs: SONGS, VRC6_SONGS).
const CORPUS: [&str; 14] = [
    "docs/songs/v6/layout_0.chipdaw",
    "docs/batch4a/perf/piano_bench.chipdaw",
    "docs/polish2/songs/mockup_rows.chipdaw",
    "docs/batch4a/suites/old/batch3/at27_chopped.chipdaw",
    "docs/batch4a/suites/old/design/dp01_tapped.chipdaw",
    "docs/batch4a/suites/shots/fx_two.chipdaw",
    "docs/batch4a/suites/old/batch3/at22_out.chipdaw",
    "docs/songs/v6/layout_3.chipdaw",
    "docs/songs/v6/layout_4.chipdaw",
    "docs/songs/v9/scale_test.chipdaw",
    "docs/songs/v6/raw_volumes.chipdaw",
    "docs/batch4a/suites/b4a/b405_locked.chipdaw",
    "docs/songs/v9/v9_vrc6_presets.chipdaw",
    "docs/songs/v9/demo_band.chipdaw",
];

/// Our lanes: name, register ranges, NSFPlay's `MASK` bit, pitched.
type Channel = (&'static str, &'static [(u16, u16)], u32, bool);

const CHANNELS: [Channel; 8] = [
    ("p1", &[(0x4000, 0x4003)], 0, true),
    ("p2", &[(0x4004, 0x4007)], 1, true),
    ("tri", &[(0x4008, 0x400B)], 2, true),
    ("noise", &[(0x400C, 0x400F)], 3, false),
    ("dmc", &[(0x4010, 0x4013)], 4, false),
    ("v1", &[(0x9000, 0x9002)], 12, true),
    ("v2", &[(0xA000, 0xA002)], 13, true),
    ("saw", &[(0xB000, 0xB002)], 14, true),
];

fn frame_len() -> f64 {
    FRAME_CYCLES / CPU_HZ_NTSC * SR
}

/// The file through our NSF player into our emulator: INIT and the first
/// PLAY at cycle 0 (the editor's frame 0), then one PLAY per frame, each
/// frame's writes at its first cycle.
fn ours(file: &[u8], frames: usize, mask: u8) -> Vec<f32> {
    let mut pl = ui::nsf::Player::load(file).expect("our player loads the export");
    let mut s = Box::new(Synth::new(SR));
    s.set_vrc6(file[0x7B] & 1 != 0);
    s.set_filter(FilterMode::Off);
    for (i, b) in s.rom.iter_mut().enumerate() {
        *b = pl.peek(0xC000 + i as u16);
    }
    s.set_mask(mask);
    // The NSF player's reset (NSF page, NESdev wiki).
    for a in 0x4000..=0x4013u16 {
        s.write(a, 0);
    }
    s.write(0x4015, 0x0F);
    s.write(0x4017, 0x40);
    pl.init().expect("INIT");
    let mut pending: Vec<(u16, u8)> = pl.writes().to_vec();
    pl.play().expect("PLAY");
    pending.extend_from_slice(pl.writes());
    let mut out = vec![0f32; ((frames as f64 * frame_len()) + TAIL_S * SR) as usize];
    let mut k = 0usize;
    for chunk in out.chunks_mut(chip::blep::MAX_FRAMES) {
        let end = s.cycle_for_samples(chunk.len());
        loop {
            let at = chip::engine6502::frame_cycle(k);
            if at >= end || k >= frames {
                break;
            }
            s.run_until(at);
            for &(a, v) in &pending {
                s.write(a, v);
            }
            pl.play().expect("PLAY");
            pending = pl.writes().to_vec();
            k += 1;
        }
        s.render(chunk);
    }
    out
}

fn nsfplay(bin: &Path, nsf: &Path, wav: &Path, frames: usize, mask: u32) -> Result<Vec<f32>, String> {
    let ms = ((frames as f64 * frame_len() / SR + TAIL_S) * 1000.0).ceil() as u32;
    let o = Command::new(bin)
        .args(["-q", "-s", "48000", "-c", "1", "-t", "1", "-f", "0", "-l", &ms.to_string()])
        .args(["-o", "LPF=0", "-o", "HPF=256", "-o", "AUTO_STOP=0", "-o", "AUTO_DETECT=0", "-o", "MASTER_VOLUME=64", "-o", "VSYNC_ADJUST=1"])
        .args(["-o", &format!("MASK={mask}")])
        .arg(nsf)
        .arg(wav)
        .output()
        .map_err(|e| format!("{}: {e}", bin.display()))?;
    if !o.status.success() {
        return Err(format!("nsf2wav failed: {}", String::from_utf8_lossy(&o.stderr)));
    }
    read_wav16(wav)
}

fn read_wav16(p: &Path) -> Result<Vec<f32>, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    if b.len() < 12 || &b[0..4] != b"RIFF" {
        return Err(format!("{}: not a WAV", p.display()));
    }
    let mut i = 12;
    let mut ch = 1usize;
    while i + 8 <= b.len() {
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let d = &b[i + 8..(i + 8 + n).min(b.len())];
        if &b[i..i + 4] == b"fmt " {
            ch = u16::from_le_bytes([d[2], d[3]]) as usize;
            let (sr, bits) = (u32::from_le_bytes(d[4..8].try_into().unwrap()), u16::from_le_bytes([d[14], d[15]]));
            if sr != 48_000 || bits != 16 {
                return Err(format!("{}: {sr} Hz {bits}-bit, want 48 kHz 16-bit", p.display()));
            }
        } else if &b[i..i + 4] == b"data" {
            return Ok(d.chunks_exact(2 * ch).map(|f| i16::from_le_bytes([f[0], f[1]]) as f32 / 32768.0).collect());
        }
        i += 8 + n + (n & 1);
    }
    Err(format!("{}: no data", p.display()))
}

fn write_wav_f32(p: &Path, x: &[f32]) {
    let n = (x.len() * 4) as u32;
    let mut b = Vec::with_capacity(44 + x.len() * 4);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&(SR as u32).to_le_bytes());
    b.extend_from_slice(&(SR as u32 * 4).to_le_bytes());
    b.extend_from_slice(&4u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&n.to_le_bytes());
    for v in x {
        b.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(p, b).expect("write wav");
}

/// One-pole DC blocker at 5 Hz (as our filter Off), on a copy.
fn dc_block(x: &[f32]) -> Vec<f64> {
    let r = (-2.0 * std::f64::consts::PI * 5.0 / SR).exp();
    let (mut px, mut py) = (x.first().copied().unwrap_or(0.0) as f64, 0.0);
    x.iter()
        .map(|&v| {
            let y = v as f64 - px + r * py;
            px = v as f64;
            py = y;
            y
        })
        .collect()
}

/// Cross-correlation of `a[start..end]` with `b` shifted by each lag in
/// `lags`: the best lag, its sign and its normalised correlation.
fn xcorr(a: &[f64], b: &[f64], start: usize, end: usize, lags: std::ops::RangeInclusive<isize>) -> (isize, f64, f64) {
    let ea: f64 = a[start..end].iter().map(|v| v * v).sum();
    let (mut best, mut lag, mut sign, mut norm) = (0.0f64, 0isize, 1.0, 0.0);
    for l in lags {
        let (mut c, mut eb) = (0.0, 0.0);
        for (i, &x) in a.iter().enumerate().take(end).skip(start) {
            let j = i as isize + l;
            if j >= 0 && (j as usize) < b.len() {
                let y = b[j as usize];
                c += x * y;
                eb += y * y;
            }
        }
        if c.abs() > best {
            best = c.abs();
            lag = l;
            sign = c.signum();
            norm = if ea > 0.0 && eb > 0.0 { c.abs() / (ea * eb).sqrt() } else { 0.0 };
        }
    }
    (lag, sign, norm)
}

/// The time map from our samples to NSFPlay's: `j = lag + i * (1 + drift)`,
/// and the polarity. At the header's speed ($40FF = 16,639 us) NSFPlay's
/// frame is 29,780.04 of its CPU cycles, ours 29,780.5 (T-01): 0.7 samples
/// a second apart. `VSYNC_ADJUST=1` makes it play at 60.0988 Hz (29,780.53
/// cycles), so the drift left is small; it is still measured: the lag of
/// each 1 s block (searched +-50 ms for the first loud block, then +-1 ms
/// around the previous), and a least-squares line through the blocks that
/// correlate.
fn align(a: &[f64], b: &[f64]) -> (f64, f64, f64, usize) {
    let blk = SR as usize;
    let (mut pts, mut prev, mut sign) = (Vec::new(), None::<isize>, 1.0);
    let mut i = 0;
    while i + blk <= a.len() {
        if a[i..i + blk].iter().map(|v| v * v).sum::<f64>() / (blk as f64) > 1e-6 {
            let lags = match prev {
                None => -(0.05 * SR) as isize..=(0.05 * SR) as isize,
                Some(p) => p - 48..=p + 48,
            };
            let (l, sg, n) = xcorr(a, b, i, i + blk, lags);
            if n > 0.6 {
                if prev.is_none() {
                    sign = sg;
                }
                prev = Some(l);
                pts.push(((i + blk / 2) as f64, l as f64));
            }
        }
        i += blk;
    }
    if pts.len() < 2 {
        return (pts.first().map_or(0.0, |p| p.1), 0.0, sign, pts.len());
    }
    let n = pts.len() as f64;
    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f64>() / n, pts.iter().map(|p| p.1).sum::<f64>() / n);
    let sxx: f64 = pts.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let sxy: f64 = pts.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    (my - slope * mx, slope, sign, pts.len())
}

/// `b` read through the time map (linear interpolation), `len` samples.
fn warped(b: &[f64], lag: f64, drift: f64, sign: f64, len: usize) -> Vec<f64> {
    (0..len)
        .map(|i| {
            let t = i as f64 * (1.0 + drift) + lag;
            let j = t.floor();
            let f = t - j;
            let j = j as isize;
            if j >= 0 && ((j + 1) as usize) < b.len() {
                sign * (b[j as usize] * (1.0 - f) + b[j as usize + 1] * f)
            } else {
                0.0
            }
        })
        .collect()
}

/// Frame `k`'s analysis window: from a quarter frame before its tick, so a
/// write at the tick (ours) or a little after it (NSFPlay's 6502 runs PLAY
/// for up to a few thousand cycles) lands inside the same window.
fn window(k: usize, len: usize) -> (usize, usize) {
    let l = frame_len();
    let a = ((k as f64 - 0.25) * l).max(0.0) as usize;
    let b = (((k as f64 + 0.75) * l) as usize).min(len);
    (a.min(b), b)
}

/// Per frame: RMS with the window's mean removed, in dBFS. Where `per`
/// knows the frame's period, over whole periods from the window's start
/// (one period if longer than a frame): a partial period's RMS depends on
/// the phase, and free-running phases differ between emulators.
fn frame_db(x: &[f64], frames: usize, per: &[Option<f64>]) -> Vec<f64> {
    let l = frame_len();
    (0..frames)
        .map(|k| {
            let (a, mut b) = window(k, x.len());
            if let Some(p) = per.get(k).copied().flatten() {
                let n = if p > l { p } else { (l / p).floor() * p };
                b = (a + n.round() as usize).min(x.len());
            }
            if b <= a {
                return -200.0;
            }
            let s = &x[a..b];
            let m = s.iter().sum::<f64>() / s.len() as f64;
            let p = s.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / s.len() as f64;
            10.0 * p.max(1e-20).log10()
        })
        .collect()
}

/// The period (samples) of `x` from its rising crossings of its mean
/// (interpolated, with hysteresis): the mean of the intervals within 3 % of
/// their median.
/// Robust for pulses, the triangle and the saw (one rising crossing a
/// period), and exact over many periods; `None` under `min` intervals.
fn period(x: &[f64], min: usize) -> Option<f64> {
    if x.len() < 16 {
        return None;
    }
    let m = x.iter().sum::<f64>() / x.len() as f64;
    // Hysteresis: a crossing counts once the signal has been a quarter of
    // its RMS below the mean (a staircase's ringing crosses many times).
    let h = 0.25 * (x.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / x.len() as f64).sqrt();
    let mut up = Vec::new();
    let mut armed = false;
    for i in 1..x.len() {
        let (a, b) = (x[i - 1] - m, x[i] - m);
        if b < -h {
            armed = true;
        }
        if armed && a < 0.0 && b >= 0.0 {
            up.push((i - 1) as f64 + (-a) / (b - a));
            armed = false;
        }
    }
    if up.len() < min + 1 {
        return None;
    }
    let mut d: Vec<f64> = up.windows(2).map(|w| w[1] - w[0]).collect();
    let mut s = d.clone();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = s[s.len() / 2];
    d.retain(|v| (v / med - 1.0).abs() < 0.03);
    if d.len() < min || med < 4.0 {
        return None;
    }
    Some(d.iter().sum::<f64>() / d.len() as f64)
}

/// Per frame of one render, on pitched channels: the period over a window
/// of two frames from the frame's window start (low notes need the length).
fn periods(x: &[f64], db: &[f64]) -> Vec<Option<f64>> {
    let l = frame_len();
    (0..db.len())
        .map(|k| {
            if db[k] <= LOUD_DB {
                return None;
            }
            let (a, _) = window(k, x.len());
            let b = (a + (2.0 * l) as usize).min(x.len());
            period(&x[a..b], 1)
        })
        .collect()
}

/// Onset strength per frame: the level's rise on the frame before / 6 dB,
/// or the pitch's move across the tick / 40 cents, whichever is larger;
/// >= 1 can be a note start.
fn strength(db: &[f64], per: &[Option<f64>]) -> Vec<f64> {
    (0..db.len())
        .map(|k| {
            if k == 0 || db[k] <= LOUD_DB {
                return 0.0;
            }
            let up = (db[k] - db[k - 1].max(-120.0)) / 6.0;
            // The window before the tick (two frames, ending where frame k's
            // starts) is frame k - 2's.
            let moved = match (if k >= 2 { per[k - 2] } else { None }, per[k]) {
                (Some(a), Some(b)) => (1200.0 * (a / b).log2()).abs() / 40.0,
                _ => 0.0,
            };
            up.max(moved)
        })
        .collect()
}

/// Note starts: frames at or over the threshold that are their
/// neighbourhood's peak (+-1 frame).
fn onsets(s: &[f64]) -> Vec<usize> {
    (0..s.len()).filter(|&k| s[k] >= 1.0 && (k == 0 || s[k] >= s[k - 1]) && (k + 1 >= s.len() || s[k] > s[k + 1])).collect()
}

/// The onsets of `a` the other render doesn't have on the same frame: its
/// strongest frame within +-2 isn't this one, or is under half the
/// threshold. Each with the other's nearest strong frame's offset.
fn unmatched(oa: &[usize], sb: &[f64]) -> Vec<(usize, i32)> {
    oa.iter()
        .filter_map(|&k| {
            let lo = k.saturating_sub(2);
            let hi = (k + 2).min(sb.len() - 1);
            let m = (lo..=hi).max_by(|&i, &j| sb[i].partial_cmp(&sb[j]).unwrap()).unwrap();
            if m == k && sb[k] >= 0.5 {
                None
            } else {
                Some((k, if sb[m] >= 0.5 { m as i32 - k as i32 } else { 99 }))
            }
        })
        .collect()
}

/// Least-squares gain of `t` onto `o`.
fn ls(o: &[f64], t: &[f64]) -> f64 {
    let (a, b) = o.iter().zip(t).fold((0.0, 0.0), |(a, b), (x, y)| (a + x * y, b + y * y));
    if b > 0.0 {
        a / b
    } else {
        1.0
    }
}

/// The null residual (dB under ours): globally (the time map, one gain),
/// and locally (each 0.5 s block at its own best lag within +-32 samples,
/// the view's gain): free-running phases (the triangle's sequencer, a
/// pulse's divider) differ between emulators by design, so the local figure
/// says how close the waveforms are, the global one how close the files are.
fn null(o: &[f64], t: &[f64]) -> (f64, f64) {
    let g = ls(o, t);
    let s: f64 = o.iter().map(|v| v * v).sum();
    if s <= 0.0 {
        return (0.0, 0.0);
    }
    let e: f64 = o.iter().zip(t).map(|(a, b)| (a - g * b).powi(2)).sum();
    let blk = (SR / 2.0) as usize;
    let mut el = 0.0;
    let mut i = 0;
    while i < o.len() {
        let end = (i + blk).min(o.len());
        let mut best = f64::MAX;
        for l in -32isize..=32 {
            let mut r = 0.0;
            for (j, &a) in o.iter().enumerate().take(end).skip(i) {
                let q = j as isize + l;
                let b = if q >= 0 && (q as usize) < t.len() { t[q as usize] } else { 0.0 };
                r += (a - g * b).powi(2);
            }
            best = best.min(r);
        }
        el += best;
        i = end;
    }
    (10.0 * (e / s).max(1e-20).log10(), 10.0 * (el / s).max(1e-20).log10())
}

#[derive(Default)]
struct Row {
    project: String,
    view: String,
    frames: usize,
    lag: f64,
    drift: f64,
    loud: usize,
    over: usize,
    steady: usize,
    steady_over: usize,
    max_db: f64,
    max_steady_db: f64,
    mean_db: f64,
    onsets_ours: usize,
    onsets_theirs: usize,
    onset_miss: usize,
    onset_absent: usize,
    notes: usize,
    cents_max: f64,
    cents_over: usize,
    null_db: f64,
    null_local_db: f64,
    gain: f64,
}

/// One view's measurements before the global gain.
struct Measured {
    row: Row,
    dbo: Vec<f64>,
    dbt: Vec<f64>,
    tol: f64,
}

/// `renders`: ours, NSFPlay's (aligned); `kind`: pitched, level tolerance.
fn measure(name: &str, view: &str, renders: (&[f64], &[f64]), frames: usize, kind: (bool, f64), out: &Path, notes: &mut String) -> Measured {
    let ((o, t), (pitched, tol)) = (renders, kind);
    let none = vec![None; frames];
    let (dbo0, dbt0) = (frame_db(o, frames, &none), frame_db(t, frames, &none));
    let po = if pitched { periods(o, &dbo0) } else { none.clone() };
    let pt = if pitched { periods(t, &dbt0) } else { none.clone() };
    // Levels over whole periods of ours' period, the same window for both.
    let (dbo, dbt) = (frame_db(o, frames, &po), frame_db(t, frames, &po));
    let mut row = Row { project: name.into(), view: view.into(), frames, ..Default::default() };
    (row.null_db, row.null_local_db) = null(o, t);
    if view != "mix" {
        let (so, st) = (strength(&dbo, &po), strength(&dbt, &pt));
        let (oo, ot) = (onsets(&so), onsets(&st));
        let (uo, ut) = (unmatched(&oo, &st), unmatched(&ot, &so));
        row.onsets_ours = oo.len();
        row.onsets_theirs = ot.len();
        let mut miss: Vec<usize> = uo.iter().map(|m| m.0).chain(ut.iter().map(|m| m.0)).collect();
        miss.sort_unstable();
        miss.dedup();
        row.onset_miss = uo.len() + ut.len();
        row.onset_absent = uo.iter().chain(&ut).filter(|m| m.1 == 99).count();
        let _ = std::fs::write(out.join("frames").join(format!("{name}.{view}.onsets.tsv")), format!("ours\t{oo:?}\nnsfplay\t{ot:?}\nours_unmatched (frame, nsfplay's nearest offset; 99 = none)\t{uo:?}\nnsfplay_unmatched\t{ut:?}\n"));
        if pitched {
            // Per note (between our onsets): the period over its loud
            // frames after the first (the write lands inside it), up to 0.5 s.
            let l = frame_len();
            let mut ends = oo.clone();
            ends.push(frames);
            for w in ends.windows(2) {
                let (a, mut b) = (w[0], w[1]);
                while b > a && dbo[b - 1] <= LOUD_DB {
                    b -= 1;
                }
                if b < a + 2 {
                    continue;
                }
                let s0 = ((a as f64 + 0.75) * l) as usize;
                let s1 = (((b as f64 - 0.25) * l) as usize).min(s0 + SR as usize / 2).min(o.len());
                if s1 <= s0 {
                    continue;
                }
                let (Some(p_o), Some(p_t)) = (period(&o[s0..s1], 2), period(&t[s0..s1], 2)) else { continue };
                let c = 1200.0 * (p_o / p_t).log2();
                row.notes += 1;
                if c.abs() > row.cents_max.abs() {
                    row.cents_max = c;
                }
                if c.abs() > TOL_CENTS {
                    row.cents_over += 1;
                }
                let _ = writeln!(notes, "{name}\t{view}\t{a}\t{}\t{:.3}\t{:.3}\t{c:.3}", b - a, SR / p_o, SR / p_t);
            }
        }
    }
    Measured { row, dbo, dbt, tol }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(out) = args.first().map(PathBuf::from) else {
        eprintln!("usage: nsfplay_compare <out dir> [project.chipdaw ...]  (NSFPLAY_NSF2WAV=<nsf2wav>)");
        std::process::exit(2);
    };
    let bin = match std::env::var_os("NSFPLAY_NSF2WAV").map(PathBuf::from) {
        Some(b) if b.is_file() => b,
        Some(b) => {
            println!("skip: NSFPLAY_NSF2WAV = {} is not a file; nothing compared (docs/nsfplay/NSFPLAY.md builds it)", b.display());
            return;
        }
        None => {
            println!("skip: NSFPLAY_NSF2WAV is not set; nothing compared (docs/nsfplay/NSFPLAY.md builds NSFPlay's nsf2wav)");
            return;
        }
    };
    let keep_wavs = std::env::var_os("NSFPLAY_KEEP_WAVS").is_some();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let projects: Vec<PathBuf> = if args.len() > 1 { args[1..].iter().map(PathBuf::from).collect() } else { CORPUS.iter().map(|r| root.join(r)).collect() };
    std::fs::create_dir_all(out.join("frames")).expect("out dir");
    std::fs::create_dir_all(out.join("wav")).expect("out dir");

    let mut all: Vec<Measured> = Vec::new();
    let mut notes = String::from("project\tview\tframe\tloud_frames\tours_hz\tnsfplay_hz\tcents\n");
    for path in &projects {
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let p = ui::file::load(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let b = ui::nsf::build(&p).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let meta = ui::nsf::Meta { title: name.clone(), artist: "Cartwave".into(), copyright: "2026".into() };
        let file = ui::nsf::write_nsf(&b.image, &meta);
        let nsf = out.join("wav").join(format!("{name}.nsf"));
        std::fs::write(&nsf, &file).expect("write nsf");
        let frames = b.driver.len();
        let used: Vec<usize> = (0..8)
            .filter(|&c| b.driver.iter().flatten().any(|&(a, _)| CHANNELS[c].1.iter().any(|&(lo, hi)| (lo..=hi).contains(&a))))
            .filter(|&c| c != 4 || b.image.samples > 0 || b.driver.iter().flatten().any(|&(a, v)| a == 0x4011 && v != 0))
            .collect();
        let mix_o = dc_block(&ours(&file, frames, 0));
        let wav = |v: &str| out.join("wav").join(format!("{name}.{v}.nsfplay.wav"));
        let mix_t = dc_block(&nsfplay(&bin, &nsf, &wav("mix"), frames, 0).unwrap_or_else(|e| panic!("{name}: {e}")));
        let (lag, drift, sign, blocks) = align(&mix_o, &mix_t);
        let len = mix_o.len();
        println!("{name}: {frames} frames; NSFPlay = ours at {lag:.1} samples + {:.3} samples/s ({blocks} blocks), polarity {sign}; channels {}", drift * SR, used.iter().map(|&c| CHANNELS[c].0).collect::<Vec<_>>().join(","));
        let mut views: Vec<(&str, usize)> = vec![("mix", usize::MAX)];
        views.extend(used.iter().map(|&c| (CHANNELS[c].0, c)));
        for (vn, c) in views {
            let (o, t, pitched, tol) = if c == usize::MAX {
                (mix_o.clone(), warped(&mix_t, lag, drift, sign, len), false, TOL_MIX_DB)
            } else {
                let (_, _, bit, pitched) = CHANNELS[c];
                let o = dc_block(&ours(&file, frames, !(1u8 << c)));
                let t = dc_block(&nsfplay(&bin, &nsf, &wav(vn), frames, 0x00FF_FFFF & !(1u32 << bit)).unwrap_or_else(|e| panic!("{name} {vn}: {e}")));
                (o, warped(&t, lag, drift, sign, len), pitched, TOL_SOLO_DB)
            };
            if keep_wavs {
                write_wav_f32(&out.join("wav").join(format!("{name}.{vn}.ours.wav")), &o.iter().map(|&x| x as f32).collect::<Vec<_>>());
                write_wav_f32(&out.join("wav").join(format!("{name}.{vn}.nsfplay_aligned.wav")), &t.iter().map(|&x| x as f32).collect::<Vec<_>>());
            }
            let mut m = measure(&name, vn, (&o, &t), frames, (pitched, tol), &out, &mut notes);
            (m.row.lag, m.row.drift) = (lag, drift * SR);
            all.push(m);
        }
    }

    // The global gain: NSFPlay's output scale against ours, one number for
    // every view: the median, over every pulse 1 solo's loud frames, of
    // ours minus NSFPlay (dB). Pulse 1 alone is the mixer's simplest case.
    let mut diffs: Vec<f64> = all.iter().filter(|m| m.row.view == "p1").flat_map(|m| m.dbo.iter().zip(&m.dbt).filter(|(o, _)| **o > LOUD_DB).map(|(o, t)| o - t).collect::<Vec<_>>()).collect();
    if diffs.is_empty() {
        diffs.push(0.0);
    }
    diffs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let gdb = diffs[diffs.len() / 2];
    println!("global gain (NSFPlay -> ours): {gdb:+.3} dB, the median of {} pulse 1 frames", diffs.len());

    let mut t = String::from("project\tview\tframes\tlag_samples\tdrift_samples_per_s\tloud_frames\tlevel_over\tlevel_max_db\tlevel_mean_db\tsteady_frames\tsteady_over\tsteady_max_db\tonsets_ours\tonsets_nsfplay\tonset_miss\tonset_absent\tnotes\tcents_max\tcents_over\tnull_db\tnull_local_db\tgain_db\tverdict\n");
    for m in &mut all {
        let (dbo, dbt, r) = (&m.dbo, &m.dbt, &mut m.row);
        r.gain = gdb;
        let mut ft = String::from("frame\tours_db\tnsfplay_db\tdiff_db\tsteady\n");
        let mut sum = 0.0;
        for k in 0..r.frames {
            let d = dbt[k] + gdb - dbo[k];
            let step = |i: usize, j: usize| (dbo[i] - dbo[j]).abs() > 3.0;
            let steady = (k == 0 || !step(k, k - 1)) && (k + 1 >= r.frames || !step(k, k + 1));
            let _ = writeln!(ft, "{k}\t{:.3}\t{:.3}\t{d:.3}\t{}", dbo[k], dbt[k] + gdb, steady as u8);
            if dbo[k] <= LOUD_DB {
                continue;
            }
            r.loud += 1;
            sum += d;
            if d.abs() > r.max_db.abs() {
                r.max_db = d;
            }
            r.over += (d.abs() > m.tol) as usize;
            if steady {
                r.steady += 1;
                if d.abs() > r.max_steady_db.abs() {
                    r.max_steady_db = d;
                }
                r.steady_over += (d.abs() > m.tol) as usize;
            }
        }
        r.mean_db = if r.loud > 0 { sum / r.loud as f64 } else { 0.0 };
        std::fs::write(out.join("frames").join(format!("{}.{}.tsv", r.project, r.view)), ft).expect("write frames");
        // The gate: steady frames' levels, onsets the other render lacks
        // altogether (a +-1 frame disagreement of the detector is counted in
        // onset_miss, not gated: see the doc), pitch per note.
        let ok = r.steady_over == 0 && r.onset_absent == 0 && r.cents_over == 0;
        let _ = writeln!(
            t,
            "{}\t{}\t{}\t{:.1}\t{:.3}\t{}\t{}\t{:.2}\t{:.2}\t{}\t{}\t{:.2}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{}\t{:.1}\t{:.1}\t{:.3}\t{}",
            r.project, r.view, r.frames, r.lag, r.drift, r.loud, r.over, r.max_db, r.mean_db, r.steady, r.steady_over, r.max_steady_db, r.onsets_ours, r.onsets_theirs, r.onset_miss, r.onset_absent, r.notes, r.cents_max, r.cents_over, r.null_db, r.null_local_db, r.gain, if ok { "pass" } else { "miss" }
        );
    }
    std::fs::write(out.join("results.tsv"), &t).expect("write results");
    std::fs::write(out.join("notes.tsv"), &notes).expect("write notes");
    print!("{t}");
}
