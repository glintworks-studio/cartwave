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

/// The NES side: the console and Main's devices, mono (the NES side's WAV
/// is mono; Main's Compressor and Limiter keep it so): the file is the
/// editor's left channel, which is its right.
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
    if real(FxKind::Compressor) {
        assert_ne!(bits(&without_chains(&p, frames, 1)), bits(x), "Main's chain is in the export");
    }
}

/// A Studio project whose music is a few notes in its first bar, with a
/// one-bar loop from bar 3 that has no notes of its own, and long tails: a
/// Delay at 85 % feedback on the part and a 10 s Reverb on Main. What the
/// loop holds is the tail ringing on: the hardest case for a seamless
/// loop, since nothing in the loop's own music hides a tail that jumps.
fn looped() -> Project {
    use ui::notes::Note;
    let mut p = Project::new_legacy();
    p.target = Target::None;
    p.master_db = 0.0;
    p.loop_start_ticks = 2 * TICKS_PER_BAR;
    p.loop_end_ticks = 3 * TICKS_PER_BAR;
    p.arrangement.instruments = ui::instruments::InstrumentTable::from_lanes(vec![ui::instruments::LaneInstrument::plain(); 8]);
    let q = TICKS_PER_BAR / 4;
    let notes = (0..4).map(|i| Note::new(i + 1, i * q, q / 2, [60, 64, 67, 72][i as usize])).collect();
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

/// The loop's start carries the effects' tails as continuous playback has
/// them (Live's Render as Loop): played on past its end (what a player
/// looping the file hears next), the loop starts again as it started in the
/// file. With one pass before the loop (the export before this ticket) a
/// long tail is still ringing where the loop starts and falls by the loop's
/// end: a jump at every repeat.
#[test]
fn a_long_reverb_and_delay_tail_is_in_the_loop() {
    let p = looped();
    let (x, layout) = gx::render(&p, RATE, 0, Range::Loop, 2, None).unwrap();
    let ch = layout.channels as usize;
    let (a, b) = layout.loop_.unwrap();
    let len = b - a;
    let warm = (a - layout.musical_loop_start) / len;
    assert_eq!((a - layout.musical_loop_start) % len, 0);
    assert_eq!(layout.total, b, "passes 2: the file ends with the loop");
    // The same render by hand, to go on past the loop's end.
    let heard = gx::heard_for_mask(&p, 0);
    let span = |frames| Span { frames, block: 4096, channels: layout.channels, stop: Stop::Never };
    let start = |m: &mut engine::Mixdown| Start { loop_start: Some(p.loop_start_ticks as f64), loop_end: Some(p.loop_end_ticks as f64), seek: None }.play(&mut m.player);
    let (mut m, snap) = offline::mixdown_fx(&p, RATE, &heard, true);
    start(&mut m);
    let mut mine = offline::render(&mut Mix(&mut m, &snap), span(a));
    let mut q = m.clone();
    mine.extend(offline::render(&mut Mix(&mut q, &snap), span(len)));
    assert_eq!(first_diff(&mine, &x), None, "the export is this render");
    let quarter = len / 4;
    let after = offline::render(&mut Mix(&mut q, &snap), span(quarter));
    let jump = |head: &[f32], after: &[f32]| {
        let d: Vec<f32> = head.iter().zip(after).map(|(s, t)| s - t).collect();
        rms_db(&d)
    };
    let (head, err) = (rms_db(&x[a * ch..(a + quarter) * ch]), jump(&x[a * ch..(a + quarter) * ch], &after));
    eprintln!("loop {len} frames, {warm} pass(es) before it; loop start {head:.1} dBFS RMS, jump at the seam {err:.1} dBFS RMS");
    assert!(err < -110.0, "the loop's start isn't what follows its end: {err:.1} dBFS");
    if real(FxKind::Reverb) && real(FxKind::Delay) {
        assert!(warm > 1, "a 10 s reverb on a one-bar loop needs more than one pass: {warm}");
        // One pass before the loop, as before this ticket.
        let (mut m1, snap1) = offline::mixdown_fx(&p, RATE, &heard, true);
        start(&mut m1);
        let _ = offline::render(&mut Mix(&mut m1, &snap1), span(layout.musical_loop_start + len));
        let loop1 = offline::render(&mut Mix(&mut m1, &snap1), span(len));
        let after1 = offline::render(&mut Mix(&mut m1, &snap1), span(quarter));
        let (head1, err1) = (rms_db(&loop1[..quarter * ch]), jump(&loop1[..quarter * ch], &after1));
        eprintln!("with one pass: loop start {head1:.1} dBFS RMS, jump {err1:.1} dBFS RMS");
        assert!(head1 > -70.0 && err1 > -70.0, "the tail rings at the one-pass loop's start and jumps: {head1:.1}, {err1:.1} dBFS");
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
    let warm = lm.loop_.map(|(a, b)| (a - lm.musical_loop_start) / (b - a));
    let pre = Shape { channels: ch, main: false, warm, total: Some(lm.total) };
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
