//! An offline render is at the Main level from its first sample: the fader's
//! gain (or the Main envelope's value at the start) isn't faded to from 0 dB.

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::game_export::{self as gx, Range};
use ui::state::{db_to_gain, TICKS_PER_BAR};
use ui::{export, file, render, tracks};

fn song(master_db: f32) -> file::Project {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/scale_test.chipdaw");
    let mut p = file::load(&path).unwrap();
    p.loop_start_ticks = 0;
    p.master_db = master_db;
    p
}

/// The same song with a studio track panned off centre (a stereo render).
fn stereo_song(master_db: f32) -> file::Project {
    use ui::notes::Note;
    let mut p = song(master_db);
    let t = p.arrangement.insert_track(p.arrangement.lanes.len(), chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x4FA8E0));
    p.arrangement.lanes[t].pan = -25;
    let n = Note::new(9_001, 0, TICKS_PER_BAR, 69);
    p.arrangement.clips.push(std::sync::Arc::new(ui::state::Clip::new(9_001, t, 0, TICKS_PER_BAR, "s".into(), vec![n])));
    assert_eq!(tracks::channels(&p.arrangement, p.target), 2);
    p
}

/// Every offline render of `p`, by name: at least the first second.
fn renders(p: &file::Project) -> Vec<(&'static str, Vec<f32>)> {
    let sel = Range::Selection { start: TICKS_PER_BAR, end: 3 * TICKS_PER_BAR };
    let studio = ui::side::project_on(p, ui::parts::Side::Studio);
    vec![
        // The Studio side's game export keeps Main (d-2026-12-10-29).
        ("studio side, game export, song", gx::render(&studio, 48_000, 0, Range::Song, 1, None).unwrap().0),
        ("studio side, game export, loop", gx::render(&studio, 44_100, 0, Range::Loop, 2, None).unwrap().0),
        ("studio side, game export, selection", gx::render(&studio, 48_000, 0, sel, 1, None).unwrap().0),
        ("render", render::render(p, 1.0)),
        ("WAV export", export::render_limited(p, 1.0)),
        ("WAV export, channels", export::render_channels(p).0),
        ("game export, song", gx::render(p, 48_000, 0, Range::Song, 1, None).unwrap().0),
        ("game export, loop", gx::render(p, 44_100, 0, Range::Loop, 2, None).unwrap().0),
        ("game export, selection", gx::render(p, 48_000, 0, sel, 1, None).unwrap().0),
        ("game export, a stem", gx::render(p, 48_000, 1, Range::Song, 1, None).unwrap().0),
    ]
}

/// Whether render `name` of `p` bypasses Main: the game export of a project
/// with a console target is the NES side's (XP3, d-2026-12-10-39 4).
fn bypasses_main(p: &file::Project, name: &str) -> bool {
    p.target != ui::target::Target::None && name.starts_with("game export")
}

/// Checks every render of `p` against the same render of `unity` (Main at
/// 0 dB), times `g` (the NES side's game export: exactly `unity`'s, as it
/// bypasses Main), sample by sample from the first one.
fn at_gain_throughout(unity: &file::Project, p: &file::Project, g: f32, what: &str) {
    let mut late = Vec::new();
    for ((name, a), (_, b)) in renders(unity).into_iter().zip(renders(p)) {
        let g = if bypasses_main(p, name) { 1.0 } else { g };
        assert_eq!(a.len(), b.len(), "{what}, {name}");
        assert!(a[..512].iter().any(|v| v.abs() > 1e-3), "{what}, {name}: the first block isn't silent");
        let off: Vec<usize> = (0..a.len()).filter(|&i| (a[i] * g).to_bits() != b[i].to_bits()).collect();
        if let (Some(i), Some(j)) = (off.first(), off.last()) {
            late.push(format!("{name}: {} of {} samples off, {i}..={j}", off.len(), a.len()));
        }
    }
    assert!(late.is_empty(), "{what}: not at the Main level throughout:\n{}", late.join("\n"));
}

/// B8: the Main fader's level holds from the first sample of every offline
/// render, below and above 0 dB, in mono and stereo.
#[test]
fn b8_offline_renders_start_at_the_main_fader() {
    for db in [-6.0f32, 3.0] {
        at_gain_throughout(&song(0.0), &song(db), db_to_gain(db), &format!("mono, {db} dB"));
        at_gain_throughout(&stereo_song(0.0), &stereo_song(db), db_to_gain(db), &format!("stereo, {db} dB"));
    }
}

/// B8: with the Main fader at -inf an offline render is silent throughout;
/// the NES side's game export bypasses Main (XP3): it is the 0 dB render
/// exactly.
#[test]
fn b8_a_silent_main_fader_renders_silence() {
    let silent = song(f32::NEG_INFINITY);
    for ((name, x), (_, unity)) in renders(&silent).into_iter().zip(renders(&song(0.0))) {
        if bypasses_main(&silent, name) {
            assert!(unity.iter().any(|v| *v != 0.0), "{name}: the 0 dB render is silent");
            assert!(x.iter().map(|v| v.to_bits()).eq(unity.iter().map(|v| v.to_bits())), "{name}: the NES side's export isn't the 0 dB render");
            continue;
        }
        let peak = x.iter().fold(0f32, |m, v| m.max(v.abs()));
        assert_eq!(peak, 0.0, "{name}: peak {peak}");
    }
}

/// B8: a Main envelope holding one value: that value holds from the first
/// sample, wherever the fader is (the envelope drives the gain, not the fader).
#[test]
fn b8_offline_renders_start_at_the_main_envelope() {
    let env = |mut p: file::Project, db: f32| {
        *p.arrangement.automation.edit(&(AutoOwner::Main, "main.gain".into())) = Envelope::new(vec![Pt::new(0, db), Pt::new(64 * TICKS_PER_BAR, db)]);
        p
    };
    for fader in [0.0f32, -12.0, f32::NEG_INFINITY] {
        let p = env(song(fader), -6.0);
        at_gain_throughout(&song(0.0), &p, chip::auto::db_to_gain(-6.0), &format!("envelope at -6 dB, fader at {fader} dB"));
    }
}
