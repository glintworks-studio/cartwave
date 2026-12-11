//! DC14, batch 4's exit: exports carry the device chains (batch 4 review F6).
//!
//! - The WAV export runs every track's chain and Main's, as the editor does
//!   (`offline::mixdown_fx`): the editor (the audio thread's core, fed the
//!   app's commands from DC3's `FxSync`, in small callbacks) and the export
//!   (4096-frame blocks) are the same, sample for sample, under a tempo map
//!   too (DC12's finding: the chain's tempo per control block).
//! - A loop's start carries the effects' tails (Live's Render as Loop): the
//!   loop comes after as many passes as the tail needs.
//! - Stems are pre-Main: they sum to the mix before Main's devices.
//! - The NES files (NSF, NSFe, ROM) are the same bytes whatever audio
//!   effects the project has.
//! - No export with effects passes full scale (d-2026-12-10-29).
//! - A project with every device off exports exactly as one with none (the
//!   corpus and golden tests hold the no-device projects bit for bit).
//!
//! Until DC10-DC13 merge, the engine's effects pass the signal through;
//! where a check needs a real sound it says so (`real`).

use std::sync::Arc;
use std::time::Instant;

use engine::core::{Core, Garbage};
use engine::{rtrb, Command, FxKind, ParamId};
use ui::automation::{AutoOwner, Envelope, Pt};
use ui::devices::engine_map::FxSync;
use ui::devices::{AudioEffect, Kind};
use ui::file::{self, Project};
use ui::game_export::{self as gx, Range, Shape};
use ui::offline::{self, Mix, Span, Start, Stop};
use ui::parts::Side;
use ui::state::{db_to_gain, Target, TICKS_PER_BAR};

const RATE: u32 = 48_000;
const SECONDS: f64 = 8.0;

fn load(rel: &str) -> Project {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The demo band (Famicom + VRC6) at Main 0 dB (the editor's fader ramps to
/// a value sent to it; the export starts there).
fn demo() -> Project {
    let mut p = load("docs/songs/v13/demo_band.cartwave");
    p.master_db = 0.0;
    assert_eq!(p.target, Target::FamicomVrc6);
    p
}

/// Whether the engine's `k` has its sound (its parameters) yet.
fn real(k: FxKind) -> bool {
    !k.params().is_empty()
}

fn kind_of(e: AudioEffect) -> FxKind {
    ui::devices::engine_map::fx_kind(e)
}

/// Adds `e` to `owner`'s chain with the named parameters set (by the
/// engine's names; a stub without them keeps its values). Returns its id.
fn add(p: &mut Project, owner: AutoOwner, e: AudioEffect, set: &[(&str, f32)]) -> u32 {
    let a = &mut p.arrangement;
    let id = a.add_device(owner, Kind::Audio(e), None).expect("added");
    let chain = match owner {
        AutoOwner::Main => &mut a.main_devices,
        AutoOwner::Track(t) => &mut a.lanes.iter_mut().find(|l| l.id == t).unwrap().devices,
    };
    let d = chain.audio.iter_mut().find(|d| d.id == id).unwrap();
    let params = kind_of(e).params();
    for &(name, v) in set {
        if let Some(i) = params.iter().position(|q| q.name == name) {
            d.values[i] = v;
        }
    }
    id
}

fn track(p: &Project, i: usize) -> AutoOwner {
    AutoOwner::Track(p.arrangement.lanes[i].id)
}

/// A tempo map: the song's tempo, then 75 % of it from bar 2, then back
/// from bar 3 (steps), so a synced Delay's echo crosses changes.
fn tempo_map(p: &mut Project) {
    let (b, t) = (TICKS_PER_BAR, p.bpm);
    *p.arrangement.automation.edit(&(AutoOwner::Main, ui::tempo::ID.to_string())) =
        Envelope::new(vec![Pt::new(0, t), Pt::new(2 * b, t), Pt::new(2 * b, 0.75 * t), Pt::new(3 * b, 0.75 * t), Pt::new(3 * b, t)]);
}

/// The Studio side of the demo, with effects on three tracks and on Main
/// (a synced ping-pong Delay, a long Reverb, a Compressor; Main: a
/// Compressor, a Reverb and a Limiter driving +12 dB into the last
/// limiter), under a tempo map.
fn studio_fx() -> Project {
    let mut p = ui::side::project_on(&demo(), Side::Studio);
    tempo_map(&mut p);
    let (t0, t1, t2) = (track(&p, 0), track(&p, 1), track(&p, 2));
    add(&mut p, t0, AudioEffect::Delay, &[("Sync", 1.0), ("Beats", 0.75), ("Feedback", 60.0), ("Ping-pong", 1.0), ("Mix", 40.0)]);
    add(&mut p, t1, AudioEffect::Reverb, &[("Decay", 6.0), ("Mix", 40.0)]);
    add(&mut p, t2, AudioEffect::Compressor, &[("Threshold", -30.0), ("Ratio", 8.0), ("Makeup", 6.0)]);
    add(&mut p, AutoOwner::Main, AudioEffect::Compressor, &[("Threshold", -24.0), ("Ratio", 4.0)]);
    add(&mut p, AutoOwner::Main, AudioEffect::Reverb, &[("Decay", 2.0), ("Mix", 20.0)]);
    add(&mut p, AutoOwner::Main, AudioEffect::Limiter, &[("Gain", 12.0), ("Ceiling", 0.0)]);
    p
}

/// The editor: the audio thread's core, set up as the app sets it up (the
/// song, the rack, the effects by `FxSync`'s commands, the console and its
/// 6502 engine for a console project), in `callback`-frame callbacks; the
/// first `frames` frames, stereo, interleaved.
fn editor(p: &Project, callback: usize, frames: usize) -> Vec<f32> {
    let a = &p.arrangement;
    let heard = ui::side::voiced(a, p.target, &ui::tracks::audible(a, &p.mute, &p.solo));
    let (mut tx, rx) = rtrb::RingBuffer::new(1024);
    let (gtx, mut grx) = rtrb::RingBuffer::<Garbage>::new(64);
    let mut c = Core::new(RATE, rx, gtx, Arc::new(engine::Shared::default()), Instant::now());
    let snap = a.song_snapshot(p.target, 1);
    let params = a.console_params(p.target);
    let mut cmds = vec![
        Command::Vrc6(p.target.vrc6()),
        Command::Bpm(p.bpm as f64),
        Command::Filter(p.filter),
        Command::LaneGains(a.gains(p.target)),
        Command::LoopStart(0.0),
        Command::LoopEnd(ui::NO_LOOP_TICKS),
        Command::Mute(ui::tracks::console_mute(a, p.target, &heard)),
        Command::Solo(0),
    ];
    for lane in 0..engine::LANES {
        for &id in ParamId::for_lane(lane) {
            cmds.push(Command::Param { lane: lane as u8, id, value: params.get(lane, id) as i8 });
        }
    }
    cmds.push(Command::Song(Box::new(snap.clone())));
    let shape = a.rack_shape(p.target);
    if !shape.is_empty() {
        cmds.push(Command::Rack(ui::tracks::build_rack(&shape, &mut Vec::new(), a, &heard)));
    }
    cmds.extend(FxSync::new().sync(a, p.target, RATE as f64));
    // XP3: the NES side bypasses Main (the app's `sync_tracks`).
    cmds.push(Command::MainBypass(p.target != Target::None));
    cmds.push(Command::MasterGain(db_to_gain(p.master_db)));
    if let Some(live) = offline::live_console(p, &snap, RATE, &heard, p.bpm as f64, 0.0, ui::NO_LOOP_TICKS) {
        cmds.push(Command::Console(live.expect("compiles")));
    }
    cmds.push(Command::Play);
    for cmd in cmds {
        assert!(tx.push(cmd).is_ok());
    }
    let mut out = Vec::with_capacity(frames * 2 + callback * 2);
    let mut buf = vec![0f32; callback * 2];
    while out.len() < frames * 2 {
        c.process(&mut buf, 2, 30_000_000);
        while grx.pop().is_ok() {}
        out.extend_from_slice(&buf);
    }
    out.truncate(frames * 2);
    out
}

/// The dialog's WAV export of the whole song (its mix), as `game_export`
/// renders it, in `channels`.
fn export(p: &Project, channels: u16) -> (Vec<f32>, gx::Layout) {
    let heard = ui::side::voiced(&p.arrangement, p.target, &gx::heard_for_mask(p, 0));
    gx::render_shaped(p, RATE, &heard, Range::Song, 2, None, Shape { channels, main: true, warm: None, total: None }).unwrap()
}

/// The same render without any chain (the path before this ticket).
fn without_chains(p: &Project, frames: usize, channels: u16) -> Vec<f32> {
    let heard = ui::side::voiced(&p.arrangement, p.target, &gx::heard_for_mask(p, 0));
    let (mut m, snap) = offline::mixdown(p, RATE, &heard, true);
    Start { loop_start: None, loop_end: Some(ui::NO_LOOP_TICKS), seek: Some(0.0) }.play(&mut m.player);
    offline::console_engine(p, &mut m, &snap, frames, None);
    offline::render(&mut Mix(&mut m, &snap), Span { frames, block: 4096, channels, stop: Stop::Never })
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

fn first_diff(a: &[f32], b: &[f32]) -> Option<usize> {
    a.iter().zip(b).position(|(x, y)| x.to_bits() != y.to_bits())
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0f32, |m, x| m.max(x.abs()))
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// The exit check: with effects on tracks and on Main, under a tempo map,
/// the editor plays what the WAV export writes, sample for sample, at
/// callback sizes that don't divide the export's blocks or the effects'
/// control blocks.
#[test]
fn the_editor_plays_what_the_wav_exports() {
    let p = studio_fx();
    assert!(ui::tempo::map(&p.arrangement).is_some(), "a tempo map");
    let (x, layout) = export(&p, 2);
    assert_eq!(layout.channels, 2);
    let frames = ((SECONDS * RATE as f64) as usize).min(x.len() / 2);
    let x = &x[..frames * 2];
    assert!(peak(x) > 0.05, "it plays: peak {}", peak(x));
    if real(FxKind::Delay) && real(FxKind::Reverb) {
        assert_ne!(bits(&without_chains(&p, frames, 2)), bits(x), "the chains are in the export");
    }
    for callback in [256, 441, 512] {
        let ed = editor(&p, callback, frames);
        let first = first_diff(&ed, x);
        assert_eq!(first, None, "{callback}-frame editor ≠ export from frame {:?}", first.map(|i| i / 2));
    }
    eprintln!("editor = export: {frames} frames, peak {:.2} dBFS", db(peak(x) as f64));
}

/// The NES side: the console, mono, with Main bypassed (XP3,
/// d-2026-12-10-39 4: Main's Compressor and Limiter play in neither): the
/// file is the editor's left channel, which is its right, and both are the
/// console mix with no chain at all.
#[test]
fn the_nes_side_editor_plays_what_its_mono_wav_exports() {
    let mut p = demo();
    add(&mut p, AutoOwner::Main, AudioEffect::Compressor, &[("Threshold", -24.0), ("Ratio", 6.0), ("Makeup", 6.0)]);
    add(&mut p, AutoOwner::Main, AudioEffect::Limiter, &[("Gain", 9.0), ("Ceiling", -0.5)]);
    assert_eq!(gx::export_channels(&p), 1);
    let (x, _) = export(&p, 1);
    let frames = ((SECONDS * RATE as f64) as usize).min(x.len());
    let x = &x[..frames];
    let ed = editor(&p, 441, frames);
    let left: Vec<f32> = ed.chunks(2).map(|f| f[0]).collect();
    assert!(ed.chunks(2).all(|f| f[0].to_bits() == f[1].to_bits()), "the editor is dual mono");
    assert_eq!(first_diff(&left, x), None, "editor ≠ export");
    assert_eq!(bits(&without_chains(&p, frames, 1)), bits(x), "the NES side bypasses Main: the export is the console mix");
}

/// A Studio project with a one-bar loop from bar 3: a few notes in the
/// first bar (the intro) and in the second half of the loop's bar (its
/// first half has only what rings on), with tails much longer than
/// the loop: a Delay at 85 % feedback on the part and a 10 s Reverb on Main.
fn looped() -> Project {
    looped_with(true)
}

/// `looped`; `in_loop: false`: no notes in the loop's bar, so the loop holds
/// only the tail ringing on (and its dry part is silent: the emulator's
/// oscillators run on through a pass, so a loop with notes never repeats
/// itself sample for sample, while the tail must).
fn looped_with(in_loop: bool) -> Project {
    use ui::notes::Note;
    let mut p = Project::new_legacy();
    p.target = Target::None;
    p.master_db = 0.0;
    p.loop_start_ticks = 2 * TICKS_PER_BAR;
    p.loop_end_ticks = 3 * TICKS_PER_BAR;
    p.arrangement.instruments = ui::instruments::InstrumentTable::from_lanes(vec![ui::instruments::LaneInstrument::plain(); 8]);
    let q = TICKS_PER_BAR / 4;
    let mut notes: Vec<Note> = (0..4).map(|i| Note::new(i + 1, i * q, q / 2, [60, 64, 67, 72][i as usize])).collect();
    if in_loop {
        notes.extend((0..2).map(|i| Note::new(i + 5, 2 * TICKS_PER_BAR + (2 + i) * q, q / 2, [67, 71][i as usize])));
    }
    p.arrangement.clips.push(Arc::new(ui::state::Clip::new(1, 0, 0, 4 * TICKS_PER_BAR, "a".into(), notes)));
    let t0 = track(&p, 0);
    add(&mut p, t0, AudioEffect::Delay, &[("Sync", 0.0), ("Time", 333.0), ("Feedback", 85.0), ("Mix", 50.0)]);
    add(&mut p, AutoOwner::Main, AudioEffect::Reverb, &[("Decay", 10.0), ("Mix", 50.0)]);
    p
}

fn rms_db(x: &[f32]) -> f64 {
    let e: f64 = x.iter().map(|v| (*v as f64).powi(2)).sum();
    10.0 * (e / x.len().max(1) as f64).max(1e-30).log10()
}

/// The loop's start and what follows its end: the RMS (dBFS) of their
/// difference over `n` frames, and of the start.
fn seam(head: &[f32], after: &[f32]) -> (f64, f64) {
    let d: Vec<f32> = head.iter().zip(after).map(|(s, t)| s - t).collect();
    (rms_db(&d), rms_db(head))
}

/// Render as Loop (owner, d-2026-12-10-39 (3)): with a tail longer than the
/// loop, `_intro.wav` holds only the intro and the tail wraps into the
/// loop's start, so the loop is seamless: played on past its end (what a
/// player looping the file hears next), it starts again as the file's loop
/// starts, sample for sample (the loop's own music is silent here, so the
/// seam measures the tail alone). One pass before the loop (the old latch)
/// leaves the tail ringing at the loop's start and falling by its end: a
/// jump at every repeat.
#[test]
fn a_long_reverb_and_delay_tail_wraps_into_the_loop() {
    let p = looped_with(false);
    let (x, layout) = gx::render(&p, RATE, 0, Range::Loop, 2, None).unwrap();
    let ch = layout.channels as usize;
    let (a, b) = layout.loop_.unwrap();
    let (len, warm, intro) = (b - a, layout.warm, layout.musical_loop_start);
    assert!(layout.wrapped, "a device is on: the tail wraps");
    assert_eq!(a, intro, "_intro.wav is the intro only");
    assert_eq!(layout.total, b, "passes 2: the file ends with the loop");
    // The same render by hand, to go on past the loop's end.
    let heard = gx::heard_for_mask(&p, 0);
    let span = |frames| Span { frames, block: 4096, channels: layout.channels, stop: Stop::Never };
    let start = |m: &mut engine::Mixdown| Start { loop_start: Some(p.loop_start_ticks as f64), loop_end: Some(p.loop_end_ticks as f64), seek: None }.play(&mut m.player);
    let (mut m, snap) = offline::mixdown_fx(&p, RATE, &heard, true);
    start(&mut m);
    let mut mine = offline::render(&mut Mix(&mut m, &snap), span(intro));
    let _ = offline::render(&mut Mix(&mut m, &snap), span(warm * len));
    let mut q = m.clone();
    mine.extend(offline::render(&mut Mix(&mut q, &snap), span(len)));
    assert_eq!(first_diff(&mine, &x), None, "the export is this render");
    let quarter = len / 4;
    let after = offline::render(&mut Mix(&mut q, &snap), span(quarter));
    let (err, head) = seam(&x[a * ch..(a + quarter) * ch], &after);
    eprintln!("loop {len} frames, {warm} pass(es) before it, not in the file; loop start {head:.1} dBFS RMS, jump at the seam {err:.1} dBFS RMS");
    assert!(err < -110.0, "the loop's start isn't what follows its end: {err:.1} dBFS");
    if real(FxKind::Reverb) && real(FxKind::Delay) {
        assert!(warm > 1, "a 10 s reverb on a one-bar loop needs more than one pass: {warm}");
        // One pass before the loop, as the latch was before this ticket.
        let (mut m1, snap1) = offline::mixdown_fx(&p, RATE, &heard, true);
        start(&mut m1);
        let _ = offline::render(&mut Mix(&mut m1, &snap1), span(intro + len));
        let loop1 = offline::render(&mut Mix(&mut m1, &snap1), span(len));
        let after1 = offline::render(&mut Mix(&mut m1, &snap1), span(quarter));
        let (err1, head1) = seam(&loop1[..quarter * ch], &after1);
        eprintln!("with one pass: loop start {head1:.1} dBFS RMS, jump {err1:.1} dBFS RMS");
        assert!(head1 > -70.0 && err1 > -70.0, "the tail rings at the one-pass loop's start and jumps: {head1:.1}, {err1:.1} dBFS");
    }
}

/// With notes in the loop and tails longer than it: the intro file is the
/// intro only, and the loop's first quarter (before its notes) carries the
/// tail of the loop's own notes and the passes before, wrapped into its
/// start, at the level playing on past its end has (the oscillators' phases
/// run on, so the samples themselves can't repeat, see `looped_with`);
/// without effects that quarter is silent.
#[test]
fn a_loop_with_music_starts_with_its_own_tail() {
    let p = looped();
    let (x, l) = gx::render(&p, RATE, 0, Range::Loop, 2, None).unwrap();
    let ch = l.channels as usize;
    let (a, b) = l.loop_.unwrap();
    let len = b - a;
    assert!(l.wrapped && a == l.musical_loop_start, "{l:?}");
    let heard = gx::heard_for_mask(&p, 0);
    let span = |frames| Span { frames, block: 4096, channels: l.channels, stop: Stop::Never };
    let (mut m, snap) = offline::mixdown_fx(&p, RATE, &heard, true);
    Start { loop_start: Some(p.loop_start_ticks as f64), loop_end: Some(p.loop_end_ticks as f64), seek: None }.play(&mut m.player);
    let _ = offline::render(&mut Mix(&mut m, &snap), span(a + (l.warm + 1) * len));
    let after = offline::render(&mut Mix(&mut m, &snap), span(len / 4));
    let head = &x[a * ch..(a + len / 4) * ch];
    let (h, n) = (rms_db(head), rms_db(&after));
    let mut dry = p.clone();
    dry.arrangement.lanes[0].devices.audio.clear();
    dry.arrangement.main_devices.audio.clear();
    let (y, ld) = gx::render(&dry, RATE, 0, Range::Loop, 2, None).unwrap();
    let (ad, _) = ld.loop_.unwrap();
    let cd = ld.channels as usize;
    let d = rms_db(&y[ad * cd..(ad + len / 4) * cd]);
    eprintln!("loop start {h:.2} dBFS RMS, after its end {n:.2}, without effects {d:.2} ({} warm passes)", l.warm);
    // Within 1.5 dB: the echoes in that quarter are of notes whose
    // oscillator phases differ pass to pass, so they add up a little
    // differently (the sample-exact seam is `a_long_reverb_and_delay_tail_wraps_into_the_loop`).
    assert!((h - n).abs() < 1.5, "the loop's start and what follows its end: {h:.2} against {n:.2} dBFS");
    if real(FxKind::Reverb) && real(FxKind::Delay) {
        assert!(l.warm > 1 && h > -60.0 && d < -100.0, "the tail is in the loop's start: {h:.2} dBFS, without effects {d:.2}");
    }
}

/// With no device on, a loop is the two-pass loop of before (one pass, then
/// the loop), and a song's tail is two seconds.
#[test]
fn without_effects_the_layout_is_as_before() {
    let p = demo();
    let (_, l) = gx::render(&p, RATE, 0, Range::Loop, 2, None).unwrap();
    let (a, b) = l.loop_.unwrap();
    assert_eq!(a - l.musical_loop_start, b - a, "one pass before the loop");
    assert_eq!((l.warm, l.wrapped), (1, false), "in the intro, as before");
    let (x, l) = gx::render(&p, RATE, 0, Range::Song, 2, None).unwrap();
    let body = ui::tempo::samples(&p, 0.0, ui::export::song_end_ticks(&p) as f64, RATE);
    assert_eq!(l.total, body + (gx::TAIL_SECONDS * RATE as f64) as usize);
    assert_eq!(x.len(), l.total * l.channels as usize);
}

/// Every device switched off exports exactly as no device at all (spec §8
/// d): the same samples and the same layout, loop and song.
#[test]
fn devices_all_off_export_as_none() {
    let plain = ui::side::project_on(&demo(), Side::Studio);
    let mut off = studio_fx();
    off.arrangement.automation = plain.arrangement.automation.clone();
    for l in off.arrangement.lanes.iter_mut() {
        l.devices.audio.iter_mut().for_each(|d| d.on = false);
    }
    off.arrangement.main_devices.audio.iter_mut().for_each(|d| d.on = false);
    for range in [Range::Loop, Range::Song] {
        let (x0, l0) = gx::render(&plain, RATE, 0, range, 2, None).unwrap();
        let (x1, l1) = gx::render(&off, RATE, 0, range, 2, None).unwrap();
        assert_eq!(l0, l1, "{range:?}");
        assert_eq!(first_diff(&x0, &x1), None, "{range:?}");
    }
}

/// Stems are pre-Main: each track's stem runs its own chain and no Main
/// device, and the stems sum to the mix before Main, on the mix's layout.
#[test]
fn stems_sum_to_the_pre_main_mix() {
    let mut p = studio_fx();
    // Moderate levels: the studio bus's own safety limiter (before Main)
    // isn't linear, so it would part the sum from the mix.
    for l in p.arrangement.lanes.iter_mut() {
        l.vol_db -= 9.0;
    }
    let ch = gx::export_channels(&p);
    let n = p.arrangement.lanes.len();
    let range = Range::Loop;
    let all = gx::heard_for_mask(&p, 0);
    let (mix, lm) = gx::render_shaped(&p, RATE, &all, range, 2, None, Shape { channels: ch, main: true, warm: None, total: None }).unwrap();
    let warm = Some((lm.warm, lm.wrapped));
    let pre = Shape { channels: ch, main: false, warm, total: Some((lm.total, lm.faded)) };
    let (pre_main, lp) = gx::render_shaped(&p, RATE, &all, range, 2, None, pre).unwrap();
    assert_eq!(lp, lm, "the stems' layout is the mix's");
    if real(FxKind::Reverb) {
        assert_ne!(bits(&pre_main), bits(&mix), "Main's devices are in the mix, not before it");
    }
    let mut stems = Vec::new();
    for i in (0..n).filter(|&i| all[i]) {
        let heard: Vec<bool> = (0..n).map(|j| j == i).collect();
        let (s, ls) = gx::render_shaped(&p, RATE, &heard, range, 2, None, pre).unwrap();
        assert_eq!(ls, lm, "stem {i}");
        stems.push(s);
    }
    let refs: Vec<&[f32]> = stems.iter().map(|s| s.as_slice()).collect();
    let (rms, pk) = gx::sum_error(&pre_main, &refs);
    eprintln!("{} stems vs the pre-Main mix: RMS error {rms:.1} dB, peak error {pk:.1} dBFS", stems.len());
    assert!(rms < -90.0 && pk < -90.0, "the stems don't sum to the pre-Main mix: {rms:.1} dB, {pk:.1} dBFS");
}

/// The dialog's export writes the mix and the stems on one layout: every
/// file the same length, the same loop points.
#[test]
fn the_dialog_writes_the_stems_on_the_mix_layout() {
    let p = looped();
    let dir = std::env::temp_dir().join(format!("cartwave-dc14-{}", std::process::id()));
    let o = gx::Options { stems: gx::Stems::Channels, bits: 24, ..Default::default() };
    let r = gx::export(&p, &o, &dir, "song", &gx::Control::default()).unwrap();
    let singles: Vec<_> = r.files.iter().map(|f| f.to_string_lossy().to_string()).filter(|f| f.ends_with(".wav") && !f.ends_with("_intro.wav") && !f.ends_with("_loop.wav")).collect();
    assert!(singles.len() > 2, "{:?}", r.files);
    let mut seen = None;
    for f in singles {
        let (x, _, _, lp) = gx::read_wav(&std::fs::read(&f).unwrap()).unwrap();
        let k = (x.len(), lp);
        assert_eq!(*seen.get_or_insert(k), k, "{f}");
    }
    // Render as Loop (d-39 (3)): the intro file is the intro only.
    let l = r.layout.unwrap();
    let (intro, _, _, _) = gx::read_wav(&std::fs::read(dir.join("song_intro.wav")).unwrap()).unwrap();
    assert!(l.wrapped);
    assert_eq!(intro.len(), l.musical_loop_start * l.channels as usize);
    std::fs::remove_dir_all(&dir).ok();
}

/// NSF, NSFe and the ROM are the console's: the same bytes with audio
/// effects on Main, on a console part (K-07: the file plays its NES
/// version) and on a part with no voice.
#[test]
fn nes_files_ignore_audio_effects() {
    use ui::hw_export::{export, meta_for, Target as Hw};
    let plain = demo();
    let mut fx = demo();
    let (t0, t3) = (track(&fx, 0), track(&fx, 3));
    add(&mut fx, t0, AudioEffect::Delay, &[("Mix", 50.0)]);
    add(&mut fx, t3, AudioEffect::Reverb, &[("Mix", 50.0)]);
    add(&mut fx, AutoOwner::Main, AudioEffect::Limiter, &[("Gain", 12.0)]);
    add(&mut fx, AutoOwner::Main, AudioEffect::Reverb, &[("Decay", 5.0)]);
    for t in [Hw::Nsf, Hw::Nsfe, Hw::Rom] {
        let a = export(&plain, t, false, &meta_for("Song")).unwrap();
        let b = export(&fx, t, false, &meta_for("Song")).unwrap();
        assert!(a.bytes == b.bytes, "{t:?}: the audio effects changed the file");
    }
}

/// No export with effects passes full scale: +24 dB of Limiter gain with
/// its ceiling at 0 dB on every Studio track and Compressor makeup on Main,
/// the song and the loop, stereo; and the NES side's mono WAV with a hot
/// Main. The last limiter (−1 dBFS) holds every sample.
#[test]
fn no_export_passes_full_scale() {
    let mut hot = ui::side::project_on(&demo(), Side::Studio);
    for i in 0..hot.arrangement.lanes.len() {
        let t = track(&hot, i);
        add(&mut hot, t, AudioEffect::Limiter, &[("Gain", 24.0), ("Ceiling", 0.0)]);
    }
    add(&mut hot, AutoOwner::Main, AudioEffect::Compressor, &[("Threshold", -40.0), ("Ratio", 2.0), ("Makeup", 24.0)]);
    let mut nes = demo();
    nes.master_db = 6.0;
    add(&mut nes, AutoOwner::Main, AudioEffect::Limiter, &[("Gain", 24.0), ("Ceiling", 0.0)]);
    let ceil = engine::mixdown::LIMIT_CEIL;
    for (name, p) in [("studio", &hot), ("nes", &nes)] {
        for range in [Range::Song, Range::Loop] {
            let (x, _) = gx::render(p, RATE, 0, range, 2, None).unwrap();
            let pk = peak(&x);
            eprintln!("{name} {range:?}: peak {:.2} dBFS", db(pk as f64));
            assert!(pk < 1.0 && pk <= ceil * (1.0 + 1e-6), "{name} {range:?}: peak {:.4} dBFS", db(pk as f64));
        }
    }
}

/// d-2026-12-10-39 (1): with effects a song's tail rings until they are
/// under −90 dBFS, at most 10 s; never under the 2 s of before.
#[test]
fn a_song_tail_rings_at_most_ten_seconds() {
    let p = studio_fx();
    let (x, l) = export(&p, 2);
    let body = ui::tempo::samples(&p, 0.0, ui::export::song_end_ticks(&p) as f64, RATE);
    let tail = l.total - body;
    eprintln!("song tail {:.2} s, last 100 ms at {:.1} dBFS RMS", tail as f64 / RATE as f64, rms_db(&x[x.len() - 9_600..]));
    assert!(tail >= (gx::TAIL_SECONDS * RATE as f64) as usize && tail <= (gx::MAX_SONG_TAIL_SECONDS * RATE as f64) as usize, "{tail}");
    if real(FxKind::Reverb) {
        assert!(tail > 2 * RATE as usize, "a 6 s reverb rings past 2 s");
    }
}

/// d-2026-12-10-39 (2): an NES part with an audio effect plays dry on its
/// channel on the NES side everywhere. The editor's NES-side playback, the
/// NES-side WAV and the NSF/ROM all play it as if it had no effect (the
/// part stays on its channel, nothing is silent), and the fix list names
/// the effect that is left out.
#[test]
fn an_nes_part_with_an_effect_plays_dry_on_the_nes_side_everywhere() {
    use ui::checker::Rule;
    use ui::hw_export::{export as hw, meta_for, Target as Hw};
    let dry = demo();
    let mut wet = demo();
    let t0 = track(&wet, 0);
    add(&mut wet, t0, AudioEffect::Reverb, &[("Decay", 4.0), ("Mix", 60.0)]);
    let a = &wet.arrangement;
    assert_eq!(a.console(&a.lanes[0], wet.target), dry.arrangement.console(&dry.arrangement.lanes[0], dry.target), "the part stays on its channel");
    assert!(a.console(&a.lanes[0], wet.target).is_some());
    assert!(ui::side::voiced(a, wet.target, &gx::heard_for_mask(&wet, 0))[0], "heard on the NES side");
    // The NES-side WAV and the editor: the part dry, as without the effect.
    let (x_dry, _) = export(&dry, 1);
    let (x_wet, _) = export(&wet, 1);
    assert_eq!(first_diff(&x_dry, &x_wet), None, "the NES-side WAV plays the part dry");
    let frames = ((SECONDS * RATE as f64) as usize).min(x_wet.len());
    let ed: Vec<f32> = editor(&wet, 441, frames).chunks(2).map(|f| f[0]).collect();
    assert_eq!(first_diff(&ed, &x_wet[..frames]), None, "the NES-side editor plays what the WAV has");
    assert!(peak(&ed) > 0.05);
    // NSF, NSFe and ROM: the same bytes as without the effect.
    for t in [Hw::Nsf, Hw::Nsfe, Hw::Rom] {
        assert!(hw(&dry, t, false, &meta_for("Song")).unwrap().bytes == hw(&wet, t, false, &meta_for("Song")).unwrap().bytes, "{t:?}");
    }
    // The fix list names the effect that is left out.
    let k = ui::checker::adapter::check_project(a, wet.target, wet.master_db, wet.filter != chip::filter::FilterMode::Off);
    let m: Vec<_> = k.report.of(Rule::K07).collect();
    assert_eq!(m.len(), 1, "{:?}", k.report);
    assert!(m[0].message.contains("the Reverb is left out on the NES side"), "{}", m[0].message);
}

/// d-2026-12-10-40: a tail that hits the 10 s cap still ringing (a Delay at
/// full feedback, 2 s apart) fades out over its last 100 ms, to exactly 0;
/// the rest of the file is the unfaded render's. A tail that falls under
/// −90 dBFS first (the 6 s Reverb song) isn't touched.
#[test]
fn a_tail_cut_at_the_cap_fades_out_and_only_then() {
    let mut p = ui::side::project_on(&demo(), Side::Studio);
    let t0 = track(&p, 0);
    add(&mut p, t0, AudioEffect::Delay, &[("Sync", 0.0), ("Time", 2000.0), ("Feedback", 100.0), ("Mix", 50.0)]);
    let ch = gx::export_channels(&p);
    let heard = ui::side::voiced(&p.arrangement, p.target, &gx::heard_for_mask(&p, 0));
    let shape = |total| Shape { channels: ch, main: true, warm: None, total };
    let (x, l) = gx::render_shaped(&p, RATE, &heard, Range::Song, 2, None, shape(None)).unwrap();
    let body = ui::tempo::samples(&p, 0.0, ui::export::song_end_ticks(&p) as f64, RATE);
    let (plain, _) = gx::render_shaped(&p, RATE, &heard, Range::Song, 2, None, shape(Some((l.total, false)))).unwrap();
    let k = ch as usize;
    let n = (gx::CAP_FADE_SECONDS * RATE as f64) as usize;
    if real(FxKind::Delay) {
        assert!(l.faded, "the tail hit the cap");
        assert_eq!(l.total - body, (gx::MAX_SONG_TAIL_SECONDS * RATE as f64) as usize);
        let cut = (l.total - n) * k;
        assert_eq!(first_diff(&x[..cut], &plain[..cut]), None, "untouched before the fade");
        assert!(peak(&plain[cut..]) > 1e-3, "still ringing at the cap: {}", peak(&plain[cut..]));
        for i in 0..n {
            let g = (n - 1 - i) as f32 / (n - 1) as f32;
            for c in 0..k {
                let at = cut + i * k + c;
                assert_eq!(x[at].to_bits(), (plain[at] * g).to_bits(), "frame {i} of the fade");
            }
        }
        assert!(x[x.len() - k..].iter().all(|v| *v == 0.0), "it ends at exactly 0");
    } else {
        assert!(!l.faded);
        assert_eq!(first_diff(&x, &plain), None);
    }
    // A tail under −90 dBFS before the cap: not faded, the unfaded render.
    let q = studio_fx();
    let (y, lq) = export(&q, 2);
    assert!(!lq.faded);
    let heard = ui::side::voiced(&q.arrangement, q.target, &gx::heard_for_mask(&q, 0));
    let (z, _) = gx::render_shaped(&q, RATE, &heard, Range::Song, 2, None, Shape { channels: 2, main: true, warm: None, total: Some((lq.total, false)) }).unwrap();
    assert_eq!(first_diff(&y, &z), None);
}

/// Review G1: a synced Delay's tail is measured at the song's tempo, not at
/// 120 BPM. A 60 BPM song with the default Delay (Sync, 1 beat, Feedback
/// 50 %): its echoes are 1 s apart and ring past the 10 s cap, so the tail
/// is the cap and fades out (d-2026-12-10-40).
#[test]
fn a_synced_delay_tail_follows_the_song_tempo() {
    let mut p = ui::side::project_on(&demo(), Side::Studio);
    p.bpm = 60.0;
    assert!(ui::tempo::map(&p.arrangement).is_none());
    let t0 = track(&p, 0);
    add(&mut p, t0, AudioEffect::Delay, &[]);
    let (_, l) = export(&p, gx::export_channels(&p));
    let body = ui::tempo::samples(&p, 0.0, ui::export::song_end_ticks(&p) as f64, RATE);
    let tail = (l.total - body) as f64 / RATE as f64;
    eprintln!("60 BPM, default Delay: tail {tail:.2} s, faded {}", l.faded);
    if real(FxKind::Delay) {
        assert!(tail >= gx::MAX_SONG_TAIL_SECONDS && l.faded, "tail {tail:.2} s, faded {}", l.faded);
    }
}

/// Review G2: a device switched off with a Device On envelope plays where
/// the envelope switches it on, in the export as in the editor: the chain
/// is attached, the file is stereo like the editor, bit for bit.
#[test]
fn an_envelope_switched_device_plays_in_the_export_as_in_the_editor() {
    let mut p = ui::side::project_on(&demo(), Side::Studio);
    let t1 = track(&p, 1);
    let id = add(&mut p, t1, AudioEffect::Reverb, &[("Decay", 3.0), ("Mix", 60.0)]);
    assert!(p.arrangement.set_device_on(t1, id, false));
    let key = ui::params::DeviceParamId { kind: Kind::Audio(AudioEffect::Reverb), device: id, param: None }.id().to_string();
    let b = TICKS_PER_BAR;
    *p.arrangement.automation.edit(&(t1, key)) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(b, 0.0), Pt::new(b, 1.0), Pt::new(2 * b, 1.0), Pt::new(2 * b, 0.0)]);
    let ch = gx::export_channels(&p);
    assert_eq!(ch, 2, "a Reverb the envelope switches on can make the mix stereo");
    let (x, l) = export(&p, ch);
    let frames = ((SECONDS * RATE as f64) as usize).min(l.total);
    let x = &x[..frames * 2];
    let ed = editor(&p, 441, frames);
    let first = first_diff(&ed, x);
    assert_eq!(first, None, "editor ≠ export from frame {:?}", first.map(|i| i / 2));
    if real(FxKind::Reverb) {
        assert_ne!(bits(&without_chains(&p, frames, 2)), bits(x), "the Reverb is in the export");
    }
}

/// d-2026-12-10-41 (G4): stems never clip. With Main's fader at +12 dB and
/// the tracks' at +6 dB the
/// stems (pre-Main, no last limiter) would pass full scale: all of them get
/// the same cut so none passes −1 dBFS (so they still add up to each
/// other), and the export says so.
#[test]
fn stems_never_clip_and_still_add_up() {
    let mut p = ui::side::project_on(&demo(), Side::Studio);
    p.master_db = 12.0;
    for l in p.arrangement.lanes.iter_mut() {
        l.vol_db = 6.0;
    }
    let t1 = track(&p, 1);
    add(&mut p, t1, AudioEffect::Compressor, &[("Ratio", 1.0)]);
    let dir = std::env::temp_dir().join(format!("cartwave-dc14-g4-{}", std::process::id()));
    let o = gx::Options { range: Range::Song, stems: gx::Stems::Channels, bits: 24, single: true, split: false, json: false, ..Default::default() };
    let r = gx::export(&p, &o, &dir, "song", &gx::Control::default()).unwrap();
    let note = r.notes.iter().find(|n| n.starts_with("The stems are turned down by")).unwrap_or_else(|| panic!("{:?}", r.notes));
    eprintln!("{note}");
    let read = |f: &std::path::Path| -> Vec<f64> { gx::read_wav(&std::fs::read(f).unwrap()).unwrap().0.iter().map(|v| *v as f64 / 8_388_608.0).collect() };
    let stems: Vec<Vec<f64>> = r.files.iter().filter(|f| f.to_string_lossy().contains("_stem_")).map(|f| read(f)).collect();
    assert!(stems.len() > 2);
    let ceil = engine::mixdown::LIMIT_CEIL as f64;
    for s in &stems {
        assert!(s.iter().all(|v| v.abs() <= ceil + 1e-6), "a stem passes -1 dBFS");
    }
    // The same cut for all (so they still add up to each other): each file is
    // its stem's render times one gain, to the file's last bit.
    let l = r.layout.unwrap();
    let n = p.arrangement.lanes.len();
    let pre = Shape { channels: l.channels, main: false, warm: None, total: Some((l.total, l.faded)) };
    let mut cuts = Vec::new();
    for (i, s) in stems.iter().enumerate() {
        let heard: Vec<bool> = (0..n).map(|j| j == i).collect();
        let (x, _) = gx::render_shaped(&p, RATE, &heard, Range::Song, 2, None, pre).unwrap();
        let (pk, at) = x.iter().enumerate().fold((0f64, 0), |m, (k, v)| if (*v as f64).abs() > m.0 { ((*v as f64).abs(), k) } else { m });
        if pk < 1e-3 {
            continue;
        }
        let cut = s[at] / x[at] as f64;
        let err = x.iter().zip(s).map(|(v, w)| (w - cut * *v as f64).abs()).fold(0f64, f64::max);
        assert!(db(err) < -120.0, "stem {i}: not one gain ({:.1} dBFS)", db(err));
        cuts.push(cut);
    }
    let (lo, hi) = cuts.iter().fold((f64::MAX, 0f64), |m, c| (m.0.min(*c), m.1.max(*c)));
    eprintln!("{} stems, cut {:.3} to {:.3} dB", cuts.len(), 20.0 * lo.log10(), 20.0 * hi.log10());
    assert!(cuts.len() > 2 && hi < 1.0 && 20.0 * (hi / lo).log10() < 0.01, "one cut for all: {lo} .. {hi}");
    std::fs::remove_dir_all(&dir).ok();
}

/// d-2026-12-10-41 (G5): a loop from the song's start (with a device on,
/// Render as Loop) has no intro: no `_intro.wav`, and the JSON says null.
#[test]
fn a_loop_from_the_start_writes_no_intro() {
    let mut p = looped();
    p.loop_start_ticks = 0;
    p.loop_end_ticks = TICKS_PER_BAR;
    let dir = std::env::temp_dir().join(format!("cartwave-dc14-g5-{}", std::process::id()));
    let o = gx::Options { split: true, json: true, ..Default::default() };
    let r = gx::export(&p, &o, &dir, "song", &gx::Control::default()).unwrap();
    let l = r.layout.unwrap();
    assert!(l.wrapped && l.musical_loop_start == 0, "{l:?}");
    assert!(!dir.join("song_intro.wav").exists() && dir.join("song_loop.wav").exists(), "{:?}", r.files);
    let json = r.files.iter().find(|f| f.extension().is_some_and(|e| e == "json")).expect("the JSON");
    let j: serde_json::Value = serde_json::from_slice(&std::fs::read(json).unwrap()).unwrap();
    assert!(j["files"]["intro"].is_null() && j["files"]["loop"] == "song_loop.wav", "{}", j["files"]);
    std::fs::remove_dir_all(&dir).ok();
}
