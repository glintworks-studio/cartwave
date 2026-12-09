//! Batch 5: automation at the project level (the AU tests that need a whole
//! song: the engine's per-frame register writes from a project's envelope,
//! the game export with automation, its note for studio lanes, the seamless
//! loop with automation). The editing behaviours are unit tests in
//! `src/automation.rs` (AU-01 … AU-04, AU-06, AU-08) and the app scenarios
//! in `docs/batch5/tools/at_b5.ps1` (removed in RT1; in git history).

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::game_export::{self as gx, Options, Range};
use ui::{export, file, render};

fn scale_test() -> file::Project {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/scale_test.chipdaw");
    let mut p = file::load(&path).unwrap();
    p.loop_start_ticks = 0;
    p
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("cartwave-auto-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// AU-07 / AU-09 (register writes): a locked Pulse 1 with a Volume envelope
/// and a Duty envelope. Driving the console's driver from the project's own
/// snapshot, frame by frame, the control register written for the channel
/// carries exactly the quantised envelope values (volume nibble: note x
/// channel volume, the channel volume being the envelope's step; duty: one of
/// the 2A03's four).
#[test]
fn au07_locked_lanes_play_the_quantised_envelope_frame_by_frame() {
    let mut p = scale_test();
    let lane = p.arrangement.lanes.iter().position(|l| l.channel == Some(0)).expect("a Pulse 1 track");
    let id = p.arrangement.lanes[lane].id;
    let vol = Envelope::new(vec![Pt::new(0, 15.0), Pt::new(7680, 1.0)]);
    let duty = Envelope::new(vec![Pt::new(0, 0.0), Pt { t: 7680, v: 3.0, c: 0.5 }]);
    *p.arrangement.automation.edit(&(AutoOwner::Track(id), "chip.volume".into())) = vol.clone();
    *p.arrangement.automation.edit(&(AutoOwner::Track(id), "chip.duty".into())) = duty.clone();
    let snap = p.arrangement.song_snapshot(p.target, 1);
    assert_eq!(snap.auto[0].len(), 2, "both envelopes on channel 0");
    let song = snap.view();
    let mut d = chip::driver::Driver::new(chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]));
    let mut w = chip::driver::Writes::default();
    let tick = 960.0 * p.bpm as f64 / 60.0 / chip::tables::FRAME_HZ_NTSC;
    let (mut pos, mut prev, mut checked) = (0.0, None, 0);
    while pos < 7600.0 {
        w.clear();
        d.tick(&song, prev, pos, true, &mut w);
        let want_v = chip::auto::quantise(vol.value_at(pos).unwrap(), 0, 15);
        let want_d = chip::auto::quantise(duty.value_at(pos).unwrap(), 0, 3);
        assert_eq!(d.effective(0, chip::driver::ParamId::Volume), want_v, "volume at {pos}");
        assert_eq!(d.effective(0, chip::driver::ParamId::Duty), want_d, "duty at {pos}");
        if let Some(&(_, v)) = w.as_slice().iter().rev().find(|(a, _)| *a == 0x4000) {
            // A note sounding: its register carries them.
            if v & 15 != 0 {
                assert_eq!((v >> 6) as i32, want_d, "duty bits at {pos}");
                checked += 1;
            }
        }
        prev = Some(pos);
        pos += tick;
    }
    assert!(checked > 10, "registers checked on {checked} frames");
}

/// AU-09: the game export with automation. A locked track's envelope is in
/// the audio (it differs from the same song without it) and needs no note;
/// a studio track's envelope is rendered too, and the report names the
/// track and lane. The loop stays seamless with automation in it.
#[test]
fn au09_game_export_with_automation() {
    let mut p = scale_test();
    let plain = render::hash(&export::render_channels(&p).0);
    let id0 = p.arrangement.lanes[0].id;
    *p.arrangement.automation.edit(&(AutoOwner::Track(id0), "chip.volume".into())) = Envelope::new(vec![Pt::new(0, 15.0), Pt::new(3840, 2.0)]);
    assert_ne!(render::hash(&export::render_channels(&p).0), plain, "the locked envelope is heard");
    assert!(gx::studio_automation_note(&p).is_none(), "locked automation plays on hardware: no note");
    // A studio track with a fader envelope.
    let t = p.arrangement.insert_track(p.arrangement.lanes.len(), chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x4FA8E0));
    p.arrangement.lanes[t].name = "Lead".into();
    let tid = p.arrangement.lanes[t].id;
    *p.arrangement.automation.edit(&(AutoOwner::Track(tid), "track.gain".into())) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(3840, -24.0)]);
    let note = gx::studio_automation_note(&p).expect("a note for the studio lane");
    assert!(note.contains("Lead (Volume)"), "{note}");
    // Exported as a seamless loop: intro + loop x 3 = a continuous render.
    let o = Options { range: Range::Loop, ..Options::default() };
    let dir = tmp("loop");
    let rep = gx::export(&p, &o, &dir, "song", &gx::Control::default()).unwrap();
    assert!(rep.notes.iter().any(|n| n.contains("Lead (Volume)")), "{:?}", rep.notes);
    let (a, b) = rep.layout.unwrap().loop_.unwrap();
    let read = |f: &str| gx::read_wav(&std::fs::read(dir.join(f)).unwrap()).unwrap().0;
    let (intro, lp) = (read("song_intro.wav"), read("song_loop.wav"));
    assert_eq!((intro.len(), lp.len()), (a, b - a));
    let (cont, _) = gx::render(&p, 48_000, 0, Range::Loop, 4, None).unwrap();
    let cont: Vec<i32> = cont.iter().map(|&x| gx::quantize(x, 16)).collect();
    let mut joined = intro.clone();
    for _ in 0..3 {
        joined.extend_from_slice(&lp);
    }
    assert_eq!(joined.iter().zip(&cont).position(|(x, y)| x != y), None, "seamless with automation");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Deterministic: the same project renders bit-identically twice, with
/// automation on locked tracks, studio tracks and Main.
#[test]
fn automated_renders_are_deterministic() {
    let mut p = scale_test();
    let id0 = p.arrangement.lanes[0].id;
    *p.arrangement.automation.edit(&(AutoOwner::Track(id0), "macro.pitch".into())) = Envelope::new(vec![Pt::new(0, -50.0), Pt::new(7680, 50.0)]);
    *p.arrangement.automation.edit(&(AutoOwner::Main, "main.gain".into())) = Envelope::new(vec![Pt::new(0, 0.0), Pt { t: 7680, v: -12.0, c: -0.5 }]);
    let a = export::render_channels(&p).0;
    let b = export::render_channels(&p).0;
    assert_eq!(render::hash(&a), render::hash(&b));
}

// ───────────── Commands that move time, heard (B4) ─────────────

/// A studio Pulse track with one held note per bar (bars 0 … 3) and a fader
/// envelope flat over each: 0, −12, −6 and −18 dB. Eight bars.
fn levels_project() -> (file::Project, usize) {
    use ui::notes::{Note, NoteFx};
    use ui::state::{Clip, TICKS_PER_BAR};
    let mut p = file::Project::new_empty();
    p.loop_start_ticks = 0;
    p.loop_end_ticks = 8 * TICKS_PER_BAR;
    let n = p.arrangement.lanes.len();
    let lane = p.arrangement.insert_track(n, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x4FA8E0));
    let mut points = Vec::new();
    for (bar, db) in [0.0, -12.0, -6.0, -18.0].into_iter().enumerate() {
        let t = bar as u32 * TICKS_PER_BAR;
        let note = Note { id: 1, start: 0, len: TICKS_PER_BAR, pitch: 69, volume: None, fx: NoteFx::default() };
        let id = p.arrangement.next_id;
        p.arrangement.next_id += 1;
        p.arrangement.clips.push(std::sync::Arc::new(Clip::new(id, lane, t, TICKS_PER_BAR, "s".into(), vec![note])));
        points.push(Pt::new(t, db));
        points.push(Pt::new(t + TICKS_PER_BAR, db));
    }
    let id = p.arrangement.lanes[lane].id;
    *p.arrangement.automation.edit(&(AutoOwner::Track(id), "track.gain".into())) = Envelope::new(points);
    (p, lane)
}

/// The rendered level of each bar (dB, the middle three quarters of it) and
/// whether the bar is silent, for eight bars.
fn bar_levels(p: &file::Project) -> Vec<Option<f64>> {
    let (x, ch) = export::render_channels(p);
    let bar = (4.0 * 60.0 / p.bpm as f64 * 48_000.0) as usize;
    let mut out = Vec::new();
    for k in 0..8 {
        let (a, b) = (k * bar + bar / 8, k * bar + bar * 7 / 8);
        if b * ch as usize > x.len() {
            out.push(None);
            continue;
        }
        let n = (b - a) * ch as usize;
        let rms = (x[a * ch as usize..b * ch as usize].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / n as f64).sqrt();
        out.push(if rms < 1e-5 { None } else { Some(20.0 * rms.log10()) });
    }
    out
}

/// What is heard after each command is the level of the time that is now
/// there: bar by bar, in dB relative to the song's first bar, to 0.1 dB. Bars
/// with no note are silent (`None`).
#[test]
fn b4_the_rendered_levels_follow_the_commands() {
    use ui::automation::TimeEdit;
    use ui::state::TICKS_PER_BAR as B;
    let heard = |p: &file::Project, zero: f64| -> Vec<Option<f64>> { bar_levels(p).into_iter().map(|v| v.map(|v| v - zero)).collect() };
    let (p, _) = levels_project();
    let zero = bar_levels(&p)[0].expect("the first bar sounds");
    let want: Vec<Option<f64>> = [Some(0.0), Some(-12.0), Some(-6.0), Some(-18.0), None, None, None, None].to_vec();
    let check = |name: &str, got: Vec<Option<f64>>, want: &[Option<f64>]| {
        println!("| {name} | {} |", got.iter().map(|v| v.map_or("silent".into(), |v| format!("{v:.2}"))).collect::<Vec<_>>().join(" | "));
        for (k, (g, w)) in got.iter().zip(want).enumerate() {
            match (g, w) {
                (Some(g), Some(w)) => assert!((g - w).abs() < 0.1, "{name}: bar {k}: {g}, not {w}"),
                (None, None) => {}
                _ => panic!("{name}: bar {k}: {g:?}, not {w:?}"),
            }
        }
    };
    check("before", heard(&p, zero), &want);
    // Insert Silence: two bars at 1, the rest moves; the inserted bars are silent.
    let (mut q, _) = levels_project();
    q.arrangement.time_edit(TimeEdit::Insert { at: B, len: 2 * B }, false);
    check("Insert Silence, 2 bars at 1", heard(&q, zero), &[Some(0.0), None, None, Some(-12.0), Some(-6.0), Some(-18.0), None, None]);
    // Delete Time: bar 1 goes.
    let (mut q, _) = levels_project();
    q.arrangement.time_edit(TimeEdit::Delete { start: B, end: 2 * B }, false);
    check("Delete Time, bar 1", heard(&q, zero), &[Some(0.0), Some(-6.0), Some(-18.0), None, None, None, None, None]);
    // Lock Envelopes: the clips move, the levels stay where they were.
    let (mut q, _) = levels_project();
    q.arrangement.time_edit(TimeEdit::Delete { start: B, end: 2 * B }, true);
    check("Delete Time, bar 1, Lock Envelopes on", heard(&q, zero), &[Some(0.0), Some(-12.0), Some(-6.0), None, None, None, None, None]);
    // Duplicate Time: bars 0 and 1 again.
    let (mut q, _) = levels_project();
    q.arrangement.time_edit(TimeEdit::Duplicate { start: 0, end: 2 * B }, false);
    check("Duplicate Time, bars 0 to 2", heard(&q, zero), &[Some(0.0), Some(-12.0), Some(0.0), Some(-12.0), Some(-6.0), Some(-18.0), None, None]);
    // Cut Time, Paste Time in another place.
    let (mut q, _) = levels_project();
    let cb = q.arrangement.copy_range(B, 2 * B, 0..=q.arrangement.lanes.len() - 1, true);
    q.arrangement.time_edit(TimeEdit::Delete { start: B, end: 2 * B }, false);
    q.arrangement.time_edit(TimeEdit::Paste { cb: &cb, at: 2 * B, lane: 0 }, false);
    check("Cut Time bar 1, Paste Time at 2", heard(&q, zero), &[Some(0.0), Some(-6.0), Some(-12.0), Some(-18.0), None, None, None, None]);
    // The arrow keys: every clip a bar on.
    let (mut q, _) = levels_project();
    q.arrangement.selection = q.arrangement.clips.iter().map(|c| c.id).collect();
    assert!(q.arrangement.nudge_selected(B as i64));
    check("Nudge all, 1 bar on", heard(&q, zero), &[None, Some(0.0), Some(-12.0), Some(-6.0), Some(-18.0), None, None, None]);
    // Duplicate Track: the copy plays what the original does, so every bar is
    // louder by the same amount (two equal voices: +6 dB if in phase).
    let (mut q, lane) = levels_project();
    q.arrangement.duplicate_track(lane).unwrap();
    let got = heard(&q, zero);
    let up = got[0].unwrap();
    assert!(up > 2.0, "the copy sounds: {up}");
    check("Duplicate Track", got, &[Some(up), Some(up - 12.0), Some(up - 6.0), Some(up - 18.0), None, None, None, None]);
}

// ───────────── Pan automation in exports ─────────────

/// One held note on a studio Pulse track, its pan knob centred, with `pan` as
/// its pan envelope (none if empty). Two bars.
fn pan_project(pan: &[(u32, f32)]) -> file::Project {
    use ui::notes::{Note, NoteFx};
    use ui::state::{Clip, TICKS_PER_BAR};
    let mut p = file::Project::new_empty();
    p.loop_start_ticks = 0;
    p.loop_end_ticks = 2 * TICKS_PER_BAR;
    let n = p.arrangement.lanes.len();
    let lane = p.arrangement.insert_track(n, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x4FA8E0));
    let note = Note { id: 1, start: 0, len: 2 * TICKS_PER_BAR, pitch: 69, volume: None, fx: NoteFx::default() };
    p.arrangement.clips.push(std::sync::Arc::new(Clip::new(1, lane, 0, 2 * TICKS_PER_BAR, "s".into(), vec![note])));
    if !pan.is_empty() {
        let id = p.arrangement.lanes[lane].id;
        *p.arrangement.automation.edit(&(AutoOwner::Track(id), "track.pan".into())) = Envelope::new(pan.iter().map(|&(t, v)| Pt::new(t, v)).collect());
    }
    p
}

/// RMS of one side (0 left, 1 right) of interleaved stereo, frames `a .. b`.
fn side_rms(x: &[f32], side: usize, a: usize, b: usize) -> f64 {
    ((a..b).map(|i| (x[2 * i + side] as f64).powi(2)).sum::<f64>() / (b - a) as f64).sqrt()
}

/// A pan envelope alone (the knob centred) makes the export stereo: hard left
/// in bar 1, hard right in bar 2, each silent on the other side.
#[test]
fn pan_automation_exports_in_stereo() {
    let p = pan_project(&[(0, -50.0), (3840, -50.0), (3840, 50.0)]);
    let (x, ch) = export::render_channels(&p);
    assert_eq!(ch, 2, "a pan envelope off centre is a stereo export");
    let bar = (4.0 * 60.0 / p.bpm as f64 * 48_000.0) as usize;
    for (k, loud) in [(0, 0), (1, 1)] {
        let (a, b) = (k * bar + bar / 8, k * bar + bar * 7 / 8);
        let (on, off) = (side_rms(&x, loud, a, b), side_rms(&x, 1 - loud, a, b));
        assert!(on > 0.01 && off < on * 0.01, "bar {}: {on} on its side, {off} on the other", k + 1);
    }
}

/// A voice held hard to one side by its envelope is heard in the game export,
/// whatever the range; every stem has the mix's channels.
#[test]
fn a_hard_panned_envelope_is_heard_in_the_game_export() {
    let p = pan_project(&[(0, 50.0)]);
    let n = p.arrangement.lanes.len();
    for range in [Range::Loop, Range::Song, Range::Selection { start: 0, end: 3840 }] {
        let (x, l) = gx::render_heard(&p, 48_000, &vec![true; n], range, 2, None).unwrap();
        // The level first: a mono file would hold (almost) nothing.
        let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
        let body = |x: &[f32]| (x[9_600..48_000].iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / 38_400.0).sqrt();
        assert!(body(&x) > 0.01, "{range:?}: the voice is silent: rms {}, peak {peak}", body(&x));
        assert_eq!((l.channels, x.len()), (2, 2 * l.total), "{range:?}");
        let (left, right) = (side_rms(&x, 0, 9_600, 48_000), side_rms(&x, 1, 9_600, 48_000));
        assert!(right > 0.01 && left < right * 0.01, "{range:?}: left {left}, right {right}");
        let (_, stem) = gx::render_heard(&p, 48_000, &vec![false; n], range, 2, None).unwrap();
        assert_eq!(stem.channels, 2, "{range:?}: a stem without it is stereo too");
    }
    // The files say stereo, and intro + loop x 3 is the continuous render.
    let dir = tmp("pan-loop");
    let rep = gx::export(&p, &Options { range: Range::Loop, ..Options::default() }, &dir, "song", &gx::Control::default()).unwrap();
    let wav = std::fs::read(dir.join("song.wav")).unwrap();
    assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 2, "fmt: two channels");
    let (a, b) = rep.layout.unwrap().loop_.unwrap();
    let read = |f: &str| gx::read_wav(&std::fs::read(dir.join(f)).unwrap()).unwrap().0;
    let (intro, lp) = (read("song_intro.wav"), read("song_loop.wav"));
    assert_eq!((intro.len(), lp.len()), (2 * a, 2 * (b - a)));
    let (cont, _) = gx::render(&p, 48_000, 0, Range::Loop, 4, None).unwrap();
    let cont: Vec<i32> = cont.iter().map(|&v| gx::quantize(v, 16)).collect();
    let mut joined = intro;
    for _ in 0..3 {
        joined.extend_from_slice(&lp);
    }
    assert_eq!(joined.iter().zip(&cont).position(|(x, y)| x != y), None, "seamless in stereo");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Re-Enable Automation for one parameter (manual 26.4): the render is
/// sample-identical to the song with that parameter never overridden and the
/// other still overridden, and the override was audible before it.
#[test]
fn re_enabling_one_parameter_plays_its_envelope_and_no_other() {
    let mut p = pan_project(&[(0, 50.0)]);
    let owner = AutoOwner::Track(p.arrangement.lanes.last().unwrap().id);
    *p.arrangement.automation.edit(&(owner, "track.gain".into())) = Envelope::new(vec![Pt::new(0, -12.0)]);
    let hash = |p: &file::Project| render::hash(&export::render_channels(p).0);
    let (gain, pan) = ((owner, "track.gain".to_string()), (owner, "track.pan".to_string()));
    let all = hash(&p);
    assert!(p.arrangement.automation.override_key(&pan));
    let want = hash(&p);
    assert!(p.arrangement.automation.override_key(&gain));
    let both = hash(&p);
    assert!(all != want && want != both && all != both, "each override is heard");
    assert!(ui::reenable::re_enable(&mut p.arrangement.automation, owner, "track.gain"));
    assert_eq!(hash(&p), want, "the gain's envelope plays, the pan stays overridden");
    assert!(ui::reenable::re_enable(&mut p.arrangement.automation, owner, "track.pan"));
    assert_eq!(hash(&p), all, "both envelopes play");
}

/// T32, heard: dragging a clip changes nothing before it or after it. A held
/// note under a gain envelope, rendered before and after the automation of
/// bar 1.25 to 1.5 goes to bar 9; what a drag did before the fix is the
/// control (far from silent, so the null means something).
#[test]
fn t32_a_drag_is_silent_outside_the_clip() {
    const BAR: u32 = ui::state::TICKS_PER_BAR;
    let (s, e) = (BAR * 5 / 4, BAR * 3 / 2);
    let pt = |t, v, c| Pt { t, v, c };
    let end = Pt::new(16 * BAR, 0.0);
    let jumps = vec![Pt::new(0, 0.0), Pt::new(s, 0.0), Pt::new(s, -12.0), Pt::new(e, -12.0), Pt::new(e, 0.0), end];
    let jumps_old = vec![Pt::new(0, 0.0), Pt::new(s, -12.0), Pt::new(e, -12.0), end];
    let curves = vec![pt(0, 0.0, 0.8), pt(BAR * 11 / 8, -30.0, -0.8), Pt::new(2 * BAR, 0.0), end];
    let cut = |t: u32| Pt::new(t, Envelope { points: curves.clone() }.value_at(t as f64).unwrap());
    let curves_old = vec![pt(0, 0.0, 0.8), cut(s), cut(e), Pt::new(2 * BAR, 0.0), end];
    let render = |pts: &[Pt], drag: bool| {
        let mut p = pan_project(&[]);
        let owner = AutoOwner::Track(p.arrangement.lanes.last().unwrap().id);
        *p.arrangement.automation.edit(&(owner, "track.gain".into())) = Envelope::new(pts.to_vec());
        if drag {
            p.arrangement.automation.carry(owner, owner, s, e - s, 8 * BAR as i64);
        }
        (export::render_channels(&p).0, 4.0 * 60.0 / p.bpm as f64 * 48_000.0)
    };
    // The peak difference outside the clip, dBFS (20 ms after it: the fader's ramp).
    let off = |a: &[f32], b: &[f32], bar: f64| {
        let (s, e) = ((bar * 1.25) as usize, (bar * 1.5) as usize + 960);
        assert!(a.len() == b.len() && a.len() > e + 9_600);
        let d = (0..a.len()).filter(|&i| i < s || i >= e).fold(0f32, |m, i| m.max((a[i] - b[i]).abs()));
        20.0 * d.max(1e-9).log10()
    };
    for (name, pts, old) in [("jumps", &jumps, &jumps_old), ("curves", &curves, &curves_old)] {
        let (before, bar) = render(pts, false);
        let (after, control) = (off(&before, &render(pts, true).0, bar), off(&before, &render(old, false).0, bar));
        println!("{name}: {after:.1} dBFS outside the clip; before the fix {control:.1}");
        assert!(after < -90.0, "{name}: {after} dBFS outside the clip");
        assert!(control > -40.0, "{name}: the control is {control} dBFS");
    }
}

/// What isn't heard off centre still exports in mono, the same samples as
/// without it: an envelope that rounds to the centre, and one overridden by
/// hand (the centred knob plays). T58b (phase A spec K-08): a pan envelope off
/// centre on a channel track moves it off the console, so it is heard, in
/// stereo; a centred one leaves the console's mono output as it was.
#[test]
fn pan_automation_never_heard_off_centre_exports_in_mono() {
    let plain = export::render_channels(&pan_project(&[]));
    assert_eq!(plain.1, 1);
    let centred = export::render_channels(&pan_project(&[(0, 0.0), (1920, 0.4), (3840, -0.4)]));
    assert_eq!((centred.1, render::hash(&centred.0)), (1, render::hash(&plain.0)), "rounds to the centre");
    let mut p = pan_project(&[(0, 50.0)]);
    let id = p.arrangement.lanes.last().unwrap().id;
    assert!(p.arrangement.automation.override_key(&(AutoOwner::Track(id), "track.pan".into())));
    let over = export::render_channels(&p);
    assert_eq!((over.1, render::hash(&over.0)), (1, render::hash(&plain.0)), "overridden: the knob plays");
    let mut p = scale_test();
    let console = export::render_channels(&p);
    let id = p.arrangement.lanes.iter().find(|l| l.channel.is_some()).unwrap().id;
    *p.arrangement.automation.edit(&(AutoOwner::Track(id), "track.pan".into())) = Envelope::new(vec![Pt::new(0, 0.2)]);
    let x = export::render_channels(&p);
    assert_eq!((x.1, render::hash(&x.0)), (1, render::hash(&console.0)), "a centred envelope on a channel track: the console plays, mono");
    *p.arrangement.automation.edit(&(AutoOwner::Track(id), "track.pan".into())) = Envelope::new(vec![Pt::new(0, 50.0)]);
    assert_eq!(export::render_channels(&p).1, 2, "off centre: a studio track, heard in stereo (K-08)");
}
