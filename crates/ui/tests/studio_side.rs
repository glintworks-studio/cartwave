//! SN1 (docs/specs/studio-nes.md §2, §9): the Studio | NES switch's two
//! sides. Studio plays every part as written, console parts included (a
//! chord on a console part: three notes heard); NES plays what the NES plays
//! (one of them), and is exactly today's editor: its render is the render
//! of the project as it was before the switch, bit for bit.

use ui::file::Project;
use ui::notes::Note;
use ui::parts::Side;
use ui::render::{self, SAMPLE_RATE};
use ui::side;
use ui::state::{Target, PPQ, TICKS_PER_BAR};

fn note(id: u32, start: u32, len: u32, pitch: u8) -> Note {
    Note { id, start, len, pitch, volume: None, fx: Default::default() }
}

/// The legacy NES + VRC6 project (every track on its channel) with a C major
/// chord (C4 E4 G4, one beat) on Pulse 1 in bar 2, nothing else.
fn chord_on_pulse_1() -> Project {
    let mut p = Project::new_legacy();
    let a = &mut p.arrangement;
    let id = a.add_clip(0, TICKS_PER_BAR, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(1, 0, PPQ, 60), note(2, 0, PPQ, 64), note(3, 0, PPQ, 67)];
    c.next_note_id = 4;
    assert!(p.arrangement.lanes[0].channel.is_some(), "Pulse 1 is a console part");
    p
}

/// The seconds of tick `t` at the project's tempo.
fn secs(p: &Project, t: u32) -> f64 {
    t as f64 / PPQ as f64 * 60.0 / p.bpm as f64
}

fn hz(pitch: u8) -> f64 {
    440.0 * 2f64.powf((pitch as f64 - 69.0) / 12.0)
}

/// The strongest magnitude within ±4 Hz of `f` (a pulse voice's period is
/// the nearest one, a few cents off), by a direct DFT over `x` (Hann window).
fn level_near(x: &[f32], f: f64) -> f64 {
    let n = x.len() as f64;
    let mut best = 0.0f64;
    let mut g = f - 4.0;
    while g <= f + 4.0 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n).cos();
            let ph = 2.0 * std::f64::consts::PI * g * i as f64 / SAMPLE_RATE as f64;
            re += v as f64 * w * ph.cos();
            im -= v as f64 * w * ph.sin();
        }
        best = best.max((re * re + im * im).sqrt() / n);
        g += 0.5;
    }
    best
}

/// The chord's notes heard on `side`: each note whose fundamental is within
/// 20 dB of the loudest of the three. The window is the middle of the beat
/// (attack and release left out).
fn heard_on(p: &Project, side: Side) -> Vec<u8> {
    let q = side::project_on(p, side);
    let start = secs(p, TICKS_PER_BAR);
    let beat = secs(p, PPQ);
    let x = render::render(&q, start + beat + 0.1);
    let a = ((start + beat * 0.25) * SAMPLE_RATE as f64) as usize;
    let b = ((start + beat * 0.75) * SAMPLE_RATE as f64) as usize;
    let levels: Vec<(u8, f64)> = [60u8, 64, 67].iter().map(|&k| (k, level_near(&x[a..b], hz(k)))).collect();
    let top = levels.iter().map(|l| l.1).fold(0.0, f64::max);
    assert!(top > 1e-4, "{side:?}: silent ({levels:?})");
    eprintln!("{side:?}: C4 E4 G4 at {:?} dB from the loudest", levels.iter().map(|l| (20.0 * (l.1 / top).log10()).round()).collect::<Vec<_>>());
    levels.iter().filter(|l| l.1 >= top * 0.1).map(|l| l.0).collect()
}

#[test]
fn studio_plays_the_chord_on_a_console_part_and_nes_plays_one_note() {
    let p = chord_on_pulse_1();
    let studio = heard_on(&p, Side::Studio);
    assert_eq!(studio, [60, 64, 67], "Studio: three notes heard");
    let nes = heard_on(&p, Side::Nes);
    assert_eq!(nes.len(), 1, "NES: one note heard, not {nes:?}");
}

/// The NES side is today's editor: the project rendered as heard on the NES
/// side is the project rendered as before the switch, sample for sample, for
/// both consoles. (The golden render and the corpus tests check the same
/// path against their stored hashes.)
#[test]
fn the_nes_side_renders_bit_identical_to_the_editor_before_the_switch() {
    let mut p = chord_on_pulse_1();
    for t in [Target::FamicomVrc6, Target::Nes2A03] {
        p.target = t;
        let s = secs(&p, 3 * TICKS_PER_BAR);
        let before = render::render(&p, s);
        let nes = render::render(&side::project_on(&p, Side::Nes), s);
        assert_eq!(render::hash(&nes), render::hash(&before), "{t:?}");
        // The Studio side is a different render (the chord), so the check
        // above would have seen a change.
        let studio = render::render(&side::project_on(&p, Side::Studio), s);
        assert_ne!(render::hash(&studio), render::hash(&before), "{t:?}");
    }
}

/// What the engine is sent on each side: on the Studio side no console lane
/// has a note and the chord's part is a studio lane with all three notes;
/// on the NES side the console lane has one note at a time and no studio
/// lane plays it.
#[test]
fn the_studio_side_sends_console_parts_to_the_studio_voices() {
    let p = chord_on_pulse_1();
    let a = &p.arrangement;
    let id = a.lanes[0].id;
    let studio = a.song_snapshot(side::heard(p.target, Side::Studio), 1);
    assert!(studio.lanes.iter().all(|l| l.is_empty()), "no console notes on the Studio side");
    let lane = studio.studio.iter().find(|l| l.id == id).expect("Pulse 1 plays on the studio voices");
    assert_eq!(lane.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(), [60, 64, 67]);
    assert!(a.rack_shape(side::heard(p.target, Side::Studio)).iter().any(|r| r.id == id && r.pool >= 3), "a voice per note");
    let nes = a.song_snapshot(side::heard(p.target, Side::Nes), 1);
    assert_eq!(nes.lanes[0].len(), 1, "the console plays one note of the chord");
    assert!(nes.studio.iter().all(|l| l.id != id));
}

#[test]
fn the_switch_words_and_where_it_is_shown() {
    assert!(!side::shown(Target::None), "no switch in a \"Just music\" project");
    assert!(side::shown(Target::Nes2A03) && side::shown(Target::FamicomVrc6));
    assert_eq!(side::console_word(Target::Nes2A03), "NES");
    assert_eq!(side::console_word(Target::FamicomVrc6), "NES + CHIP"); // design's pick, d-2026-12-08-20 (was "NES+")
    assert_eq!(side::flipped(Side::Studio), Side::Nes);
    assert_eq!(side::flipped(Side::Nes), Side::Studio);
    assert_eq!(side::HELP, "Studio: hear your song with no limits. NES: hear it the way a real NES plays it.");
    // "Just music" is the same on both sides.
    assert_eq!(side::heard(Target::None, Side::Nes), Target::None);
}

/// The side is saved with the project (format 13's `side`, SN5: no format
/// change) and a project opens on the side it was saved on.
#[test]
fn the_side_is_saved_with_the_project() {
    let mut p = chord_on_pulse_1();
    for side in [Side::Studio, Side::Nes] {
        p.side = side;
        let q = ui::file::from_str(&ui::file::to_string(&p)).unwrap();
        assert_eq!(q.side, side);
        assert_eq!(ui::file::to_string(&q), ui::file::to_string(&p));
    }
}

/// A new project opens on the Studio side (spec §2): every choice on the
/// new-project screen (the NES and the NES with the extra chip have the
/// switch), and Start from a MIDI file (the same constructor's side).
#[test]
fn new_projects_open_on_studio() {
    for c in ui::new_project::Choice::ALL {
        let p = ui::new_project::project(c);
        assert_eq!(p.side, Side::Studio, "{c:?}");
        // Saved and reopened, it is still on Studio. (Not "Just music": its
        // file doesn't reopen today, on either side, "Track 4 has no control
        // \"noise_mode\"": a finding for the hub, SN1 report.)
        if c != ui::new_project::Choice::JustMusic {
            assert_eq!(ui::file::from_str(&ui::file::to_string(&p)).unwrap().side, Side::Studio, "{c:?}");
        }
    }
    assert!(side::shown(ui::new_project::project(ui::new_project::Choice::Nes).target));
    assert!(side::shown(ui::new_project::project(ui::new_project::Choice::NesExtra).target));
}
