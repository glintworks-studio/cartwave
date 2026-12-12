//! Game export (STABILIZE_PROMPT.md Part C): seamless loops, stems and an
//! optional loudness stage, rendered offline through the same emulation the
//! app plays (never on the audio thread).
//!
//! **Seamless loops.** An emulator doesn't repeat itself exactly: its 60.1 Hz
//! driver clock, the noise LFSR, oscillator phases and filter state run on
//! through a loop, so the third time through differs slightly from the
//! second. The export therefore renders the intro and the first pass
//! normally, takes a copy of the *entire* emulator state at the start of the
//! second pass (`Player: Clone`), and plays every later pass from that copy.
//! The loop is then exactly periodic, and its start carries the release
//! tails, envelopes, filter state and LFSR that ran past the loop end, as
//! continuous playback has them. The first pass can't carry those tails (it
//! follows the intro), so the "intro" part of an export runs up to the
//! second pass: `intro.wav` = intro + first pass, `loop.wav` = the second
//! pass. Then `intro + loop × n` is sample-identical to a continuous render
//! (`render`, tested in `tests/export_loop.rs`).
//!
//! **Effects (DC14).** Every render runs the tracks' and Main's audio
//! effects as the editor does (`offline::mixdown_fx`). With a device on, a
//! loop export is Live's Render as Loop (owner, d-2026-12-10-39 (3)):
//! `_intro.wav` holds only the intro, and the effects' tail wraps into the
//! start of `_loop.wav`, so the loop is seamless: the latch comes after as
//! many passes as the longest tail needs (`warm_passes`), and those passes
//! aren't written. With no device on, the loop is as before (above). A song
//! or selection rings until the effects are under -90 dBFS, at most 10 s
//! more (d-39 (1)); a tail cut at that cap fades out over its last 100 ms
//! (d-40). Stems are pre-Main: they bypass Main's devices (and the
//! last limiter after them), so they sum to the mix before Main. The mix
//! and every stem share the mix's layout.
//!
//! Rates: the emulator renders natively at any rate (its band-limited step
//! synthesis and output filters are built for the rate), so 44.1 kHz needs
//! no resampling.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use crate::file::Project;
use crate::state::MeterMap;
use crate::tracks::console_mute;
use crate::offline::{self, Mix, Span, Start, Stop};
use crate::state::{PPQ, TICKS_PER_BAR};

/// Release tail after a song or selection export (not after a loop: its
/// tail is baked into the loop start).
pub const TAIL_SECONDS: f64 = 2.0;
const CHUNK: usize = 4096;
/// DC14: the longest effect tail a loop export waits for (seconds): past
/// it, a tail still ringing (a Delay at full feedback) is cut where the loop
/// starts.
pub const MAX_TAIL_SECONDS: f64 = 60.0;
/// A loop's tail has ended when the effects' answer to a full-scale click
/// stays under this (−120 dBFS, under a 24-bit file's last bit at the
/// levels music reaches)…
const TAIL_FLOOR: f32 = 1.0e-6;
/// A song or selection's tail rings until the effects are under −90 dBFS
/// (owner, d-2026-12-10-39 (1))…
const SONG_TAIL_FLOOR: f32 = 3.162_278e-5;
/// …at most this long after the song (seconds; at least `TAIL_SECONDS`).
pub const MAX_SONG_TAIL_SECONDS: f64 = 10.0;
/// A tail cut at the cap fades out over its last this long (seconds; owner,
/// d-2026-12-10-40); a tail that ends under −90 dBFS first isn't touched.
pub const CAP_FADE_SECONDS: f64 = 0.1;
/// …for this long (seconds): longer than any echo's gap (a Delay's line
/// holds 5 s).
const TAIL_QUIET_SECONDS: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Range {
    /// From the start to the end of the last clip (`export::song_end_ticks`,
    /// whatever the loop), plus the release tail.
    Song,
    /// The loop region as a seamless loop (intro + loop).
    Loop,
    /// A time range (ticks), plus the release tail.
    Selection { start: u32, end: u32 },
}

/// A user-defined stem: a name and the lanes it plays (bit per lane).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub lanes: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stems {
    None,
    /// One stem per channel (8).
    Channels,
    Groups(Vec<Group>),
}

/// The default groups: melody (both pulses and the VRC6 pulses), bass
/// (triangle and saw), drums (noise and DPCM).
pub fn default_groups() -> Vec<Group> {
    vec![
        Group { name: "melody".into(), lanes: 0b0110_0011 },
        Group { name: "bass".into(), lanes: 0b1000_0100 },
        Group { name: "drums".into(), lanes: 0b0001_1000 },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Loudness {
    /// The chip's own level, untouched (the default).
    Authentic,
    /// One gain so the mix peaks at `dbfs` (sample peak).
    Peak { dbfs: f64 },
    /// One gain so the mix measures `lufs` (EBU R128 integrated; mono as
    /// dual mono; a loop as it repeats), then a 4x oversampled lookahead
    /// true-peak limiter keeps every peak under `ceiling_dbtp` (XP1,
    /// `loudness`).
    Lufs { lufs: f64, ceiling_dbtp: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub range: Range,
    pub rate: u32,
    /// 16 or 24.
    pub bits: u16,
    /// One WAV with the loop in a `smpl` chunk and cue markers.
    pub single: bool,
    /// `_intro.wav` + `_loop.wav` (loop range only).
    pub split: bool,
    /// A JSON sidecar with the loop points (loop range only).
    pub json: bool,
    pub stems: Stems,
    pub loudness: Loudness,
}

impl Default for Options {
    fn default() -> Self {
        Self { range: Range::Loop, rate: 48_000, bits: 16, single: true, split: true, json: true, stems: Stems::None, loudness: Loudness::Authentic }
    }
}

/// Where things are in a rendered track (samples).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub total: usize,
    /// The loop in the files: start (inclusive) and end (exclusive). It is
    /// the second pass (`wrapped`: the pass after the warm ones, right after
    /// the intro); `start` is also the length of `_intro.wav`.
    pub loop_: Option<(usize, usize)>,
    /// Where the loop region musically starts (the end of the intro proper).
    pub musical_loop_start: usize,
    /// 1 (mono) or 2 (stereo, interleaved): `tracks::channels`. Every
    /// position above counts frames.
    pub channels: u16,
    /// T49b: the console's frame ticks played by our 6502 engine and by the
    /// driver, and the times the engine stopped because its writes differed
    /// (`None`: no engine: a studio-only project, or the compiler refused).
    pub engine: Option<(u64, u64, u32)>,
    /// DC14, a loop: the passes played before the loop's (0 for a song), and
    /// whether they were left out of the file (`wrapped`: a device is on,
    /// the intro is the intro only and the tail wraps into the loop's start;
    /// otherwise the one pass before the loop is in the intro, as before).
    pub warm: usize,
    pub wrapped: bool,
    /// DC14, a song or selection: its tail reached the 10 s cap still
    /// ringing, so its last 100 ms fade out (owner, d-2026-12-10-40).
    pub faded: bool,
}

/// Progress (0..=1000) and cancel flag, shared with the UI thread.
#[derive(Default)]
pub struct Control {
    pub permille: AtomicU32,
    pub cancel: AtomicBool,
}

pub const CANCELLED: &str = "Export canceled.";

/// Which tracks a render plays: `mask` (bit per console lane type: a
/// track is in when its lane's bit is set; 0 = the project's own mute and
/// solo).
pub fn heard_for_mask(p: &Project, mask: u8) -> Vec<bool> {
    if mask == 0 {
        crate::tracks::audible(&p.arrangement, &p.mute, &p.solo)
    } else {
        p.arrangement.lanes.iter().map(|l| mask & (1 << l.layout_chan().0) != 0).collect()
    }
}

/// The loop region in ticks: the song loop (start..end).
pub fn loop_ticks(p: &Project) -> (u32, u32) {
    let end = p.loop_end_ticks.max(PPQ);
    (p.loop_start_ticks.min(end - PPQ), end)
}

/// The sidecar's `loop_start_bar`, `loop_end_bar` and `bars_in_loop` for
/// the loop `ls..le` (ticks): bar positions as the ruler numbers them, from
/// 1, a fraction being the part of that bar's own length (a short bar counts
/// whole). The meter map decides each bar's length (MT15, batch 5 spec
/// §2.8); a 4/4 song with no changes keeps the 4/4 arithmetic, so its
/// sidecar is byte-for-byte what it was.
pub fn loop_bars(meter: &MeterMap, ls: u32, le: u32) -> (f64, f64, f64) {
    if meter.is_four_four() {
        let bar = TICKS_PER_BAR as f64;
        return (ls as f64 / bar + 1.0, le as f64 / bar + 1.0, (le - ls) as f64 / bar);
    }
    let at = |t: u32| {
        let b = meter.bar_at(t as i64);
        b.number as f64 + (t as i64 - b.start) as f64 / b.len as f64
    };
    let (start, end) = (at(ls), at(le));
    (start, end, end - start)
}

/// Renders one track (the mix, or a stem with `solo`, a lane-type mask:
/// `heard_for_mask`) for `range`. Loops: intro, first pass, then
/// `passes - 1` passes replayed from the state at the start of the second
/// pass.
pub fn render(p: &Project, rate: u32, solo: u8, range: Range, passes: usize, ctl: Option<(&Control, f64, f64)>) -> Result<(Vec<f32>, Layout), String> {
    render_heard(p, rate, &heard_for_mask(p, solo), range, passes, ctl)
}

/// `render` with the tracks heard given one by one (a stem per track).
pub fn render_heard(p: &Project, rate: u32, heard: &[bool], range: Range, passes: usize, ctl: Option<(&Control, f64, f64)>) -> Result<(Vec<f32>, Layout), String> {
    // Stereo once a studio track is panned (the mix and every stem alike, so
    // stems still line up with the mix); mono otherwise, exactly as before.
    render_ch(p, rate, heard, range, passes, ctl, crate::tracks::channels(&p.arrangement, p.target))
}

/// How one file of an export is rendered (DC14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// 1 (mono) or 2 (stereo, interleaved).
    pub channels: u16,
    /// Main's devices run (the mix); a stem is pre-Main (`false`).
    pub main: bool,
    /// A loop's passes before the loop's and whether they are left out of
    /// the file (`None`: as the effects need, `warm_passes`, wrapped while a
    /// device is on); a stem takes the mix's (`Layout::warm`, `wrapped`).
    pub warm: Option<(usize, bool)>,
    /// A song or selection's whole length (frames; `None`: the body and a
    /// tail as long as the effects ring, `tail_frames`), and whether its
    /// end fades out (the tail hit the cap); a stem takes the mix's.
    pub total: Option<(usize, bool)>,
}

/// The tail after a song or selection export (frames): two seconds, or as
/// long as the effects on `m` ring above −90 dBFS (`Mixdown::fx_tail`, at
/// most 10 s), whichever is longer (d-2026-12-10-39 (1)); exactly two
/// seconds with no effect on; and whether the tail hit the cap still
/// ringing (then the export fades its last 100 ms out, d-2026-12-10-40).
/// `tps`: the tempo a synced Delay is measured at (`slowest_tps`).
pub fn tail_frames(m: &engine::Mixdown, rate: u32, tps: f64) -> (usize, bool) {
    let r = rate as f64;
    let base = (TAIL_SECONDS * r) as usize;
    if !m.has_fx() {
        return (base, false);
    }
    let (cap, quiet) = ((MAX_SONG_TAIL_SECONDS * r) as usize, (TAIL_QUIET_SECONDS * r) as usize);
    // Measured past the cap (by the quiet window), so a tail still ringing
    // there is told from one that ends just before it.
    let tail = m.fx_tail(cap + quiet, SONG_TAIL_FLOOR, quiet, tps);
    (base.max(tail.min(cap)), tail > cap)
}

/// Fades the last `CAP_FADE_SECONDS` of `out` (`channels` interleaved) out,
/// on a straight line to exactly 0 at the last frame.
fn fade_out(out: &mut [f32], channels: u16, rate: u32) {
    let ch = channels.max(1) as usize;
    let frames = out.len() / ch;
    let n = ((CAP_FADE_SECONDS * rate as f64) as usize).min(frames);
    if n < 2 {
        return;
    }
    let first = frames - n;
    for i in 0..n {
        let g = (n - 1 - i) as f32 / (n - 1) as f32;
        for v in &mut out[(first + i) * ch..(first + i + 1) * ch] {
            *v *= g;
        }
    }
}

/// The passes a loop export plays before the latch, so the loop's start
/// carries the effects' tails as continuous playback does (Live's Render as
/// Loop): the tail measured on the mixdown `m` (`Mixdown::fx_tail`) over the
/// loop's length `len`, at least one (today's two-pass loop), and exactly
/// one with no effect on.
pub fn warm_passes(m: &engine::Mixdown, rate: u32, len: usize, tps: f64) -> usize {
    if !m.has_fx() {
        return 1;
    }
    let r = rate as f64;
    let tail = m.fx_tail((MAX_TAIL_SECONDS * r) as usize, TAIL_FLOOR, (TAIL_QUIET_SECONDS * r) as usize, tps);
    tail.div_ceil(len.max(1)).max(1)
}

/// The song's slowest tempo in ticks per sample at `rate` (review G1): the
/// tempo map's slowest step, else the project's tempo. A synced Delay's tail
/// is measured at it, so its echoes are never measured closer than they
/// play.
pub fn slowest_tps(p: &Project, rate: u32) -> f64 {
    let r = rate as f64;
    match crate::tempo::map(&p.arrangement) {
        Some(m) if !m.cells().is_empty() => m.cells().iter().map(|c| c.tpc).fold(f64::INFINITY, f64::min) * chip::tables::CPU_HZ_NTSC / r,
        _ => p.bpm as f64 / 60.0 * PPQ as f64 / r,
    }
}

/// The channels a WAV export of `p` has: the NES side is mono (the
/// hardware is); otherwise stereo once a studio track is panned
/// (`tracks::channels`) or, DC14, a Delay or a Reverb is on anywhere (they
/// can make the mix stereo in the editor: then the file is stereo too, as
/// two equal sides when they don't).
pub fn export_channels(p: &Project) -> u16 {
    if p.target != crate::target::Target::None {
        return 1;
    }
    let a = &p.arrangement;
    use crate::automation::AutoOwner;
    // A device that may play (on, or switched by its envelope: review G2).
    let wide = |c: &crate::devices::Chain, o: AutoOwner| {
        c.audio.iter().any(|d| crate::devices::engine_map::may_play(a, o, d) && matches!(d.kind, crate::devices::Kind::Audio(crate::devices::AudioEffect::Delay | crate::devices::AudioEffect::Reverb)))
    };
    if wide(&a.main_devices, AutoOwner::Main) || a.lanes.iter().any(|l| wide(&l.devices, AutoOwner::Track(l.id))) {
        2
    } else {
        crate::tracks::channels(a, p.target)
    }
}

/// `render_heard` in `channels` channels.
fn render_ch(p: &Project, rate: u32, heard: &[bool], range: Range, passes: usize, ctl: Option<(&Control, f64, f64)>, channels: u16) -> Result<(Vec<f32>, Layout), String> {
    render_shaped(p, rate, heard, range, passes, ctl, Shape { channels, main: true, warm: None, total: None })
}

/// `render_heard` as `shape` says (DC14: the export's mix and stems).
pub fn render_shaped(p: &Project, rate: u32, heard: &[bool], range: Range, passes: usize, ctl: Option<(&Control, f64, f64)>, shape: Shape) -> Result<(Vec<f32>, Layout), String> {
    let channels = shape.channels;
    let (mut m, snap) = offline::mixdown_fx(p, rate, heard, true);
    if !shape.main {
        m.set_main_fx_bypass(true);
    }
    // T49b: a stem of a console project plays the mix's console (our 6502
    // engine compiled for the mix: its writes land at the mix's cycles, the
    // pulse phases with them) with the other channels silent at their
    // gains, so the stems still sum to the mix.
    if p.target != crate::target::Target::None {
        let a = &p.arrangement;
        let mix = console_mute(a, p.target, &crate::tracks::audible(a, &p.mute, &p.solo));
        let stem = console_mute(a, p.target, heard);
        m.player.driver.mute = mix & stem;
        let silent = stem & !mix;
        let mut g = a.gains(p.target);
        let mut start = [1.0; 8];
        for (lane, (g, s)) in g.iter_mut().zip(&mut start).enumerate() {
            if silent & (1 << lane) != 0 {
                (*g, *s) = (0.0, 0.0);
            }
        }
        // The stem's own share of the power-up levels (the triangle's 15)
        // has always been there, as the whole of it has in the mix; then its
        // track volumes step in at the start exactly as the mix's do. Setting
        // the zero gains as a step instead dropped the triangle's level in
        // every stem but its own: a start-up click, and the stems' starts
        // no longer summed to the mix's.
        m.player.synth.preset_gains(start);
        m.player.synth.set_gains(g);
    }
    // Progress within this track's share of the whole export.
    let report = |done: usize, total: usize| -> Result<(), String> {
        if let Some((c, from, span)) = ctl {
            if c.cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            let f = from + span * done as f64 / total.max(1) as f64;
            c.permille.store((f * 1000.0).min(1000.0) as u32, Ordering::Relaxed);
        }
        Ok(())
    };
    let run = |pl: &mut engine::Mixdown, out: &mut Vec<f32>, frames: usize, stop: Stop, base: usize, total: usize| {
        offline::run(&mut Mix(pl, &snap), Span { frames, block: CHUNK, channels, stop }, out, |done| report(base + done, total))
    };
    match range {
        Range::Loop => {
            let (ls, le) = loop_ticks(p);
            let intro = crate::tempo::samples(p, 0.0, ls as f64, rate);
            let len = crate::tempo::samples(p, ls as f64, le as f64, rate).max(1);
            let passes = passes.max(2);
            // DC14: the passes before the loop's (one with no effect on),
            // and whether they stay out of the file (a device is on: the
            // intro is the intro only, the tail wraps into the loop).
            let (warm, wrapped) = shape.warm.unwrap_or_else(|| (warm_passes(&m, rate, len, slowest_tps(p, rate)), m.has_fx()));
            let warm = warm.max(1);
            // The file: the intro, the warm passes unless wrapped, then the
            // loop's pass and the passes after it.
            let shown = if wrapped { 0 } else { warm };
            let total = intro + (shown + passes - 1) * len;
            Start { loop_start: Some(ls as f64), loop_end: Some(le as f64), seek: None }.play(&mut m.player);
            // T49b: the console through our 6502 engine, compiled over the
            // intro and the passes to the loop's (the latch replays it).
            offline::console_engine(p, &mut m, &snap, intro + (warm + 1) * len, None);
            let mut out = Vec::with_capacity(total * channels as usize);
            if wrapped {
                run(&mut m, &mut out, intro, Stop::Never, 0, total)?;
                // The warm passes play on, unwritten: the tail they leave is
                // what the loop's start carries.
                let mut warmup = Vec::with_capacity(warm * len * channels as usize);
                run(&mut m, &mut warmup, warm * len, Stop::Never, intro, total)?;
            } else {
                run(&mut m, &mut out, intro + warm * len, Stop::Never, 0, total)?;
            }
            // The latch: the whole emulator (console, studio voices, effects,
            // Main) at the start of the loop's pass.
            let latch = m.clone();
            // The engine's frame counts: the latch's, then each pass's own.
            let mut engine = engine_frames(&latch);
            for k in shown..shown + passes - 1 {
                let mut q = latch.clone();
                run(&mut q, &mut out, len, Stop::Never, intro + k * len, total)?;
                if let (Some((e, d, x)), Some(l), Some(p)) = (engine, engine_frames(&latch), engine_frames(&q)) {
                    engine = Some((e + p.0 - l.0, d + p.1 - l.1, x + p.2 - l.2));
                }
            }
            Ok((out, Layout { total, loop_: Some((intro + shown * len, intro + (shown + 1) * len)), musical_loop_start: intro, channels, engine, warm, wrapped, faded: false }))
        }
        Range::Song | Range::Selection { .. } => {
            let (start, end) = match range {
                Range::Selection { start, end } => (start, end.max(start + 1)),
                _ => (0, crate::export::song_end_ticks(p).max(PPQ)),
            };
            let body = crate::tempo::samples(p, start as f64, end as f64, rate);
            // DC14: the effects' tails ring out (a stem: the mix's length).
            let (total, faded) = shape.total.unwrap_or_else(|| {
                let (tail, capped) = tail_frames(&m, rate, slowest_tps(p, rate));
                (body + tail, capped)
            });
            Start { loop_start: None, loop_end: Some(crate::NO_LOOP_TICKS), seek: Some(start as f64) }.play(&mut m.player);
            offline::console_engine(p, &mut m, &snap, total, Some(body));
            let mut out = Vec::with_capacity(total * channels as usize);
            // Stop so held notes release and their tails ring out.
            run(&mut m, &mut out, total, Stop::At(body), 0, total)?;
            if faded {
                fade_out(&mut out, channels, rate);
            }
            Ok((out, Layout { total, loop_: None, musical_loop_start: 0, channels, engine: engine_frames(&m), warm: 0, wrapped: false, faded }))
        }
    }
}

/// The engine's frame counts in `m`: frames played by our 6502 engine, by
/// the driver, and the times the engine stopped because its writes differed.
fn engine_frames(m: &engine::Mixdown) -> Option<(u64, u64, u32)> {
    let s = m.player.console.as_ref()?.stats;
    Some((s.engine_frames, s.driver_frames, s.differed))
}

// ───────────────────────────── loudness ─────────────────────────────

/// (integrated LUFS, true peak dBTP, sample peak dBFS) of mono audio.
pub fn measure(x: &[f32], rate: u32) -> Result<(f64, f64, f64), String> {
    measure_ch(x, rate, 1)
}

/// `measure` for `channels` interleaved channels (the true peak is the
/// louder channel's). Mono counts as one channel, as BS.1770 maps it by
/// default: the preset bank's level report and its targets are on this
/// scale (`presets/levels.json`).
pub fn measure_ch(x: &[f32], rate: u32, channels: u16) -> Result<(f64, f64, f64), String> {
    measure_with(x, rate, channels, false)
}

/// `measure_ch` as an exported file plays: mono measured as dual mono
/// (owner, d-2026-12-10-30 c), since a game or a streaming service plays a
/// mono file on two speakers. The export's LUFS target is on this scale.
pub fn measure_played(x: &[f32], rate: u32, channels: u16) -> Result<(f64, f64, f64), String> {
    measure_with(x, rate, channels, true)
}

fn measure_with(x: &[f32], rate: u32, channels: u16, dual_mono: bool) -> Result<(f64, f64, f64), String> {
    use ebur128::{Channel, EbuR128, Mode};
    let ch = channels.max(1) as u32;
    let mut m = EbuR128::new(ch, rate, Mode::I | Mode::TRUE_PEAK).map_err(|e| format!("{e:?}"))?;
    if ch == 1 && dual_mono {
        m.set_channel(0, Channel::DualMono).map_err(|e| format!("{e:?}"))?;
    }
    m.add_frames_f32(x).map_err(|e| format!("{e:?}"))?;
    let lufs = m.loudness_global().map_err(|e| format!("{e:?}"))?;
    let mut tp = 0f64;
    for c in 0..ch {
        tp = tp.max(m.true_peak(c).map_err(|e| format!("{e:?}"))?);
    }
    let peak = x.iter().fold(0f32, |a, v| a.max(v.abs())) as f64;
    Ok((lufs, 20.0 * tp.max(1e-12).log10(), 20.0 * peak.max(1e-12).log10()))
}

/// The gain the loudness option asks for, measured on the mix. Returns
/// (gain, note for the report): a sentence for the export's result line,
/// empty for the default (the chip's own level: nothing to say; MS6, F13).
pub fn loudness_gain(mix: &[f32], rate: u32, l: Loudness) -> Result<(f32, String), String> {
    loudness_gain_ch(mix, rate, 1, l)
}

/// `loudness_gain` for `channels` interleaved channels. For a LUFS target
/// this is the one gain only; the export also applies the limiter's curve
/// (`loudness_curve`).
pub fn loudness_gain_ch(mix: &[f32], rate: u32, channels: u16, l: Loudness) -> Result<(f32, String), String> {
    let (curve, note) = loudness_curve(mix, rate, channels, None, l)?;
    Ok((curve.gain(), note))
}

/// The loudness stage's gain: one number, or one per frame (a LUFS target:
/// the gain times the limiter's).
#[derive(Clone, Debug, PartialEq)]
pub enum Curve {
    Gain(f32),
    Frames { gain: f32, frames: Vec<f32>, outcome: crate::loudness::Outcome },
}

impl Curve {
    /// The one gain (without the limiter).
    pub fn gain(&self) -> f32 {
        match self {
            Curve::Gain(g) | Curve::Frames { gain: g, .. } => *g,
        }
    }

    /// Multiplies `x` (interleaved `channels`) by the curve.
    pub fn apply(&self, x: &mut [f32], channels: u16) {
        let ch = channels.max(1) as usize;
        match self {
            Curve::Gain(g) if *g == 1.0 => {}
            Curve::Gain(g) => x.iter_mut().for_each(|v| *v *= g),
            Curve::Frames { frames, .. } => {
                let last = frames.last().copied().unwrap_or(1.0);
                for (i, v) in x.iter_mut().enumerate() {
                    *v *= frames.get(i / ch).copied().unwrap_or(last);
                }
            }
        }
    }
}

/// The loudness stage for the mix `mix` (a loop export: `loop_`, frames,
/// measured as it repeats) and the report's sentence.
pub fn loudness_curve(mix: &[f32], rate: u32, channels: u16, loop_: Option<(usize, usize)>, l: Loudness) -> Result<(Curve, String), String> {
    match l {
        Loudness::Authentic => Ok((Curve::Gain(1.0), String::new())),
        Loudness::Peak { dbfs } => {
            let peak = mix.iter().fold(0f32, |a, v| a.max(v.abs())).max(1e-9);
            let g = 10f64.powf(dbfs / 20.0) as f32 / peak;
            Ok((Curve::Gain(g), format!("Peak level set to {dbfs:.1} dBFS (gain {:+.2} dB).", 20.0 * (g as f64).log10())))
        }
        Loudness::Lufs { lufs, ceiling_dbtp } => {
            let Some(lv) = crate::loudness::level(mix, rate, channels, loop_, lufs, ceiling_dbtp)? else {
                return Ok((Curve::Gain(1.0), "The song is silent: its level is unchanged.".into()));
            };
            let o = lv.outcome;
            let what = if loop_.is_some() { "the loop" } else { "the song" };
            let note = if o.capped {
                // Owner, d-2026-12-10-44: as loud as the cap allows, said plainly.
                format!(
                    "Loudness of {what} reached {:.1} LUFS, not {lufs:.1}: more would squash the drums and other attacks (the true-peak limiter already takes {:.1} dB off the loudest moments, its most).",
                    o.lufs, o.limited_db
                )
            } else {
                let at = if (o.lufs - lufs).abs() <= 0.05 { format!("{lufs:.1} LUFS") } else { format!("{:.1} LUFS (asked for {lufs:.1})", o.lufs) };
                if o.limited_db >= 0.05 {
                    format!(
                        "Loudness of {what} set to {at} (gain {:+.2} dB); a true-peak limiter takes up to {:.1} dB off the loudest moments, so the true peak stays at {:.1} dBTP or under.",
                        o.gain_db,
                        o.limited_db,
                        ceiling_dbtp.min(0.0)
                    )
                } else {
                    format!("Loudness of {what} set to {at} (gain {:+.2} dB), true peak {:.1} dBTP.", o.gain_db, o.true_peak)
                }
            };
            Ok((Curve::Frames { gain: 10f64.powf(o.gain_db / 20.0) as f32, frames: lv.curve, outcome: o }, note))
        }
    }
}

// ───────────────────────────── WAV files ─────────────────────────────

/// Quantises to `bits` (16 or 24) signed integers, rounding, clamped.
pub fn quantize(x: f32, bits: u16) -> i32 {
    let full = if bits == 24 { 8_388_607.0 } else { 32_767.0 };
    let lo = if bits == 24 { -8_388_608 } else { -32_768 };
    ((x as f64 * full).round() as i64).clamp(lo, full as i64) as i32
}

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(id);
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

/// Mono PCM WAV. With a loop: a `smpl` chunk (one forward loop, end
/// inclusive as the format defines it, infinite) plus `cue ` points and
/// `LIST/adtl` labels "Loop Start" / "Loop End".
pub fn wav_bytes(x: &[f32], rate: u32, bits: u16, loop_: Option<(usize, usize)>) -> Vec<u8> {
    wav_bytes_ch(x, rate, bits, 1, loop_)
}

/// `wav_bytes` for `channels` interleaved channels; the loop is in frames.
pub fn wav_bytes_ch(x: &[f32], rate: u32, bits: u16, channels: u16, loop_: Option<(usize, usize)>) -> Vec<u8> {
    let width = (bits / 8) as usize;
    let ch = channels.max(1);
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&ch.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * width as u32 * ch as u32).to_le_bytes());
    fmt.extend_from_slice(&((width * ch as usize) as u16).to_le_bytes());
    fmt.extend_from_slice(&bits.to_le_bytes());
    let mut data = Vec::with_capacity(x.len() * width);
    for &s in x {
        data.extend_from_slice(&quantize(s, bits).to_le_bytes()[..width]);
    }
    let mut body = b"WAVE".to_vec();
    chunk(&mut body, b"fmt ", &fmt);
    if let Some((a, b)) = loop_ {
        let mut smpl = Vec::new();
        for v in [0u32, 0, 1_000_000_000 / rate, 60, 0, 0, 0, 1, 0] {
            smpl.extend_from_slice(&v.to_le_bytes());
        }
        for v in [1u32, 0, a as u32, (b - 1) as u32, 0, 0] {
            smpl.extend_from_slice(&v.to_le_bytes());
        }
        chunk(&mut body, b"smpl", &smpl);
        let mut cue = 2u32.to_le_bytes().to_vec();
        for (id, pos) in [(1u32, a as u32), (2, b as u32)] {
            cue.extend_from_slice(&id.to_le_bytes());
            cue.extend_from_slice(&pos.to_le_bytes());
            cue.extend_from_slice(b"data");
            cue.extend_from_slice(&0u32.to_le_bytes());
            cue.extend_from_slice(&0u32.to_le_bytes());
            cue.extend_from_slice(&pos.to_le_bytes());
        }
        chunk(&mut body, b"cue ", &cue);
        let mut adtl = b"adtl".to_vec();
        for (id, name) in [(1u32, "Loop Start"), (2, "Loop End")] {
            let mut l = id.to_le_bytes().to_vec();
            l.extend_from_slice(name.as_bytes());
            l.push(0);
            chunk(&mut adtl, b"labl", &l);
        }
        chunk(&mut body, b"LIST", &adtl);
    }
    chunk(&mut body, b"data", &data);
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(body.len() as u32).to_le_bytes());
    out.extend_from_slice(&body);
    out
}

/// What a test (or a curious user) reads back from an exported WAV:
/// (samples as integers, rate, bits, smpl loop start..end exclusive).
pub type WavRead = (Vec<i32>, u32, u16, Option<(usize, usize)>);

pub fn read_wav(b: &[u8]) -> Result<WavRead, String> {
    if b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("not a WAV".into());
    }
    let (mut rate, mut bits, mut data, mut lp) = (0, 0, None, None);
    let mut i = 12;
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().unwrap()) as usize;
        let body = b.get(i + 8..i + 8 + len).ok_or("truncated chunk")?;
        match id {
            b"fmt " if len >= 16 => {
                rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
                bits = u16::from_le_bytes(body[14..16].try_into().unwrap());
            }
            b"smpl" if len >= 60 => {
                let at = |o: usize| u32::from_le_bytes(body[o..o + 4].try_into().unwrap()) as usize;
                lp = Some((at(44), at(48) + 1));
            }
            b"data" => data = Some(body),
            _ => {}
        }
        i += 8 + len + (len & 1);
    }
    let data = data.ok_or("no data")?;
    let w = (bits / 8) as usize;
    if w == 0 {
        return Err("no fmt".into());
    }
    let x = data
        .chunks_exact(w)
        .map(|c| if w == 3 { i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8 } else { i16::from_le_bytes([c[0], c[1]]) as i32 })
        .collect();
    Ok((x, rate, bits, lp))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("Can't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("Can't save {}: {e}", path.display()))
}

// ───────────────────────────── the whole export ─────────────────────────────

/// What an export did: files written and notes for the user.
#[derive(Debug, Default)]
pub struct Report {
    pub files: Vec<PathBuf>,
    pub notes: Vec<String>,
    pub layout: Option<Layout>,
    /// A LUFS target's result (XP1): the gain, the limiting, the loudness
    /// reached and whether the limiter's cap held it short.
    pub level: Option<crate::loudness::Outcome>,
}

/// The export note for studio-track automation (Batch 5): which tracks and
/// lanes are rendered into the audio but have no hardware equivalent.
/// `None` when no studio track is automated.
pub fn studio_automation_note(p: &Project) -> Option<String> {
    let a = &p.arrangement;
    let mut parts = Vec::new();
    for l in a.lanes.iter().filter(|l| a.console(l, p.target).is_none()) {
        let owner = crate::automation::AutoOwner::Track(l.id);
        let names: Vec<String> = a
            .automation
            .automated(owner)
            .iter()
            .filter_map(|id| crate::automation::Automation::param_of(&a.lanes, owner, id).map(|p| p.name.to_string()))
            .collect();
        if !names.is_empty() {
            parts.push(format!("{} ({})", l.name, names.join(", ")));
        }
    }
    (!parts.is_empty()).then(|| {
        format!(
            "Automation on Studio only parts is in the audio, but the NES can't play it: {}. Automation on a part with a voice plays as the chip's own changes, once a frame.",
            parts.join("; ")
        )
    })
}

/// File-name text: lower case, anything but letters and digits as "_".
fn file_word(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

/// Each rendered file and its name ("mix", a track or a group) with the
/// tracks it plays. Batch 4a: **stems are per track** (named after it; two
/// tracks with one name get "_2", "_3"…).
/// On the NES side a part with no voice gets no stem (d-2026-12-08-23): its
/// name is in the second list. Group stems (IN1): the third list names the
/// parts left out of them (no voice on the NES side), the fourth the groups
/// with no part that plays (no file).
#[allow(clippy::type_complexity)]
fn files(p: &Project, o: &Options) -> (Vec<(String, Vec<bool>)>, Vec<String>, Vec<String>, Vec<String>) {
    let mut t = vec![("mix".to_string(), heard_for_mask(p, 0))];
    let mut unvoiced = Vec::new();
    let mut group_silent = Vec::new();
    let mut empty_groups = Vec::new();
    match &o.stems {
        Stems::None => {}
        Stems::Channels => {
            let n = p.arrangement.lanes.len();
            for (i, l) in p.arrangement.lanes.iter().enumerate() {
                if p.target != crate::target::Target::None && p.arrangement.console(l, p.target).is_none() {
                    unvoiced.push(l.name.clone());
                    continue;
                }
                let mut name = file_word(&l.name);
                let mut k = 2;
                while t.iter().any(|x| x.0 == name) {
                    name = format!("{}_{k}", file_word(&l.name));
                    k += 1;
                }
                t.push((name, (0..n).map(|j| j == i).collect()));
            }
        }
        // A group stem leaves out its silent parts (IN1, d-2026-12-09b-6):
        // on the NES side a part with no voice is named in the note, and a
        // group with no part that plays gets no file.
        Stems::Groups(g) => {
            for x in g.iter().filter(|x| x.lanes != 0) {
                let mask = heard_for_mask(p, x.lanes);
                let heard = crate::side::voiced(&p.arrangement, p.target, &mask);
                for (l, _) in p.arrangement.lanes.iter().zip(mask.iter().zip(&heard)).filter(|(_, (m, h))| **m && !**h) {
                    if !group_silent.contains(&l.name) {
                        group_silent.push(l.name.clone());
                    }
                }
                if heard.iter().any(|&h| h) {
                    t.push((file_word(&x.name), heard));
                } else {
                    empty_groups.push(x.name.clone());
                }
            }
        }
    }
    // The WAV sounds like what you hear (d-2026-12-08-21): on the NES side
    // a part with no voice is silent, in the mix and in its stem, as in the
    // editor (`side::voiced`). The Studio side (`p.target` is none there,
    // `side::audio_export`) plays every part. Only the dialog's export:
    // `render` and the corpus's `export::render_channels` are unchanged.
    for (_, h) in &mut t {
        *h = crate::side::voiced(&p.arrangement, p.target, h);
    }
    (t, unvoiced, group_silent, empty_groups)
}

/// The summary's words for group stems' silent parts and the groups left
/// without a file (IN1).
fn group_notes(silent: &[String], empty: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    match silent {
        [] => {}
        [one] => out.push(format!("{one}: no voice on the NES, left out of its group stem.")),
        more => out.push(format!("{}: no voice on the NES, left out of their group stems.", more.join(", "))),
    }
    match empty {
        [] => {}
        [one] => out.push(format!("{one}: no part plays in this group, no stem written.")),
        more => out.push(format!("{}: no part plays in these groups, no stems written.", more.join(", "))),
    }
    out
}

/// The summary's words for the parts left without a stem on the NES side.
fn no_stem_note(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!("{one}: no voice on the NES, no stem written.")),
        more => Some(format!("{}: no voice on the NES, no stems written.", more.join(", "))),
    }
}

/// Renders and writes everything `o` asks for into `dir`, named after `base`.
/// Runs on a worker thread; `ctl` reports progress and can cancel.
pub fn export(p: &Project, o: &Options, dir: &Path, base: &str, ctl: &Control) -> Result<Report, String> {
    let (tracks, unvoiced, group_silent, empty_groups) = files(p, o);
    // The NES side is mono (d-2026-12-08-23): what it plays is the console,
    // centred, so the count never depends on the silent parts with no voice.
    // The Studio side (no console here, `side::audio_export`) as before.
    let channels = export_channels(p);
    let share = 1.0 / tracks.len() as f64;
    let mut rendered: Vec<(String, Vec<f32>, Layout)> = Vec::with_capacity(tracks.len());
    for (i, (name, heard)) in tracks.iter().enumerate() {
        // DC14: the mix (first) runs Main's devices and measures the loop's
        // warm-up; the stems are pre-Main, on the mix's layout.
        let shape = match rendered.first() {
            None => Shape { channels, main: true, warm: None, total: None },
            Some((_, _, l)) => Shape { channels, main: false, warm: l.loop_.map(|_| (l.warm, l.wrapped)), total: Some((l.total, l.faded)) },
        };
        let (x, layout) = render_shaped(p, o.rate, heard, o.range, 2, Some((ctl, i as f64 * share, share)), shape)?;
        rendered.push((name.clone(), x, layout));
    }
    let layout = rendered[0].2;
    let ch = layout.channels.max(1);
    // XP1: a loop export is leveled as it repeats (the loop's loudness, the
    // limiter continuous across the join and the seam).
    let (curve, note) = loudness_curve(&rendered[0].1, o.rate, ch, layout.loop_, o.loudness)?;
    let gain = curve.gain();
    let mut report = Report { layout: Some(layout), level: match &curve { Curve::Frames { outcome, .. } => Some(*outcome), _ => None }, ..Default::default() };
    if !note.is_empty() {
        report.notes.push(note);
    }
    // Batch 5: automation is in the audio. A locked track's plays as the
    // chip's per-frame register writes (as a game's sound driver would);
    // a studio track's has no hardware equivalent: said, never dropped.
    if let Some(n) = studio_automation_note(p) {
        report.notes.push(n);
    }
    report.notes.extend(group_notes(&group_silent, &empty_groups));
    if let Some(n) = no_stem_note(&unvoiced) {
        report.notes.push(n);
    }
    // The stems keep the mix's gain, frame for frame (the limiter's too),
    // so they still add up to the mix before Main.
    for (_, x, _) in rendered.iter_mut() {
        curve.apply(x, ch);
    }
    // Stems never clip (owner, d-2026-12-10-41): if one would pass −1 dBFS,
    // every stem gets the same cut (the mix doesn't), so they stay under it
    // and still add up to each other.
    let ceil = engine::mixdown::LIMIT_CEIL;
    let stems_peak = rendered.iter().skip(1).flat_map(|(_, x, _)| x.iter()).fold(0f32, |a, v| a.max(v.abs()));
    if stems_peak > ceil {
        let cut = ceil / stems_peak;
        for (_, x, _) in rendered.iter_mut().skip(1) {
            for v in x.iter_mut() {
                *v *= cut;
            }
        }
        report.notes.push(format!("The stems are turned down by {:.1} dB, all alike, so none passes -1 dBFS; they still add up to each other.", -20.0 * cut.log10()));
    }
    let peak = rendered[0].1.iter().fold(0f32, |a, v| a.max(v.abs()));
    if peak > 1.0 {
        report.notes.push(format!("The mix peaks at {:+.1} dBFS and clips; pick a loudness option to fix it.", 20.0 * peak.log10()));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("Can't create {}: {e}", dir.display()))?;
    let stem = |name: &str| if name == "mix" { base.to_string() } else { format!("{base}_stem_{name}") };
    for (name, x, l) in &rendered {
        let n = stem(name);
        match l.loop_ {
            Some((a, b)) => {
                if o.single {
                    let f = dir.join(format!("{n}.wav"));
                    write(&f, &wav_bytes_ch(&x[..b * ch as usize], o.rate, o.bits, ch, Some((a, b))))?;
                    report.files.push(f);
                }
                if o.split {
                    let k = ch as usize;
                    // A loop from the song's start has no intro: no file
                    // (owner, d-2026-12-10-41).
                    for (suffix, part) in [("intro", &x[..a * k]), ("loop", &x[a * k..b * k])].into_iter().filter(|(_, part)| !part.is_empty()) {
                        let f = dir.join(format!("{n}_{suffix}.wav"));
                        write(&f, &wav_bytes_ch(part, o.rate, o.bits, ch, None))?;
                        report.files.push(f);
                    }
                }
            }
            None => {
                let f = dir.join(format!("{n}.wav"));
                write(&f, &wav_bytes_ch(x, o.rate, o.bits, ch, None))?;
                report.files.push(f);
            }
        }
    }
    if let (true, Some((a, b))) = (o.json, layout.loop_) {
        let (ls, le) = loop_ticks(p);
        let (start_bar, end_bar, bars_in_loop) = loop_bars(&p.arrangement.meter, ls, le);
        let names: Vec<String> = rendered.iter().map(|(n, _, _)| stem(n)).collect();
        let j = serde_json::json!({
            "format": "cartwave-loop",
            "version": 1,
            "sample_rate": o.rate,
            "bits": o.bits,
            "channels": ch,
            "loop_start_sample": a,
            "loop_end_sample": b,
            "loop_length_samples": b - a,
            "intro_samples": a,
            "musical_loop_start_sample": layout.musical_loop_start,
            "bpm": p.bpm,
            "loop_start_bar": start_bar,
            "loop_end_bar": end_bar,
            "bars_in_loop": bars_in_loop,
            "gain_db": 20.0 * (gain as f64).log10(),
            "master_gain_db": if p.master_db.is_finite() { serde_json::json!(p.master_db) } else { serde_json::json!("-inf") },
            "tracks": names,
            "files": {
                "single": o.single.then(|| format!("{base}.wav")),
                "intro": (o.split && a > 0).then(|| format!("{base}_intro.wav")),
                "loop": o.split.then(|| format!("{base}_loop.wav")),
            },
            "note": "Play from sample 0; when playback reaches loop_end_sample, continue at loop_start_sample. With the split files: play the intro once, then repeat the loop file.",
        });
        let f = dir.join(format!("{base}.json"));
        write(&f, serde_json::to_string_pretty(&j).map_err(|e| e.to_string())?.as_bytes())?;
        report.files.push(f);
    }
    ctl.permille.store(1000, Ordering::Relaxed);
    Ok(report)
}

/// The sum of the stems against the mix: (RMS error relative to the mix's
/// RMS, peak error in dBFS), both in dB. The 2A03's mixer is non-linear, so
/// solo renders don't add up to the mix.
pub fn sum_error(mix: &[f32], stems: &[&[f32]]) -> (f64, f64) {
    let (mut e2, mut m2, mut peak) = (0f64, 0f64, 0f64);
    for (i, &m) in mix.iter().enumerate() {
        let s: f64 = stems.iter().map(|x| x[i] as f64).sum();
        let d = s - m as f64;
        e2 += d * d;
        m2 += (m as f64) * (m as f64);
        peak = peak.max(d.abs());
    }
    (10.0 * (e2 / m2.max(1e-30)).log10(), 20.0 * peak.max(1e-12).log10())
}
