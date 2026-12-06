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
//!   Ours is heard through NSFPlay's own output path (its rate converter,
//!   `rconv_taps`), which NSFPlay can't turn off.
//!
//! The renders are aligned by cross-correlation (the mix's time map: a lag
//! and a drift, used for its solos too; NSFPlay's render read through it by
//! windowed-sinc interpolation) and compared per NTSC frame. The detector is
//! driven by the registers (the driver's writes, the same bytes both players
//! run), measured at sample resolution in both renders:
//! - onsets: the frames whose registers start a note (a note-start register,
//!   the channel turned on, the register volume up >= 6 dB, or a held new
//!   period > 40 cents away); each render's start in samples (a level rise
//!   passing halfway in dB, or the first interval at the new period). Gated:
//!   `onset_absent` (one render starts, the other doesn't) and `onset_miss`
//!   (both start, more than half a frame apart; after a pitch change plus
//!   the longer period, as crossings place a start only to the period);
//! - pitch (pulses, triangle, VRC6) within +-1 cent: over each stretch of
//!   frames with one register period (no sweep), loud in both, the period
//!   near the register's where each render best matches itself, refined over
//!   up to 256 periods; ours against NSFPlay's, each also against the register;
//! - level per frame (RMS, the frame's mean removed; on pitched solos over
//!   whole register periods) within +-1.0 dB per solo and +-1.5 dB on the
//!   mix (the mix's level: the power sum of its solos', in each emulator),
//!   on frames above -40 dBFS, after one global gain (NSFPlay's output
//!   scale against ours: the median over every pulse 1 solo); "steady" frames
//!   leave out a frame on either side of a level step > 3 dB (where a step
//!   falls inside a frame still differs: the frame counter's quarter frames,
//!   the VRC6 period write; docs/nsfplay/NSFPLAY.md §6);
//! - the null residual (both DC-blocked, aligned, least-squares gain),
//!   reported, not gated;
//! - each mix against the power sum of its solos, both emulators (T69):
//!   `powersum.tsv`, reported, not gated.
//!
//! Output: `<out>/results.tsv` (one row per project and view), `<out>/notes.tsv`
//! (per stretch of one register period: Hz, cents), `<out>/powersum.tsv`,
//! `<out>/frames/<project>.<view>.tsv` (per frame: ours dB, NSFPlay dB,
//! difference), `.onsets.tsv` (per note start: each render's start in
//! samples from the tick), `<project>.writes.tsv` (the driver's writes),
//! `<project>.powersum.tsv`, and with `NSFPLAY_KEEP_WAVS` the renders.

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
/// The shortest stretch measured for pitch: on a one-frame stretch (a
/// 0.5-frame window, 400 samples) the estimator's own spread against the
/// exact register period, on our render, is +-1.1 cents (p95 of 8,250); from
/// two frames (1,000 samples) +-0.4. Shorter stretches can't resolve 1 cent
/// and are counted in `pitch_skipped`.
const MIN_PITCH_SAMPLES: usize = 600;
/// The noise timer's periods (NTSC, CPU cycles), by `$400E`'s low nibble.
const NOISE_PERIODS: [f64; 16] = [4.0, 8.0, 16.0, 32.0, 64.0, 96.0, 128.0, 160.0, 202.0, 254.0, 380.0, 508.0, 762.0, 1016.0, 2034.0, 4068.0];
/// T100 (the owner's 2026-12-06): slow noise is judged over several frames.
/// A noise frame whose level window holds fewer LFSR steps than this is
/// judged over the frames around it (same period, noise on, loud) until the
/// window holds this many: a window's level depends on how many of its random
/// bits are ones, and the two emulators' LFSRs sit at different points of the
/// sequence. Chosen from the LFSR alone, before any comparison
/// (T100, a simulation of the 15-bit LFSR: between two independent points of the long
/// sequence the window's level differs by more than 0.45 dB 1.2% of the time
/// at 128 steps, 18% at 24, 65% at 6). At most `GROUP_MAX_HALF` frames each side.
const GROUP_NOISE_STEPS: f64 = 128.0;
/// T100: a pitched frame whose register period moves (a new period at this
/// tick, or the pulse sweep on) is judged over the moving frames around it,
/// this many each side (five frames): its window holds a pitch that changes
/// at a different moment in each player (NSFPlay's 6502 writes as PLAY runs).
const GROUP_PITCH_HALF: usize = 2;
const GROUP_MAX_HALF: usize = 12;
/// T53d: the longest run of LFSR steps with the noise muted (bit 0 set): 15
/// in either mode (a simulation of both feedback taps). A noise note's start
/// in a render can wait this many steps for its first sounding bit.
const NOISE_MUTED_RUN: f64 = 15.0;
/// T53d: a noise note's start is looked for, and its rise measured, over at
/// least this many LFSR steps after the tick (at least a frame).
const NOISE_ONSET_STEPS: f64 = 16.0;
/// T53d (the owner's 2026-12-06 decision d-2026-12-06-13): NSFPlay scales
/// its triangle/noise/DMC table by 0.95 against NESdev's published mixer
/// formula (xgm `NES_DMC::InitializeTNDTable`); the comparison undoes it by
/// default, `NSFPLAY_TND_DB=0` keeps NSFPlay's own. 20 log10(1/0.95) dB.
fn tnd_undo_db() -> f64 {
    -20.0 * 0.95f64.log10()
}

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

/// NSFPlay's output path (xgm `RateConverter`, `QUALITY` 10): the chip
/// point-sampled at 10 x 48 kHz, each output sample a 21-tap Hamming window
/// (M = 10, normalised, its taps quantised to 16 bits as NSFPlay does) over
/// the 480 kHz samples, every tenth kept. No sinc: the window alone is the
/// low-pass (-0.8 dB at 8 kHz, -4.9 dB at 19.5 kHz) and lets through what
/// aliases. It can't be turned off in NSFPlay, so ours goes through it too:
/// the comparison hears what NSFPlay outputs (T53, the owner's 2026-12-05c).
const OVERSAMPLE: usize = 10;

fn rconv_taps() -> [f64; OVERSAMPLE + 1] {
    let m = OVERSAMPLE as f64;
    let w = |n: usize| 0.54 + 0.46 * (std::f64::consts::PI * n as f64 / m).cos();
    let gain = w(0) + 2.0 * (1..=OVERSAMPLE).map(w).sum::<f64>();
    let mut h = [0.0; OVERSAMPLE + 1];
    for (n, v) in h.iter_mut().enumerate() {
        *v = (w(n) / gain * 65_536.0).trunc() / 65_536.0;
    }
    h
}

/// Which output path our render takes: NSFPlay's (the default, above), or
/// with `NSFPLAY_OURS_PATH=blep48k` our own band-limited 48 kHz output, as
/// the editor plays it (Run 11's method, kept to reproduce its numbers).
fn ours_through_rconv() -> bool {
    std::env::var("NSFPLAY_OURS_PATH").map_or(true, |v| v != "blep48k")
}

/// The file through our NSF player into our emulator: INIT before the song's
/// time (its writes at cycle 0), then PLAY at each frame's tick (the
/// editor's frame times), each write at the cycle our 6502 makes it (T53e;
/// until T53d every write at the tick). Through NSFPlay's output path
/// (`rconv_taps`) unless `ours_through_rconv` says otherwise: our emulator
/// rendered at 480 kHz (its own band-limited steps, flat far past 24 kHz),
/// then NSFPlay's window and decimation, which pass the 24-240 kHz content's
/// aliases as NSFPlay's do. NSFPlay point-samples at 480 kHz; what that
/// folds from above 240 kHz is a few tenths of a percent of a pulse's power.
/// (Point-sampling ours, `Synth::band_limited` off, loses time at 480 kHz:
/// tens of cents off; not used.) The editor's own sound is untouched.
///
/// `detune`: the tool's planted pitch fault (T53d, `NSFPLAY_PLANT=<view>:pitch`):
/// channel `c`'s timer period written one semitone up (`(t + 1) / 2^(1/12)`),
/// the low byte on each period write, the high bits only when the driver
/// writes the high register itself (so no extra note starts).
fn ours(file: &[u8], frames: usize, mask: u8, detune: Option<usize>) -> Vec<f32> {
    let rconv = ours_through_rconv();
    let os = if rconv { OVERSAMPLE } else { 1 };
    let mut pl = ui::nsf::Player::load(file).expect("our player loads the export");
    let mut s = Box::new(Synth::new(SR * os as f64));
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
    let mut shadow = [0u8; 2];
    // T53e: each write at the CPU cycle our 6502 makes it, INIT from cycle 0
    // and each PLAY from its frame's tick (as `nsf::render` plays the file,
    // and as NSFPlay's 6502 does), not every write at the tick: a write's
    // place inside the frame moves when a note starts against the frame
    // counter's quarter frame and how much of a frame hears the old volume.
    let mut queue: std::collections::VecDeque<(u64, u16, u8)> = Default::default();
    let mut play_until = |s: &mut Synth, queue: &mut std::collections::VecDeque<(u64, u16, u8)>, end: u64| {
        while let Some(&(at, a, v)) = queue.front() {
            if at >= end {
                break;
            }
            s.run_until(at);
            match detune.and_then(|c| detune_write(c, &mut shadow, a, v)) {
                Some(ws) => ws.iter().for_each(|&(a, v)| s.write(a, v)),
                None => s.write(a, v),
            }
            queue.pop_front();
        }
    };
    let n = ((frames as f64 * frame_len()) + TAIL_S * SR) as usize;
    let mut hi = vec![0f32; n * os + OVERSAMPLE];
    let mut k = 0usize;
    for chunk in hi.chunks_mut(chip::blep::MAX_FRAMES) {
        let end = s.cycle_for_samples(chunk.len());
        loop {
            let at = chip::engine6502::frame_cycle(k);
            if at >= end || k >= frames {
                break;
            }
            play_until(&mut s, &mut queue, at);
            s.run_until(at);
            // INIT as NSFPlay runs it (and the NSF page allows): before the
            // song's time, its writes at cycle 0; PLAY 0 from the tick, so
            // the frame counter's quarter frames fall where NSFPlay's do
            // against every PLAY (its frame counter starts with PLAY 0).
            let mut from = 0;
            if k == 0 {
                from = pl.init().expect("INIT") as u64;
                queue.extend(pl.writes().iter().map(|&(a, v)| (0, a, v)));
            }
            pl.play().expect("PLAY");
            queue.extend(pl.write_cycles().iter().zip(pl.writes()).map(|(&c, &(a, v))| (c - from, a, v)));
            k += 1;
        }
        play_until(&mut s, &mut queue, end);
        s.render(chunk);
    }
    if !rconv {
        hi.truncate(n);
        return hi;
    }
    let h = rconv_taps();
    (0..n)
        .map(|j| {
            let c = j * OVERSAMPLE;
            let x = |i: isize| hi.get((c as isize + i).max(0) as usize).copied().unwrap_or(0.0) as f64;
            let mut v = h[0] * x(0);
            for (i, w) in h.iter().enumerate().skip(1) {
                v += w * (x(i as isize) + x(-(i as isize)));
            }
            v as f32
        })
        .collect()
}

/// The planted pitch fault's writes for one driver write (`ours`'s `detune`):
/// `None` if the write isn't channel `c`'s period. `shadow`: the driver's own
/// low byte and high register.
fn detune_write(c: usize, shadow: &mut [u8; 2], a: u16, v: u8) -> Option<Vec<(u16, u8)>> {
    let (lo, hi, bits) = match c {
        0 => (0x4002, 0x4003, 7u16),
        1 => (0x4006, 0x4007, 7),
        2 => (0x400A, 0x400B, 7),
        5 => (0x9001, 0x9002, 15),
        6 => (0xA001, 0xA002, 15),
        7 => (0xB001, 0xB002, 15),
        _ => return None,
    };
    if a != lo && a != hi {
        return None;
    }
    shadow[(a == hi) as usize] = v;
    let t = shadow[0] as u16 | ((shadow[1] as u16 & bits) << 8);
    let d = (((t as f64 + 1.0) / 2f64.powf(1.0 / 12.0)).round() as u16).saturating_sub(1);
    let mut w = vec![(lo, (d & 0xFF) as u8)];
    if a == hi {
        w.push((hi, (v & !(bits as u8)) | ((d >> 8) as u8 & bits as u8)));
    }
    Some(w)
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
    // T53e: the first lag and the polarity from up to 8 s from the first
    // loud block on, not from one second: on a song that repeats one bar
    // (dp01_tapped) one second also matches a beat away, inverted.
    let loud = |i: usize| a[i..i + blk].iter().map(|v| v * v).sum::<f64>() / (blk as f64) > 1e-6;
    if let Some(s) = (0..a.len().saturating_sub(blk)).step_by(blk).find(|&i| loud(i)) {
        let e = (s + 8 * blk).min(a.len());
        let (l, sg, n) = xcorr(a, b, s, e, -(0.05 * SR) as isize..=(0.05 * SR) as isize);
        if n > 0.6 {
            (prev, sign) = (Some(l), sg);
        }
    }
    let mut i = 0;
    while i + blk <= a.len() {
        if loud(i) {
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

/// `b` read through the time map, `len` samples, by windowed-sinc
/// interpolation (64 taps, Blackman window, cut off at 22 kHz; 1024 phases).
/// Linear interpolation, as first written, is itself a low-pass where the
/// map's fraction is near a half sample (-3 dB at 12 kHz, -10 dB near
/// 20 kHz at a half sample): it took level off NSFPlay's high-frequency
/// content, the noise most (T70).
fn warped(b: &[f64], lag: f64, drift: f64, sign: f64, len: usize) -> Vec<f64> {
    const HALF: isize = 32;
    const PHASES: usize = 1024;
    let fc = 22_000.0 / SR;
    let taps = (2 * HALF) as usize;
    let mut table = vec![0.0f64; (PHASES + 1) * taps];
    for ph in 0..=PHASES {
        let f = ph as f64 / PHASES as f64;
        let row = &mut table[ph * taps..(ph + 1) * taps];
        let mut sum = 0.0;
        for (i, v) in row.iter_mut().enumerate() {
            // Tap i is sample j - HALF + 1 + i; its distance from t.
            let x = (i as isize - HALF + 1) as f64 - f;
            let sinc = if x.abs() < 1e-12 { 2.0 * fc } else { (2.0 * std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * x) };
            let u = (x + HALF as f64) / (2.0 * HALF as f64);
            let w = if (0.0..=1.0).contains(&u) { 0.42 - 0.5 * (2.0 * std::f64::consts::PI * u).cos() + 0.08 * (4.0 * std::f64::consts::PI * u).cos() } else { 0.0 };
            *v = sinc * w;
            sum += *v;
        }
        row.iter_mut().for_each(|v| *v /= sum);
    }
    (0..len)
        .map(|i| {
            let t = i as f64 * (1.0 + drift) + lag;
            let j = t.floor();
            let ph = ((t - j) * PHASES as f64).round() as usize;
            let j = j as isize;
            let first = j - HALF + 1;
            if first < 0 || first + taps as isize > b.len() as isize {
                return 0.0;
            }
            let row = &table[ph * taps..(ph + 1) * taps];
            sign * row.iter().zip(&b[first as usize..first as usize + taps]).map(|(w, x)| w * x).sum::<f64>()
        })
        .collect()
}

/// Per frame: RMS with the window's mean removed, in dBFS, from a fifth of a
/// frame after the tick to the next tick: after both players' writes (each
/// as its 6502 runs PLAY, within ~0.03 frame of the tick in this corpus), so
/// a frame's level is the frame's registers' level in both. Where `per` knows
/// the frame's period: up to 0.8 frame, the level per cycle of that period
/// over the window (`cycle_db`, T53e); longer, one whole period from the
/// window's start. A partial period's RMS depends on the phase, and
/// free-running phases differ between emulators.
fn frame_db(x: &[f64], frames: usize, per: &[Option<f64>]) -> Vec<f64> {
    let l = frame_len();
    (0..frames)
        .map(|k| {
            let a = (((k as f64 + 0.2) * l) as usize).min(x.len());
            let mut b = (((k as f64 + 1.0) * l) as usize).min(x.len());
            if let Some(p) = per.get(k).copied().flatten() {
                if p <= 0.8 * l {
                    if let Some(v) = cycle_db(x, &[(a as f64, b as f64, p)], None) {
                        return v;
                    }
                }
                b = (a + p.round() as usize).min(x.len());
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

/// The level of `x` over `[a, b)` samples, the window's mean removed (dB).
fn win_db(x: &[f64], a: f64, b: f64) -> f64 {
    let (a, b) = ((a.max(0.0) as usize).min(x.len()), (b.max(0.0) as usize).min(x.len()));
    if b <= a {
        return -200.0;
    }
    let s = &x[a..b];
    let m = s.iter().sum::<f64>() / s.len() as f64;
    10.0 * (s.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / s.len() as f64).max(1e-20).log10()
}

/// T53e: a pitched note's level per waveform cycle, what a listener hears of
/// it: at each sample of the `spans`, the power over the one register
/// period `p` around it (its own mean removed), averaged over the spans
/// (`(from, to, p)` in samples; dB).
/// One whole period holds the waveform's power whatever its phase, so the
/// level doesn't depend on how many narrow pulses one render's frame happens
/// to hold, and a settling far below the note (the 5 Hz DC blocker after the
/// triangle resumes from the step it halted on, which the frame counter's
/// timing picks, not the registers) is not counted as the note's level.
fn cycle_db(x: &[f64], spans: &[(f64, f64, f64)], within: Option<(f64, f64)>) -> Option<f64> {
    let (mut e, mut cnt) = (0.0, 0usize);
    for &(a, b, p) in spans {
        let n = (p.round() as usize).max(1);
        let h = n / 2;
        // `within`: every period's window inside these samples.
        let (a, b) = match within {
            Some((lo, hi)) => (a.max(lo + h as f64), b.min(hi - (n - h) as f64)),
            None => (a, b),
        };
        if b <= a {
            continue;
        }
        let (a, b) = ((a as usize).min(x.len()), (b as usize).min(x.len()));
        if b <= a || a < h || b + n - h > x.len() {
            continue;
        }
        // Prefix sums over [a - h, b - h + n).
        let base = a - h;
        let seg = &x[base..b - h + n];
        let (mut s1, mut s2) = (vec![0.0; seg.len() + 1], vec![0.0; seg.len() + 1]);
        for (i, v) in seg.iter().enumerate() {
            s1[i + 1] = s1[i] + v;
            s2[i + 1] = s2[i] + v * v;
        }
        for i in 0..b - a {
            let (m, q) = ((s1[i + n] - s1[i]) / n as f64, (s2[i + n] - s2[i]) / n as f64);
            e += (q - m * m).max(0.0);
            cnt += 1;
        }
    }
    (cnt > 0).then(|| 10.0 * (e / cnt as f64).max(1e-20).log10())
}

/// T53e: NSFPlay's DMC render, each note's stretch (its start's tick to the
/// next start) read at that note's own lag against ours: the lag within 16
/// bit periods of its rate (plus 8 samples) where the two match best over
/// the note's first 8 frames. NESdev "APU DMC"
/// (<https://www.nesdev.org/wiki/APU_DMC>): a restarted sample is heard only
/// when the output unit has shifted out its current byte and the byte
/// already in the sample buffer, up to 16 bit periods; NSFPlay 2.6 has no
/// sample buffer (`NES_DMC::calc_dmc` reads the next byte when the shift
/// register empties), so its sample starts up to 8 bit periods sooner. The
/// same bytes, one moment apart: the level is the sample's, not the moment's.
fn dmc_levels(o: &[f64], t: &[f64], r: &[Reg], frames: usize) -> Vec<f64> {
    let l = frame_len();
    let mut out = t.to_vec();
    let starts: Vec<usize> = (0..frames).filter(|&k| r[k].start).collect();
    for (i, &k) in starts.iter().enumerate() {
        let next = starts.get(i + 1).copied().unwrap_or(frames);
        let (a, b) = (((k as f64 + 0.2) * l) as usize, (((next.min(k + 8)) as f64) * l) as usize);
        let (a0, b0) = ((k as f64 * l) as usize, ((next as f64 * l) as usize).min(t.len()));
        if b > o.len() || b <= a + 8 {
            continue;
        }
        let bit = chip::tables::DMC_RATE_NTSC[(r[k].shape & 15) as usize] as f64 * SR / CPU_HZ_NTSC;
        let span = (16.0 * bit) as isize + 8;
        let (lag, _, n) = xcorr(o, t, a, b, -span..=span);
        if n < 0.5 {
            continue;
        }
        for (j, v) in out.iter_mut().enumerate().take(b0).skip(a0) {
            *v = t.get((j as isize + lag).max(0) as usize).copied().unwrap_or(0.0);
        }
    }
    out
}

/// T53d: whether channel registers change audibly at frame `k`'s tick (period,
/// on, volume, waveform, or a note-start register).
fn changes(r: &[Reg], k: usize) -> bool {
    k < r.len() && (r[k].start || (k > 0 && (r[k].period != r[k - 1].period || r[k].on != r[k - 1].on || r[k].vol != r[k - 1].vol || r[k].shape != r[k - 1].shape)))
}

/// T53d: a pitched frame's level window when its register period is longer
/// than 0.8 frame (one whole period doesn't fit after 0.2 frame): one whole
/// period inside the stretch where both renders hold this frame's registers:
/// from 0.2 frame after the tick as before, unless that period would reach
/// the next tick that changes the registers; then the period ending at that
/// tick, if it starts no earlier than this frame's tick and the registers
/// don't change at this tick. `Some((a, b))`; `None` where neither fits (a
/// racing frame: its window would hold another frame's registers in one
/// render and not the other, T53d rule 4).
/// Frames with shorter periods keep `frame_db`'s window.
fn long_window(r: &[Reg], k: usize, total: usize) -> Option<Option<(f64, f64)>> {
    let l = frame_len();
    let c = r[k];
    if !(c.on && c.vol > 0 && c.period > 0.8 * l) {
        return None;
    }
    let lo = (k as f64 + 0.2) * l;
    let next = (k + 1..r.len()).find(|&j| changes(r, j)).map_or(total as f64, |j| j as f64 * l);
    let p = c.period.round();
    Some(if lo + p <= next {
        Some((lo, lo + p))
    } else if !changes(r, k) && next - p >= k as f64 * l {
        Some((next - p, next))
    } else {
        None
    })
}

/// One channel's registers per frame, from the driver's writes (the same
/// bytes both players run): what the detector expects to hear.
#[derive(Clone, Copy, Default, PartialEq)]
struct Reg {
    /// The timer period in output samples (pitched channels), 0 if none.
    period: f64,
    /// The channel is enabled and its period sounds (pitched: t >= 8 on a
    /// 2A03 pulse, t >= 2 on the triangle, the E bit on a VRC6 channel).
    on: bool,
    /// A 2A03 pulse's sweep unit moves the period without writes.
    sweep: bool,
    /// A note-start register was written this frame ($4003/$4007/$400B/
    /// $400F, $4015 starting the DMC, a VRC6 channel's E bit set).
    start: bool,
    /// The register volume (constant-volume pulse/noise, VRC6), or 15.
    vol: u8,
    /// The waveform's other register bits (a pulse's duty, a VRC6 pulse's
    /// duty and mode): a stretch measured for pitch keeps one waveform.
    shape: u8,
}

/// Per frame, the register state of channel `c` after frame `k`'s writes.
fn reg_states(driver: &[Vec<(u16, u8)>], c: usize) -> Vec<Reg> {
    let mut r = [0u8; 0x40];
    let idx = |a: u16| -> Option<usize> {
        match a {
            0x4000..=0x4017 => Some((a - 0x4000) as usize),
            0x9000..=0x9002 => Some(0x18 + (a - 0x9000) as usize),
            0xA000..=0xA002 => Some(0x1C + (a - 0xA000) as usize),
            0xB000..=0xB002 => Some(0x20 + (a - 0xB000) as usize),
            _ => None,
        }
    };
    let mut prev_on = false;
    driver
        .iter()
        .map(|w| {
            let mut start = false;
            for &(a, v) in w {
                let Some(i) = idx(a) else { continue };
                r[i] = v;
                start |= match c {
                    0 => a == 0x4003,
                    1 => a == 0x4007,
                    2 => a == 0x400B,
                    3 => a == 0x400F,
                    4 => a == 0x4015 && v & 0x10 != 0,
                    5 => a == 0x9002 && v & 0x80 != 0 && !prev_on,
                    6 => a == 0xA002 && v & 0x80 != 0 && !prev_on,
                    7 => a == 0xB002 && v & 0x80 != 0 && !prev_on,
                    _ => false,
                };
            }
            let cyc = |mult: f64, t: u16| mult * (t as f64 + 1.0) * SR / CPU_HZ_NTSC;
            let s = match c {
                0 | 1 => {
                    let b = c * 4;
                    let t = r[b + 2] as u16 | ((r[b + 3] as u16 & 7) << 8);
                    let sw = r[b + 1];
                    let vol = if r[b] & 0x10 != 0 { r[b] & 15 } else { 15 };
                    // Shape: the duty, and bit 2 the hardware envelope (T53e).
                    Reg { period: cyc(16.0, t), on: t >= 8, sweep: sw & 0x80 != 0 && sw & 7 != 0, start, vol, shape: (r[b] >> 6) | if r[b] & 0x10 == 0 { 4 } else { 0 } }
                }
                2 => {
                    let t = r[0x0A] as u16 | ((r[0x0B] as u16 & 7) << 8);
                    // A linear counter reload of 0 silences it (T53d).
                    Reg { period: cyc(32.0, t), on: t >= 2, sweep: false, start, vol: if r[0x08] & 0x7F == 0 { 0 } else { 15 }, shape: 0 }
                }
                // The noise's shape: `$400E`'s period index and mode bit.
                // Bit 6 (unused by `$400E`): the envelope is on (T53d), so a
                // decaying envelope and a constant volume 15 are told apart.
                3 => Reg { period: 0.0, on: true, sweep: false, start, vol: if r[0x0C] & 0x10 != 0 { r[0x0C] & 15 } else { 15 }, shape: (r[0x0E] & 0x8F) | if r[0x0C] & 0x10 == 0 { 0x40 } else { 0 } },
                // The DMC's shape: its rate index (T53e, `dmc_levels`).
                4 => Reg { period: 0.0, on: true, sweep: false, start, vol: 15, shape: r[0x10] & 15 },
                _ => {
                    let b = 0x18 + (c - 5) * 4;
                    let t = r[b + 1] as u16 | ((r[b + 2] as u16 & 15) << 8);
                    let on = r[b + 2] & 0x80 != 0;
                    // The saw's whole 6-bit rate (T53d: a rate change above 15 is a
                    // register change too).
                    let vol = if c == 7 { r[b] & 0x3F } else { r[b] & 15 };
                    Reg { period: cyc(if c == 7 { 14.0 } else { 16.0 }, t), on, sweep: false, start, vol, shape: if c == 7 { 0 } else { r[b] >> 4 } }
                }
            };
            prev_on = match c {
                5..=7 => s.on,
                _ => false,
            };
            s
        })
        .collect()
}

/// The lag near `c` (within `span`) where `x` best matches itself over `w`
/// samples (least squares, each copy's mean removed), refined by a
/// parabola through the neighbouring lags; `None` at the search's edge.
fn self_match(x: &[f64], c: f64, span: usize, w: usize) -> Option<f64> {
    let c = c.round() as usize;
    if c <= span + 1 || c + span + w >= x.len() || w < 8 {
        return None;
    }
    let ma = x[..w].iter().sum::<f64>() / w as f64;
    let score = |l: usize| -> f64 {
        let mb = x[l..l + w].iter().sum::<f64>() / w as f64;
        -x[..w].iter().zip(&x[l..l + w]).map(|(a, b)| (a - ma - (b - mb)).powi(2)).sum::<f64>()
    };
    let lags: Vec<usize> = (c - span..=c + span).collect();
    let v: Vec<f64> = lags.iter().map(|&l| score(l)).collect();
    let i = (0..v.len()).max_by(|&a, &b| v[a].partial_cmp(&v[b]).unwrap())?;
    if i == 0 || i + 1 == v.len() {
        return None;
    }
    let den = v[i - 1] - 2.0 * v[i] + v[i + 1];
    let d = if den != 0.0 { 0.5 * (v[i - 1] - v[i + 1]) / den } else { 0.0 };
    Some(lags[i] as f64 + d)
}

/// The period of `x` near `p` samples (the register's), at sample
/// resolution: one period's lag within 5 % of `p`, then refined over 4, 16,
/// 64 and 256 periods as far as half the stretch allows (each within 3
/// samples of the last estimate's multiple). `None` under three periods.
fn period_near(x: &[f64], p: f64) -> Option<f64> {
    let n = x.len() as f64;
    if p < 2.0 || n < 3.0 * p {
        return None;
    }
    let w1 = (n - 1.1 * p - 4.0).min(4.0 * p) as usize;
    let mut q = self_match(x, p, ((0.05 * p).ceil() as usize).max(3), w1)?;
    for m in [4.0, 16.0, 64.0, 256.0] {
        if 2.0 * m * q > n {
            break;
        }
        q = self_match(x, m * q, 3, (n - m * q - 8.0) as usize)? / m;
    }
    Some(q)
}

/// Rising crossings of `x`'s mean (interpolated), with hysteresis: a
/// crossing counts once the signal has been a quarter of its RMS below.
fn rising(x: &[f64]) -> Vec<f64> {
    if x.len() < 4 {
        return Vec::new();
    }
    let m = x.iter().sum::<f64>() / x.len() as f64;
    let h = 0.25 * (x.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / x.len() as f64).sqrt();
    let (mut up, mut armed) = (Vec::new(), false);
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
    up
}

fn median(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn rms(x: &[f64]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    let m = x.iter().sum::<f64>() / x.len() as f64;
    (x.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / x.len() as f64).sqrt()
}

fn db(v: f64) -> f64 {
    20.0 * v.max(1e-10).log10()
}

/// The RMS before frame `k`'s tick (to 0.25 frame before, over 0.55 frame:
/// after the previous frame's writes, NSFPlay's included) and after it (from
/// 0.25 after, over a frame), each over whole register periods where there
/// are (`from` before, `now` after).
fn pre_post(x: &[f64], k: usize, from: f64, now: f64) -> (f64, f64) {
    let l = frame_len();
    let tick = k as f64 * l;
    let at = |f: f64| ((tick + f * l).max(0.0) as usize).min(x.len());
    let whole = |p: f64, min: f64| if p > 0.0 { (min / p).ceil() * p / l } else { min / l };
    (rms(&x[at(-0.25 - whole(from, 0.55 * l))..at(-0.25)]), rms(&x[at(0.25)..at(0.25 + whole(now, l))]))
}

/// Where the note starting at frame `k` (the registers say so) starts in
/// one render, in samples from the frame's tick; `None`: not found.
/// - `level` (the two renders' mean rise, `pre_post`, is >= 3 dB): the first
///   sample from a quarter frame before the tick that departs from the
///   stretch before (see the code), or else where the RMS of a trailing
///   stretch (the longer period, at least 1 ms, at most half a frame) passes
///   halfway in dB, less half that stretch.
/// - Else, a pitch move (`to`, the new period in samples; `from`, the old):
///   the first rising-crossing interval from a quarter frame before the tick
///   within 2 % of the new period, and within 40 % of the way to the old one.
fn onset_at(x: &[f64], k: usize, level: bool, to: Option<f64>, from: f64, now: f64) -> Option<f64> {
    let l = frame_len();
    let tick = k as f64 * l;
    let at = |f: f64| ((tick + f * l).max(0.0) as usize).min(x.len());
    if level {
        {
            // First departure: the first sample further from the line
            // through the stretch before (the DC blocker's decay) than
            // halfway between that stretch's largest excursion and the
            // largest after the tick, where the peak at least doubles.
            let (p0, p1) = (at(-0.8), at(-0.25));
            if p1 > p0 + 8 {
                let n = (p1 - p0) as f64;
                let (mx, my) = ((n - 1.0) / 2.0, x[p0..p1].iter().sum::<f64>() / n);
                let sxy: f64 = x[p0..p1].iter().enumerate().map(|(i, v)| (i as f64 - mx) * (v - my)).sum();
                let sxx: f64 = (0..p1 - p0).map(|i| (i as f64 - mx).powi(2)).sum();
                let slope = sxy / sxx;
                let line = |i: usize| my + slope * (i as f64 - p0 as f64 - mx);
                let dev_pre = (p0..p1).map(|i| (x[i] - line(i)).abs()).fold(0.0, f64::max);
                let dev_post = (at(0.25)..at(1.25)).map(|i| (x[i] - line(i)).abs()).fold(0.0, f64::max);
                let th = 0.5 * (dev_pre + dev_post);
                // Only on a clear rise (the peak doubles): on a small one the
                // new peaks sit near the halfway mark and the first to pass
                // it is a matter of the DC's drift.
                let first = if dev_post > 2.0 * dev_pre { (p1..at(1.25)).find(|&i| (x[i] - line(i)).abs() > th) } else { None };
                if let Some(i) = first {
                    return Some(i as f64 - tick);
                }
            }
            // Else (a smaller rise): the peak-to-peak of a trailing stretch
            // of the new period (at least 1 ms, at most half a frame; a DC
            // drift doesn't move it) passing halfway between before's and
            // after's. A start is placed this way only to the period.
            let w = now.max(SR / 1000.0).min(l / 2.0) as usize;
            let p2p = |s: &[f64]| s.iter().fold(f64::MIN, |m, &v| m.max(v)) - s.iter().fold(f64::MAX, |m, &v| m.min(v));
            let (q0, q1) = (at(-0.25 - (0.55 * l).max(now) / l), at(-0.25));
            let (r0, r1) = (at(0.25), at(0.25 + (l.max(now)) / l));
            if q1 > q0 + w && r1 > r0 + w && at(-0.25) >= w {
                let before = median((q0 + w..=q1).step_by((w / 4).max(1)).map(|i| p2p(&x[i - w..i])).collect());
                let after = median((r0 + w..=r1).step_by((w / 4).max(1)).map(|i| p2p(&x[i - w..i])).collect());
                if after > before {
                    let th = 0.5 * (before + after);
                    if let Some(i) = (at(-0.25)..at(1.25)).find(|&i| p2p(&x[i + 1 - w..=i]) > th) {
                        return Some(i as f64 - tick);
                    }
                }
            }
        }
    }
    if let (false, Some(p)) = (level, to) {
        let (a, b) = (at(-0.25), at(2.0) + (2.0 * p) as usize);
        let b = b.min(x.len());
        let tol = if from > 0.0 { (0.4 * (p / from - 1.0).abs()).min(0.02) } else { 0.02 };
        let up = rising(&x[a..b]);
        for w in up.windows(2) {
            if ((w[1] - w[0]) / p - 1.0).abs() < tol {
                return Some(a as f64 + w[0] - tick);
            }
        }
    }
    None
}

/// T53d rule 2: a noise note's start judged over the hit. The RMS before frame
/// `k`'s tick (as `pre_post`) and after it, from 0.25 frame after the tick
/// over the longer of a frame and `NOISE_ONSET_STEPS` steps of the period
/// `np` (samples): at slow periods one frame holds a handful of random bits.
fn noise_rise(x: &[f64], k: usize, np: f64, prev: f64) -> (f64, f64) {
    let l = frame_len();
    let tick = k as f64 * l;
    let at = |s: f64| ((tick + s).max(0.0) as usize).min(x.len());
    let h = l.max(NOISE_ONSET_STEPS * np);
    (rms(&x[at(-0.25 * l - noise_before(prev))..at(-0.25 * l)]), rms(&x[at(0.25 * l)..at(0.25 * l + h)]))
}

/// T53d: the stretch before a noise note's tick that `noise_rise` and
/// `noise_onset` compare with: the longer of 0.55 frame and
/// `NOISE_ONSET_STEPS` steps of the period before (`prev`, samples).
fn noise_before(prev: f64) -> f64 {
    (0.55 * frame_len()).max(NOISE_ONSET_STEPS * prev)
}

/// T53d rule 2: where a noise note starts in one render (samples from the
/// tick): the first sample from a quarter frame before the tick that departs
/// from the line through the stretch before (0.8 to 0.25 frame before) by
/// more than halfway to the largest departure over the hit (as `noise_rise`'s
/// window). The noise's output is two-level, so its first sounding bit
/// crosses halfway at once; that bit comes after a random run of muted steps
/// (up to `NOISE_MUTED_RUN`). `None` where the hit departs no further than
/// the stretch before.
fn noise_onset(x: &[f64], k: usize, np: f64, prev: f64) -> Option<f64> {
    let l = frame_len();
    let tick = k as f64 * l;
    let at = |s: f64| ((tick + s).max(0.0) as usize).min(x.len());
    let (p0, p1) = (at(-0.25 * l - noise_before(prev)), at(-0.25 * l));
    let end = at(0.25 * l + l.max(NOISE_ONSET_STEPS * np));
    if p1 <= p0 + 8 || end <= p1 {
        return None;
    }
    let n = (p1 - p0) as f64;
    let (mx, my) = ((n - 1.0) / 2.0, x[p0..p1].iter().sum::<f64>() / n);
    let sxy: f64 = x[p0..p1].iter().enumerate().map(|(i, v)| (i as f64 - mx) * (v - my)).sum();
    let sxx: f64 = (0..p1 - p0).map(|i| (i as f64 - mx).powi(2)).sum();
    let slope = sxy / sxx;
    let line = |i: usize| my + slope * (i as f64 - p0 as f64 - mx);
    // T53e: each stretch's departure is its 90th percentile, not its
    // largest: the noise's two levels sit at the plateau, while the largest
    // is the one long run of equal bits the DC blocker (and the line's slope,
    // carried a frame on) pulls furthest. On a retrigger from a sounding
    // noise (layout_3 frame 5944: volume 6 to 10) the largest put halfway
    // above the new plateau, and a render's start then waited for such a run.
    let p90 = |r: std::ops::Range<usize>| {
        let mut d: Vec<f64> = r.map(|i| (x[i] - line(i)).abs()).collect();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        d[(d.len() * 9 / 10).min(d.len() - 1)]
    };
    let (dev_pre, dev_post) = (p90(p0..p1), p90(p1..end));
    if dev_post <= dev_pre {
        return None;
    }
    let th = 0.5 * (dev_pre + dev_post);
    (p1..end).find(|&i| (x[i] - line(i)).abs() > th).map(|i| i as f64 - tick)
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
    /// Note starts neither render sounds (a start at an unchanged level and pitch).
    onset_silent: usize,
    notes: usize,
    /// Stretches of one period too short to measure (under 600 samples or
    /// three periods).
    pitch_skipped: usize,
    /// T53d: stretches one render holds at the register's pitch and the
    /// other doesn't (no period within 5 %): gated.
    pitch_absent: usize,
    cents_max: f64,
    cents_over: usize,
    null_db: f64,
    null_local_db: f64,
    gain: f64,
    /// The mix only: its own level against NSFPlay's mix (reported, not
    /// gated since T53 Run 12: where it misses, the channels add with
    /// other phases, T69): steady frames over +-1.5 dB, the largest.
    direct_over: usize,
    direct_max_db: f64,
}

/// One view's measurements before the global gain.
struct Measured {
    row: Row,
    /// Per frame, the level judged: the frame's own window, or for slow
    /// noise and moving pitch the window over several frames (T100).
    dbo: Vec<f64>,
    dbt: Vec<f64>,
    /// Per frame over the frame's own window (the global gain, steadiness,
    /// the loud threshold), and how many frames the judged window spans.
    dbo1: Vec<f64>,
    dbt1: Vec<f64>,
    span: Vec<usize>,
    /// Per frame: the solo's registers say it sounds (on, volume above 0);
    /// such a frame is judged where either render is loud (the mix: ours).
    sounding: Vec<bool>,
    /// Per frame over the plain window (the mix's power sum, T69).
    dbo0: Vec<f64>,
    dbt0: Vec<f64>,
    tol: f64,
    /// The mix only: per frame, the power sum of its solos' levels (ours,
    /// NSFPlay's before the global gain), the level the mix is gated on.
    sums: Option<(Vec<f64>, Vec<f64>)>,
}

/// `renders`: ours, NSFPlay's (aligned); `regs`: a solo's channel
/// registers per frame and whether it is pitched (`None`: the mix); `tol`:
/// the level tolerance.
#[allow(clippy::too_many_arguments)]
fn measure(name: &str, view: &str, renders: (&[f64], &[f64]), frames: usize, regs: Option<(&[Reg], bool)>, tol: f64, out: &Path, notes: &mut String) -> Measured {
    let (o, t) = renders;
    let t_raw = t;
    let l = frame_len();
    let none = vec![None; frames];
    // T53e: the DMC's levels against NSFPlay's render read at each sample's
    // own lag (`dmc_levels`); its note starts against the render as it is.
    let t_dmc = (view == "dmc").then(|| regs.map(|(r, _)| dmc_levels(o, t, r, frames))).flatten();
    let t = t_dmc.as_deref().unwrap_or(t);
    let (dbo0, dbt0) = (frame_db(o, frames, &none), frame_db(t, frames, &none));
    // Levels over whole periods of the frame's register period (a partial
    // period's RMS depends on the phase; on a slide the period moves a
    // little inside the window, still far nearer whole periods).
    let per: Vec<Option<f64>> = match regs {
        // T53e: not on a frame the registers silence (volume 0, a triangle
        // reloaded with 0): there is no period sounding to take whole
        // periods of, and a period window would reach into the next note.
        Some((r, true)) => (0..frames).map(|k| (r[k].on && r[k].vol > 0 && r[k].period > 0.0).then_some(r[k].period)).collect(),
        _ => none.clone(),
    };
    let (mut dbo, mut dbt) = (frame_db(o, frames, &per), frame_db(t, frames, &per));
    // T53d rule 4: a long period's window stays inside the stretch where
    // both renders hold the frame's registers (`long_window`).
    let mut racing = vec![false; frames];
    if let Some((r, true)) = regs {
        for k in 0..frames {
            match long_window(r, k, o.len()) {
                Some(Some((a, b))) => (dbo[k], dbt[k]) = (win_db(o, a, b), win_db(t, a, b)),
                Some(None) => racing[k] = true,
                None => {}
            }
        }
    }
    let mut row = Row { project: name.into(), view: view.into(), frames, ..Default::default() };
    (row.null_db, row.null_local_db) = null(o, t);
    if let Some((r, pitched)) = regs {
        // Onsets: the frames whose registers start a note (a note-start
        // register, the channel turned on, the register volume up >= 6 dB,
        // or a held new period > 40 cents away); each render's start found
        // at sample resolution (`onset_at`). On the same frame: the two
        // starts less than half a frame apart, plus the period (a start
        // found from a waveform's extremes or crossings is only known to the
        // period: the new one after a level rise, the longer after a pitch
        // move).
        let mut ot = String::from("frame\tkind\tours_samples\tnsfplay_samples\tverdict\n");
        for k in 1..frames.saturating_sub(2) {
            let (p, c) = (r[k - 1], r[k]);
            // A held move (`moved`): the next frame still sounds at the new
            // period (T53e: a move on a note's last frame, cut at the next
            // tick, leaves one or two of its periods: too few for a start
            // to be found from them in both renders; its level is judged).
            let moved = pitched && c.on && p.on && !c.sweep && c.period > 0.0 && p.period > 0.0 && (1200.0 * (c.period / p.period).log2()).abs() > 40.0 && r[k + 1].period == c.period && r[k + 1].on && r[k + 1].vol > 0;
            let rise = c.start || (c.on && !p.on) || (c.vol > 0 && c.vol as u32 >= 2 * p.vol.max(1) as u32 && p.vol < c.vol) || (p.vol == 0 && c.vol > 0);
            if !(moved || rise) || !c.on || c.vol == 0 {
                continue;
            }
            // The pitch path only for a held move: a note-start register
            // written inside a slide (a period's high byte) starts nothing.
            let to = moved.then_some(c.period);
            // The kind is decided once for both renders: a level rise where
            // their mean rise is >= 3 dB (a render rising under 1 dB has no
            // start there), else a pitch move, else nothing to hear.
            // The noise (T53d rule 2): its note is judged over the hit, at
            // least `NOISE_ONSET_STEPS` LFSR steps (`noise_rise`, `noise_onset`).
            let noise_p = (view == "noise").then(|| NOISE_PERIODS[(c.shape & 15) as usize] * SR / CPU_HZ_NTSC);
            let noise_prev = NOISE_PERIODS[(p.shape & 15) as usize] * SR / CPU_HZ_NTSC;
            let rise = |x: &[f64]| {
                let (a, b) = match noise_p {
                    Some(np) => noise_rise(x, k, np, noise_prev),
                    None => pre_post(x, k, p.period, c.period),
                };
                db(b) - db(a)
            };
            let (ro, rt) = (rise(o), rise(t_raw));
            let level = (ro + rt) / 2.0 >= 3.0;
            if !level && to.is_none() {
                row.onset_silent += 1;
                continue;
            }
            let find = |x: &[f64], r: f64| match (level && r < 1.0, noise_p) {
                (true, _) => None,
                (false, Some(np)) => noise_onset(x, k, np, noise_prev),
                (false, None) => onset_at(x, k, level, to, p.period, c.period),
            };
            let (a, b) = (find(o, ro), find(t_raw, rt));
            let kind = if level { "level" } else { "pitch" };
            // The noise: a render's first sounding bit can wait up to
            // `NOISE_MUTED_RUN` steps after the tick, in either render.
            let slack = match noise_p {
                Some(np) => NOISE_MUTED_RUN * np,
                None if level => c.period,
                // A pitch move: the new period starts at the timer's next
                // reload (up to one old period after the write), and a start
                // found from crossings is known to the new period (T53d).
                None => p.period + c.period,
            };
            let verdict = match (a, b) {
                (None, None) => {
                    row.onset_silent += 1;
                    "neither"
                }
                (Some(x), Some(y)) => {
                    row.onsets_ours += 1;
                    row.onsets_theirs += 1;
                    if (x - y).abs() < 0.5 * l + slack {
                        "same"
                    } else {
                        row.onset_miss += 1;
                        "frame"
                    }
                }
                (Some(_), None) | (None, Some(_)) => {
                    row.onsets_ours += a.is_some() as usize;
                    row.onsets_theirs += b.is_some() as usize;
                    row.onset_absent += 1;
                    "absent"
                }
            };
            let f = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.1}"));
            let _ = writeln!(ot, "{k}\t{kind}\t{}\t{}\t{verdict}", f(a), f(b));
        }
        let _ = std::fs::write(out.join("frames").join(format!("{name}.{view}.onsets.tsv")), ot);
        if pitched {
            // Pitch per stretch of frames with one register period (no sweep),
            // one volume and duty (a waveform that changes inside the stretch
            // moves the best self-match), loud in both renders: from a quarter frame after the first tick
            // (NSFPlay's 6502 writes during PLAY) to a quarter frame before
            // the tick that changes it, at most 0.5 s.
            let mut k = 0;
            while k < frames {
                let c = r[k];
                // T53d: a note-start register inside the stretch ends it (a
                // pulse's sequencer restarts there, at a different moment in
                // each render).
                let ok = |i: usize| (i == k || !r[i].start) && r[i].on && !r[i].sweep && r[i].period > 0.0 && r[i].period == c.period && r[i].vol == c.vol && r[i].shape == c.shape && r[i].vol > 0 && dbo0[i] > LOUD_DB && dbt0[i] > LOUD_DB;
                if !ok(k) {
                    k += 1;
                    continue;
                }
                let mut e = k + 1;
                while e < frames && ok(e) {
                    e += 1;
                }
                // T53e: from half a frame after a note-start tick: the
                // triangle's linear counter (and a pulse's envelope) take the
                // new note at the frame counter's next quarter frame, up to a
                // quarter frame after the write, and NSFPlay's quarter frames
                // drift up to another quarter against ours (§5 rule 9); a
                // window holding the silence before it matched itself at
                // another lag (dp01_tapped frame 4491: 315 samples for 309).
                let s0 = ((k as f64 + if c.start { 0.5 } else { 0.25 }) * l) as usize;
                let s1 = (((e as f64 - 0.25) * l) as usize).min(s0 + SR as usize / 2).min(o.len());
                match (s1 >= s0 + MIN_PITCH_SAMPLES).then(|| (period_near(&o[s0..s1], c.period), period_near(&t[s0..s1], c.period))) {
                    Some((Some(po), Some(pt))) => {
                        let cents = 1200.0 * (po / pt).log2();
                        row.notes += 1;
                        if cents.abs() > row.cents_max.abs() {
                            row.cents_max = cents;
                        }
                        row.cents_over += (cents.abs() > TOL_CENTS) as usize;
                        let vs = |p: f64| 1200.0 * (p / c.period).log2();
                        let _ = writeln!(notes, "{name}\t{view}\t{k}\t{}\t{:.3}\t{:.3}\t{:.3}\t{cents:.3}\t{:.3}\t{:.3}", e - k, SR / c.period, SR / po, SR / pt, vs(po), vs(pt));
                    }
                    // T53d: a stretch long enough to measure where one
                    // render has no period within 5 % of the register's (the
                    // other has): that render plays another pitch. Gated
                    // with the cents (a semitone is 5.9 %).
                    Some((Some(_), None)) | Some((None, Some(_))) => {
                        row.pitch_absent += 1;
                        let _ = writeln!(notes, "{name}\t{view}\t{k}\t{}\t{:.3}\tabsent\tabsent\tabsent\tabsent\tabsent", e - k, SR / c.period);
                    }
                    _ => row.pitch_skipped += 1,
                }
                k = e;
            }
        }
    }
    let (gdbo, gdbt, span) = grouped((o, t), view, regs, (&dbo, &dbt), &racing);
    let sounding = (0..frames).map(|k| regs.is_some_and(|(r, _)| r[k].on && r[k].vol > 0)).collect();
    Measured { row, dbo: gdbo, dbt: gdbt, dbo1: dbo, dbt1: dbt, span, sounding, dbo0, dbt0, tol, sums: None }
}

/// The level of slow-noise, racing and moving-pitch frames judged over more
/// than the frame (T100, T53d; the tolerance unchanged). Returns the judged
/// level per frame (ours, NSFPlay's) and how many frames each judged level
/// spans. Every other frame keeps its own window (`own`).
/// - **Slow noise** (T53d rule 1): a noise frame whose own window holds fewer
///   than `GROUP_NOISE_STEPS` LFSR steps (periods 8-15) is judged by the
///   noise's level at its setting over the whole song: the power over every
///   such frame's window (0.2 frame after the tick to the next, each window's
///   mean removed) with the same period, mode, envelope flag and register
///   volume. One pool, one level, in both renders over the same frames: what
///   the listener hears of that setting, not which random bits one short hit
///   drew (see docs/nsfplay/NSFPLAY.md, rule 1).
/// - **Racing frames** (T53d rule 4, `long_window`): over the run of
///   consecutive racing frames around it (at most `GROUP_MAX_HALF` each
///   side), from 0.2 frame after the first one's tick to the last one's end.
/// - **Moving pitch** (T100): a pitched frame whose period moved at its tick
///   (or with the sweep on) over the moving frames around it, two each side.
fn grouped(renders: (&[f64], &[f64]), view: &str, regs: Option<(&[Reg], bool)>, own: (&[f64], &[f64]), racing: &[bool]) -> (Vec<f64>, Vec<f64>, Vec<usize>) {
    let (o, t) = renders;
    let frames = own.0.len();
    let (mut go, mut gt, mut span) = (own.0.to_vec(), own.1.to_vec(), vec![1usize; frames]);
    let Some((r, pitched)) = regs else { return (go, gt, span) };
    let l = frame_len();
    if view == "noise" {
        // Pools by setting: (shape: period index, mode, envelope flag; volume).
        let mut pools: std::collections::BTreeMap<(u8, u8), Vec<usize>> = std::collections::BTreeMap::new();
        for (k, c) in r.iter().enumerate().take(frames) {
            let per = NOISE_PERIODS[(c.shape & 15) as usize];
            // By the registers alone: a frame whose random bits happen to be
            // muted in one render belongs to its setting's pool all the same.
            if c.on && c.vol > 0 && 0.8 * FRAME_CYCLES / per < GROUP_NOISE_STEPS {
                pools.entry((c.shape, c.vol)).or_default().push(k);
            }
        }
        let pool = |x: &[f64], ks: &[usize]| -> f64 {
            let (mut e, mut n) = (0.0, 0usize);
            for &k in ks {
                let (a, b) = ((((k as f64 + 0.2) * l) as usize).min(x.len()), (((k as f64 + 1.0) * l) as usize).min(x.len()));
                if b > a {
                    let s = &x[a..b];
                    let m = s.iter().sum::<f64>() / s.len() as f64;
                    e += s.iter().map(|v| (v - m) * (v - m)).sum::<f64>();
                    n += s.len();
                }
            }
            10.0 * (e / n.max(1) as f64).max(1e-20).log10()
        };
        // T53e: a setting the song plays too briefly to hold
        // `GROUP_NOISE_STEPS` steps in all (layout_3: 4 frames at period 15,
        // about 23 random bits) is judged with every frame of its period,
        // mode and envelope flag at any register volume, each frame's power
        // divided by its volume squared (the same in both renders; the
        // mixer's curve bends it alike in both), then given back its own
        // volume: the bits of the whole song's use of that sound, not 23.
        let steps = |shape: u8, n: usize| n as f64 * 0.8 * FRAME_CYCLES / NOISE_PERIODS[(shape & 15) as usize];
        for (&(shape, vol), ks) in &pools {
            if steps(shape, ks.len()) >= GROUP_NOISE_STEPS {
                let (po, pt) = (pool(o, ks), pool(t, ks));
                for &k in ks {
                    (go[k], gt[k], span[k]) = (po, pt, ks.len());
                }
                continue;
            }
            let all: Vec<(usize, u8)> = pools.iter().filter(|((s, _), _)| *s == shape).flat_map(|((_, v), f)| f.iter().map(move |&k| (k, *v))).collect();
            let norm = |x: &[f64]| -> f64 {
                let (mut e, mut n) = (0.0, 0usize);
                for &(k, v) in &all {
                    let (a, b) = ((((k as f64 + 0.2) * l) as usize).min(x.len()), (((k as f64 + 1.0) * l) as usize).min(x.len()));
                    if b > a {
                        let s = &x[a..b];
                        let m = s.iter().sum::<f64>() / s.len() as f64;
                        e += s.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / (v as f64 * v as f64);
                        n += s.len();
                    }
                }
                10.0 * (e / n.max(1) as f64).max(1e-20).log10()
            };
            let (po, pt) = (norm(o), norm(t));
            let g = 20.0 * (vol as f64).log10();
            for &k in ks {
                (go[k], gt[k], span[k]) = (po + g, pt + g, all.len());
            }
        }
        return (go, gt, span);
    }
    if !pitched {
        return (go, gt, span);
    }
    for k in 0..frames {
        let c = r[k];
        if !c.on || c.vol == 0 || own.0[k] <= LOUD_DB {
            continue;
        }
        let (mut a, mut b) = (k, k);
        if racing[k] {
            while a > 0 && k - (a - 1) <= GROUP_MAX_HALF && racing[a - 1] {
                a -= 1;
            }
            while b + 1 < frames && b + 1 - k <= GROUP_MAX_HALF && racing[b + 1] {
                b += 1;
            }
            // A run of one: the frame and the next (its window has to reach
            // past the next register change in both renders).
            if a == b {
                b = (k + 1).min(frames - 1);
            }
        } else if (view == "p1" || view == "p2") && c.shape & 4 != 0 && !changes(r, k) {
            // T53e: a 2A03 pulse on its hardware envelope, between writes,
            // over the run of such frames around it (at most
            // `GROUP_PITCH_HALF` each side, so a decay's tail still weighs as
            // its own frames do), from the frame after the write on:
            // the envelope steps on the frame counter's quarter frames, and
            // NSFPlay 2.6's come every 7458 cycles (`NES_DMC::TickFrameSequence`)
            // where NESdev's "APU Frame Counter"
            // (<https://www.nesdev.org/wiki/APU_Frame_Counter>, ours) has 29830
            // cycles per four: half a cycle a quarter, so its steps drift
            // against ours by a quarter frame every ~3700 frames. The decay
            // is the same; each step lands up to a quarter frame apart
            // (raw_volumes frame 3337, 1.1 dB on one frame of a decay).
            while a > 0 && k - (a - 1) <= GROUP_PITCH_HALF && !changes(r, a) && r[a - 1].shape & 4 != 0 && !changes(r, a - 1) {
                a -= 1;
            }
            while b + 1 < frames && b + 1 - k <= GROUP_PITCH_HALF && !changes(r, b + 1) {
                b += 1;
            }
        } else {
            let moving = |j: usize| r[j].on && r[j].vol > 0 && r[j].period > 0.0 && (r[j].sweep || (j > 0 && r[j - 1].on && r[j - 1].period != r[j].period));
            if !moving(k) {
                continue;
            }
            // T53e: the group stays inside one note: a neighbour that starts
            // a note isn't taken (a note start waits in each render for its
            // own clock, e.g. the triangle's linear counter for the frame
            // counter's quarter frame, up to ~0.4 frame after the tick).
            let same = |j: usize| moving(j) && !r[j].start;
            while a > 0 && k - (a - 1) <= GROUP_PITCH_HALF && same(a - 1) && !r[a].start {
                a -= 1;
            }
            while b + 1 < frames && b + 1 - k <= GROUP_PITCH_HALF && same(b + 1) {
                b += 1;
            }
        }
        if a == b {
            continue;
        }
        let (s0, s1) = ((a as f64 + 0.2) * l, (b as f64 + 1.0) * l);
        // T53e: each frame's own stretch (0.2 frame after its tick to the
        // next), the level per cycle of that frame's register period.
        let spans: Vec<(f64, f64, f64)> = (a..=b).map(|j| ((j as f64 + 0.2) * l, (j as f64 + 1.0) * l, if r[j].on && r[j].period > 0.0 { r[j].period } else { c.period })).collect();
        // A racing run's periods each stay inside the run (from its first
        // tick to the tick after it): a period about a frame long reaching
        // past it would weigh in the next note's volume at whatever phase
        // each render's saw or pulse has there; a run too short for that is
        // judged over the run itself, as before (T53d).
        //
        // And in a racing run of a VRC6 pulse each sample is heard against
        // the register volume of the frame it falls in: divided by it, the level per
        // cycle taken, then given back this frame's volume. A period about a
        // frame long puts one cycle (a VRC6 pulse's narrow pulse, a saw's
        // ramp) on either side of a volume tick by its phase, and the phases
        // differ: NSFPlay applies a VRC6 period write at once, ours (as
        // NESdev "VRC6 audio" and Mesen 2) at the divider's next reload, so
        // on a slide every frame the phases walk apart (§5 rule 5). On a
        // fade (layout_4 frames 5186, 5270: volume 4, 3, 2, 1 under a slide)
        // ours played a cycle at 4 where NSFPlay's fell at 3: the same notes
        // at the same volumes, one cycle's moment apart.
        let cyc = |x: &[f64]| -> Option<f64> {
            if !racing[k] {
                return cycle_db(x, &spans, None);
            }
            let (lo, hi) = ((a as f64 * l) as usize, (((b as f64 + 1.0) * l) as usize).min(x.len()));
            if hi <= lo {
                return None;
            }
            // The VRC6 pulses only: their output is the volume while high,
            // so dividing by it is exact. The saw's isn't: a cycle across a
            // rate change keeps what it accumulated at the old rate.
            let pulse = view == "v1" || view == "v2";
            let g = |i: usize| if pulse { r[((i as f64 / l) as usize).clamp(a, b)].vol.max(1) as f64 } else { 1.0 };
            let v: Vec<f64> = (lo..hi).map(|i| x[i] / g(i)).collect();
            let sp: Vec<(f64, f64, f64)> = spans.iter().map(|&(s, e, p)| (s - lo as f64, e - lo as f64, p)).collect();
            cycle_db(&v, &sp, Some((0.0, v.len() as f64))).map(|d| d + if pulse { 20.0 * (c.vol as f64).log10() } else { 0.0 })
        };
        (go[k], gt[k], span[k]) = match (cyc(o), cyc(t)) {
            (Some(x), Some(y)) => (x, y, b - a + 1),
            _ => (win_db(o, s0, s1), win_db(t, s0, s1), b - a + 1),
        };
    }
    (go, gt, span)
}

/// The tool's planted faults on our solo of one view (T100, T53d).
#[derive(Debug, Clone, Copy)]
enum Plant {
    /// A level error, dB.
    Db(f64),
    /// One semitone up.
    Pitch,
    /// One note silenced.
    Drop,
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
    // The tool's own checks (T100): `NSFPLAY_AA=1` compares our render with
    // itself in place of NSFPlay's (an A/A: every view must pass);
    // `NSFPLAY_PLANT=<view>:<dB>` scales our solo of that view by a known
    // level error (it must miss, with the mix through its power sum).
    let aa = std::env::var_os("NSFPLAY_AA").is_some();
    // T53d: `<view>:pitch` writes that channel's period a semitone up in our
    // render; `<view>:drop` silences one of its notes in our render (the
    // first note start past a third of the song whose next start is at
    // least 8 frames later, from its tick to that next start).
    let plant: Option<(String, Plant)> = std::env::var("NSFPLAY_PLANT").ok().and_then(|v| {
        let (view, d) = v.split_once(':')?;
        let p = match d {
            "pitch" => Plant::Pitch,
            "drop" => Plant::Drop,
            _ => Plant::Db(d.parse().ok()?),
        };
        Some((view.to_string(), p))
    });
    // Diagnostic only, not the gate (T100): `NSFPLAY_TND_DB=<dB>` scales
    // NSFPlay's triangle, noise and DMC solos, e.g. +0.446 to undo the 0.95
    // NSFPlay applies to that group over NESdev's published mixer.
    let tnd_db: f64 = std::env::var("NSFPLAY_TND_DB").ok().and_then(|v| v.parse().ok()).unwrap_or_else(tnd_undo_db);
    println!("NSFPlay's triangle/noise/DMC solos {tnd_db:+.3} dB (NESdev's mixer formula; NSFPLAY_TND_DB=0 keeps NSFPlay's 0.95)");
    if aa || plant.is_some() {
        println!("diagnostic: NSFPlay's tnd group {tnd_db:+.3} dB");
        println!("tool check: A/A {aa}, planted fault {plant:?}");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let projects: Vec<PathBuf> = if args.len() > 1 { args[1..].iter().map(PathBuf::from).collect() } else { CORPUS.iter().map(|r| root.join(r)).collect() };
    std::fs::create_dir_all(out.join("frames")).expect("out dir");
    std::fs::create_dir_all(out.join("wav")).expect("out dir");

    let mut all: Vec<Measured> = Vec::new();
    let mut projects_views: Vec<(String, usize, usize)> = Vec::new();
    let mut notes = String::from("project\tview\tframe\tframes\tregister_hz\tours_hz\tnsfplay_hz\tcents\tours_vs_register\tnsfplay_vs_register\n");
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
        let mut regs = String::from("frame\taddr\tvalue\n");
        for (k, w) in b.driver.iter().enumerate() {
            for &(a, v) in w {
                let _ = writeln!(regs, "{k}\t{a:04X}\t{v:02X}");
            }
        }
        std::fs::write(out.join("frames").join(format!("{name}.writes.tsv")), regs).expect("write writes");
        let mix_o = dc_block(&ours(&file, frames, 0, None));
        let wav = |v: &str| out.join("wav").join(format!("{name}.{v}.nsfplay.wav"));
        let mix_t = if aa { mix_o.clone() } else { dc_block(&nsfplay(&bin, &nsf, &wav("mix"), frames, 0).unwrap_or_else(|e| panic!("{name}: {e}"))) };
        let (lag, drift, sign, blocks) = align(&mix_o, &mix_t);
        let len = mix_o.len();
        println!(
            "{name}: {frames} frames; NSFPlay = ours at {lag:.1} samples + {:.3} samples/s ({blocks} blocks), polarity {sign}; channels {}",
            drift * SR,
            used.iter().map(|&c| CHANNELS[c].0).collect::<Vec<_>>().join(",")
        );
        let mut views: Vec<(&str, usize)> = vec![("mix", usize::MAX)];
        views.extend(used.iter().map(|&c| (CHANNELS[c].0, c)));
        let first = all.len();
        for (vn, c) in views {
            let (o, t, regs, tol) = if c == usize::MAX {
                (mix_o.clone(), warped(&mix_t, lag, drift, sign, len), None, TOL_MIX_DB)
            } else {
                let (_, _, bit, pitched) = CHANNELS[c];
                let planted = plant.as_ref().filter(|(pv, _)| pv == vn).map(|&(_, p)| p);
                let clean = dc_block(&ours(&file, frames, !(1u8 << c), None));
                let mut o = if matches!(planted, Some(Plant::Pitch)) { dc_block(&ours(&file, frames, !(1u8 << c), Some(c))) } else { clean.clone() };
                // The A/A compares our clean render with itself: the planted
                // fault, if any, is on the "ours" side only.
                let mut t = if aa { clean } else { dc_block(&nsfplay(&bin, &nsf, &wav(vn), frames, 0x00FF_FFFF & !(1u32 << bit)).unwrap_or_else(|e| panic!("{name} {vn}: {e}"))) };
                if (2..=4).contains(&c) && tnd_db != 0.0 && !aa {
                    let g = 10f64.powf(tnd_db / 20.0);
                    t.iter_mut().for_each(|v| *v *= g);
                }
                match planted {
                    Some(Plant::Db(d)) => {
                        let g = 10f64.powf(d / 20.0);
                        o.iter_mut().for_each(|v| *v *= g);
                    }
                    Some(Plant::Drop) => {
                        let r = reg_states(&b.driver, c);
                        let starts: Vec<usize> = (1..frames).filter(|&k| r[k].start && r[k].on && r[k].vol > 0).collect();
                        if let Some(w) = starts.windows(2).find(|w| w[0] > frames / 3 && w[1] >= w[0] + 8) {
                            let l = frame_len();
                            println!("planted: {name} {vn} note at frame {} silenced to frame {}", w[0], w[1]);
                            o[((w[0] as f64 * l) as usize).min(len)..((w[1] as f64 * l) as usize).min(len)].iter_mut().for_each(|v| *v = 0.0);
                        }
                    }
                    _ => {}
                }
                (o, warped(&t, lag, drift, sign, len), Some((reg_states(&b.driver, c), pitched)), TOL_SOLO_DB)
            };
            if keep_wavs {
                write_wav_f32(&out.join("wav").join(format!("{name}.{vn}.ours.wav")), &o.iter().map(|&x| x as f32).collect::<Vec<_>>());
                write_wav_f32(&out.join("wav").join(format!("{name}.{vn}.nsfplay_aligned.wav")), &t.iter().map(|&x| x as f32).collect::<Vec<_>>());
            }
            let mut m = measure(&name, vn, (&o, &t), frames, regs.as_ref().map(|(r, p)| (r.as_slice(), *p)), tol, &out, &mut notes);
            (m.row.lag, m.row.drift) = (lag, drift * SR);
            all.push(m);
        }
        projects_views.push((name.clone(), first, all.len()));
    }

    // The global gain: NSFPlay's output scale against ours, one number for
    // every view: the median, over every pulse 1 solo's loud frames, of
    // ours minus NSFPlay (dB). Pulse 1 alone is the mixer's simplest case.
    let mut diffs: Vec<f64> = all.iter().filter(|m| m.row.view == "p1").flat_map(|m| m.dbo1.iter().zip(&m.dbt1).filter(|(o, _)| **o > LOUD_DB).map(|(o, t)| o - t).collect::<Vec<_>>()).collect();
    if diffs.is_empty() {
        diffs.push(0.0);
    }
    diffs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let gdb = diffs[diffs.len() / 2];
    println!("global gain (NSFPlay -> ours): {gdb:+.3} dB, the median of {} pulse 1 frames", diffs.len());

    // The mix's level (the owner's 2026-12-05c): each emulator's mix judged
    // by the power sum of its solos, frame by frame, over the solos' own
    // windows. Free-running phases differ between the emulators, so how the
    // channels add inside one frame (their interference) differs too (T69);
    // the power sum is the mix's level without the phases.
    let pw = |d: f64| 10f64.powf(d / 10.0);
    for (_, a, b) in &projects_views {
        let frames = all[*a].row.frames;
        let sum = |f: &dyn Fn(&Measured) -> &Vec<f64>| -> Vec<f64> {
            (0..frames).map(|k| 10.0 * all[a + 1..*b].iter().map(|m| pw(f(m)[k])).sum::<f64>().max(1e-20).log10()).collect()
        };
        let sums = (sum(&|m| &m.dbo), sum(&|m| &m.dbt));
        all[*a].sums = Some(sums);
    }

    let mut t = String::from("project\tview\tframes\tlag_samples\tdrift_samples_per_s\tloud_frames\tlevel_over\tlevel_max_db\tlevel_mean_db\tsteady_frames\tsteady_over\tsteady_max_db\tonsets_ours\tonsets_nsfplay\tonset_miss\tonset_absent\tonset_silent\tnotes\tpitch_skipped\tpitch_absent\tcents_max\tcents_over\tnull_db\tnull_local_db\tgain_db\tmix_direct_steady_over\tmix_direct_max_db\tverdict\n");
    for m in &mut all {
        // The mix: the level difference is the power sums' (the steady
        // frames and the loud threshold still from the mix itself); its
        // own mix-against-mix difference is reported beside it.
        let (lo, lt) = match &m.sums {
            Some((so, st)) => (so, st),
            None => (&m.dbo, &m.dbt),
        };
        // Steadiness and the loud threshold from each frame's own window.
        let (dbo, dbt, dbo1, dbt1, sounding, r) = (&m.dbo, &m.dbt, &m.dbo1, &m.dbt1, &m.sounding, &mut m.row);
        r.gain = gdb;
        let mut ft = String::from("frame\tours_db\tnsfplay_db\tdiff_db\tsteady\tspan_frames\n");
        let mut sum = 0.0;
        for k in 0..r.frames {
            let d = lt[k] + gdb - lo[k];
            let direct = dbt[k] + gdb - dbo[k];
            let step = |i: usize, j: usize| (dbo1[i] - dbo1[j]).abs() > 3.0;
            let steady = (k == 0 || !step(k, k - 1)) && (k + 1 >= r.frames || !step(k, k + 1));
            let _ = writeln!(ft, "{k}\t{:.3}\t{:.3}\t{d:.3}\t{}\t{}", lo[k], lt[k] + gdb, steady as u8, m.span[k]);
            // Loud in ours, or in NSFPlay's where the registers say the
            // channel sounds (T53d: a note ours drops is judged too). Not the
            // song's last frame: its window reaches past the song's end, where
            // NSFPlay's PLAY goes on into the loop and ours stops.
            if k + 1 == r.frames || (dbo1[k] <= LOUD_DB && !(sounding[k] && dbt1[k] + gdb > LOUD_DB)) {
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
                if m.sums.is_some() {
                    r.direct_over += (direct.abs() > m.tol) as usize;
                    if direct.abs() > r.direct_max_db.abs() {
                        r.direct_max_db = direct;
                    }
                }
            }
        }
        r.mean_db = if r.loud > 0 { sum / r.loud as f64 } else { 0.0 };
        std::fs::write(out.join("frames").join(format!("{}.{}.tsv", r.project, r.view)), ft).expect("write frames");
        // The gate (spec §7.2 as stated): steady frames' levels, every note
        // start in both renders on the same frame (none absent, none on
        // another frame), pitch per stretch of one register period.
        let ok = r.steady_over == 0 && r.onset_absent == 0 && r.onset_miss == 0 && r.cents_over == 0 && r.pitch_absent == 0;
        let _ = writeln!(
            t,
            "{}\t{}\t{}\t{:.1}\t{:.3}\t{}\t{}\t{:.2}\t{:.2}\t{}\t{}\t{:.2}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:.3}\t{}\t{:.1}\t{:.1}\t{:.3}\t{}\t{:.2}\t{}",
            r.project,
            r.view,
            r.frames,
            r.lag,
            r.drift,
            r.loud,
            r.over,
            r.max_db,
            r.mean_db,
            r.steady,
            r.steady_over,
            r.max_steady_db,
            r.onsets_ours,
            r.onsets_theirs,
            r.onset_miss,
            r.onset_absent,
            r.onset_silent,
            r.notes,
            r.pitch_skipped,
            r.pitch_absent,
            r.cents_max,
            r.cents_over,
            r.null_db,
            r.null_local_db,
            r.gain,
            r.direct_over,
            r.direct_max_db,
            if ok { "pass" } else { "miss" }
        );
    }
    std::fs::write(out.join("results.tsv"), &t).expect("write results");
    power_sums(&all, &projects_views, gdb, &out);
    std::fs::write(out.join("notes.tsv"), &notes).expect("write notes");
    print!("{t}");
}

/// T69: each mix against the power sum of its solos, per frame, in both
/// emulators (plain windows, NSFPlay's at the global gain). Where the
/// channels' sum agrees between the emulators but the mixes don't, the mix's
/// difference is in how the channels add (their phases), not their levels.
/// Writes `<out>/frames/<project>.powersum.tsv` and `<out>/powersum.tsv`.
fn power_sums(all: &[Measured], projects: &[(String, usize, usize)], gdb: f64, out: &Path) {
    let p = |d: f64| 10f64.powf(d / 10.0);
    let q = |v: &mut Vec<f64>, f: f64| -> f64 {
        if v.is_empty() {
            return f64::NAN;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[((v.len() - 1) as f64 * f).round() as usize]
    };
    let mut sum = String::from("project\tframes\tmix_over\tmix_over_sum_within_1db\tmix_diff_p10\tmix_diff_p50\tmix_diff_p90\tsum_diff_p10\tsum_diff_p50\tsum_diff_p90\tours_mix_minus_sum_p10\tours_mix_minus_sum_p90\tnsfplay_mix_minus_sum_p10\tnsfplay_mix_minus_sum_p90\tcorr_mix_diff_vs_interference_diff\n");
    for (name, a, b) in projects {
        let mix = &all[*a];
        let solos = &all[a + 1..*b];
        let frames = mix.row.frames;
        let mut ft = String::from("frame\tours_mix_db\tours_sum_db\tnsfplay_mix_db\tnsfplay_sum_db\tmix_diff_db\tsum_diff_db\tsteady\n");
        let (mut md, mut sd, mut om, mut tm, mut x, mut y) = (vec![], vec![], vec![], vec![], vec![], vec![]);
        let mut over = (0usize, 0usize);
        for k in 0..frames {
            let so: f64 = solos.iter().map(|s| p(s.dbo0[k])).sum();
            let st: f64 = solos.iter().map(|s| p(s.dbt0[k] + gdb)).sum();
            let (mo, mt) = (mix.dbo0[k], mix.dbt0[k] + gdb);
            let (so, st) = (10.0 * so.max(1e-20).log10(), 10.0 * st.max(1e-20).log10());
            let step = |i: usize, j: usize| (mix.dbo[i] - mix.dbo[j]).abs() > 3.0;
            let steady = (k == 0 || !step(k, k - 1)) && (k + 1 >= frames || !step(k, k + 1));
            let _ = writeln!(ft, "{k}\t{mo:.3}\t{so:.3}\t{mt:.3}\t{st:.3}\t{:.3}\t{:.3}\t{}", mt - mo, st - so, steady as u8);
            if mix.dbo[k] <= LOUD_DB || !steady {
                continue;
            }
            md.push(mt - mo);
            sd.push(st - so);
            om.push(mo - so);
            tm.push(mt - st);
            x.push(mt - mo);
            y.push((mt - st) - (mo - so));
            if (mix.dbt[k] + gdb - mix.dbo[k]).abs() > TOL_MIX_DB {
                over.0 += 1;
                over.1 += ((st - so).abs() <= TOL_SOLO_DB) as usize;
            }
        }
        let n = x.len() as f64;
        let corr = if n > 2.0 {
            let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
            let sxy: f64 = x.iter().zip(&y).map(|(a, b)| (a - mx) * (b - my)).sum();
            let sxx: f64 = x.iter().map(|a| (a - mx).powi(2)).sum();
            let syy: f64 = y.iter().map(|b| (b - my).powi(2)).sum();
            sxy / (sxx * syy).sqrt()
        } else {
            f64::NAN
        };
        let nf = md.len();
        let _ = writeln!(
            sum,
            "{name}\t{nf}\t{}\t{}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{corr:.3}",
            over.0,
            over.1,
            q(&mut md, 0.1),
            q(&mut md, 0.5),
            q(&mut md, 0.9),
            q(&mut sd, 0.1),
            q(&mut sd, 0.5),
            q(&mut sd, 0.9),
            q(&mut om, 0.1),
            q(&mut om, 0.9),
            q(&mut tm, 0.1),
            q(&mut tm, 0.9)
        );
        std::fs::write(out.join("frames").join(format!("{name}.powersum.tsv")), ft).expect("write power sums");
    }
    std::fs::write(out.join("powersum.tsv"), &sum).expect("write power sums");
    print!("{sum}");
}
