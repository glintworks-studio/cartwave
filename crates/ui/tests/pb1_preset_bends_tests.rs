//! PB1 (owner, d-2026-12-09b-5): presets that bent while a note was held, and
//! chip names in preset names.
//!
//! - Six bank presets kept moving in pitch while a note was held: their pitch
//!   macro had no loop, and a macro with no loop repeats its last step every
//!   frame. Each now ends on a looped 0: its move at the attack stays, then
//!   the pitch holds.
//! - No preset's name has a chip's name in it; a renamed preset still answers
//!   to its old name (a project or a collection saved before names it so).

use std::sync::Arc;

use chip::instrument::{Instrument, MacroState};
use ui::bank::{self, Item};
use ui::file::Project;
use ui::state::Clip;
use ui::theme::tokens::Rgba;

/// The pitch macro's offset (semitones, vibrato left out) at each of the
/// first `frames` frames of a held note.
fn held_pitch(inst: &Instrument, frames: usize) -> Vec<f64> {
    let mut i = *inst;
    i.vibrato.depth = 0;
    let mut s = MacroState::note_on(&i);
    let mut out = vec![s.frame(&i).fine];
    for _ in 1..frames {
        s.advance(&i);
        out.push(s.frame(&i).fine);
    }
    out
}

/// The six presets and where each settles (semitones from the written note):
/// the scoops, the dip and the slide land on the note; Hop's jump stays up
/// (the jump is the sound).
const FIXED: [(&str, f64); 6] = [
    ("Saw Brass", 0.0),
    ("Scoop Lead", 0.0),
    ("Round Triangle Bass", 0.0),
    ("Triangle Slide Bass", 0.0),
    ("Rubber Bass", 0.0),
    ("Hop", 108.0 / 16.0),
];

/// A few cents.
const CENTS: f64 = 3.0;

#[test]
fn each_fixed_preset_holds_its_pitch_after_its_attack() {
    for (name, settle) in FIXED {
        let p = bank::find(name).unwrap_or_else(|| panic!("{name}: missing"));
        let pitch = held_pitch(&p.inst.inst, 600);
        // The attack's move is over within 12 frames (0.2 s); from then on, for
        // ten seconds, the pitch stays put.
        for (f, &v) in pitch.iter().enumerate().skip(12) {
            assert!(((v - settle) * 100.0).abs() <= CENTS, "{name}: {:.0} cents off at frame {f} (settles at {settle})", (v - settle) * 100.0);
        }
    }
}

#[test]
fn the_kept_moves_at_the_attack_are_still_there() {
    // A scoop or a slide starts below the note; Rubber Bass dips after the
    // attack; Hop sweeps up. (These moves are the point of the sounds.)
    let first = |n: &str| held_pitch(&bank::find(n).unwrap().inst.inst, 12);
    assert_eq!(first("Saw Brass")[0], -1.5);
    assert_eq!(first("Scoop Lead")[0], -2.5);
    assert_eq!(first("Round Triangle Bass")[0], -6.0 / 16.0);
    assert_eq!(first("Triangle Slide Bass")[0], -1.0);
    let rubber = first("Rubber Bass");
    assert_eq!(rubber[0], 0.0, "Rubber Bass starts on the note");
    assert!(rubber.iter().any(|&v| v <= -0.5), "Rubber Bass dips: {rubber:?}");
    let hop = first("Hop");
    assert!(hop.windows(2).take(8).all(|w| w[1] > w[0]), "Hop sweeps up: {hop:?}");
}

/// Presets whose pitch keeps moving on purpose while held: falls, rises,
/// drum drops and Ray Gun's repeating drop (their names and blurbs say so).
const MOVING: [&str; 9] = ["Rising Sweep", "Falling Bomb", "Warp Down", "Teleport", "Zap Laser", "Ray Gun", "Low Tom", "High Tom", "Triangle Tom"];

#[test]
fn no_other_bank_preset_drifts_while_held() {
    for p in bank::all().iter().filter(|p| !p.classic && !MOVING.contains(&p.name.as_str())) {
        let pitch = held_pitch(&p.inst.inst, 600);
        let (a, b) = (pitch[300], pitch[599]);
        assert!(((b - a) * 100.0).abs() <= CENTS, "{}: moves {:.0} cents between 5 s and 10 s held", p.name, (b - a) * 100.0);
    }
    for n in MOVING {
        assert!(bank::find(n).is_some(), "{n}: missing");
    }
}

/// Chips and consoles (and their makers), as whole words in any case.
const CHIP_WORDS: [&str; 20] = [
    "2a03", "2a07", "vrc6", "vrc7", "nes", "famicom", "fds", "n163", "namco", "mmc5", "sunsoft", "5b", "apu", "ricoh", "konami", "nintendo",
    "ym2413", "sid", "gameboy", "dmg",
];

#[test]
fn no_preset_name_has_a_chip_name() {
    for p in bank::all() {
        let words: Vec<String> = p.name.split(|c: char| !c.is_ascii_alphanumeric()).map(str::to_ascii_lowercase).collect();
        for w in CHIP_WORDS {
            assert!(!words.iter().any(|x| x == w), "\"{}\" names a chip ({w})", p.name);
        }
    }
}

/// The renamed presets: (old name, new name).
const RENAMED: [(&str, &str); 7] = [
    ("VRC6 Reed Lead", "Reed Lead"),
    ("VRC6 Hollow Lead", "Hollow Square Lead"),
    ("VRC6 Glass Lead", "Glass Lead"),
    ("VRC6 Width Sweep", "Width Sweep Lead"),
    ("VRC6 Chord", "Seventh Chord"),
    ("VRC6 Bell", "Two-Octave Bell"),
    ("VRC6 Pad", "Slow Swell Pad"),
];

#[test]
fn an_old_name_still_finds_its_renamed_preset() {
    for (old, new) in RENAMED {
        let i = bank::index_of(new).unwrap_or_else(|| panic!("{new}: missing"));
        assert_eq!(bank::all()[i].formerly, vec![old.to_string()], "{new}");
        assert_eq!(bank::index_of(old), Some(i), "{old}");
        // Any case, and an edited sound's star, as with a name.
        assert_eq!(bank::index_of(&format!("{}*", old.to_lowercase())), Some(i), "{old}*");
        // A collection saved with the old name.
        assert_eq!(ui::collections::item(&format!("preset:{old}"), &[]), Some(Item::Preset(i)), "{old}");
        // A new collection entry is saved with the new name.
        assert_eq!(ui::collections::key(Item::Preset(i), &[]), Some(format!("preset:{new}")));
    }
}

#[test]
fn a_project_saved_with_an_old_name_loads_and_finds_the_preset() {
    // A track whose sound was loaded before the rename: the project file keeps
    // the instrument (its data and its name) as it was. Nothing in the file
    // changes; the name now finds the renamed preset.
    let (old, new) = RENAMED[0];
    let p = bank::find(new).unwrap();
    let mut pr = Project::new_empty();
    pr.arrangement.lanes.clear();
    pr.arrangement.instruments.lanes.clear();
    let lane = pr.arrangement.insert_track(0, p.voice, Rgba::hex(0x4FA8E0));
    bank::apply(&mut pr.arrangement, lane, p);
    let mut inst = pr.arrangement.instruments.lane(lane).unwrap().clone();
    inst.name = old.into();
    pr.arrangement.instruments.set_lane(lane, inst);
    pr.arrangement.clips.push(Arc::new(Clip::new(1, lane, 0, 960, "x".into(), vec![])));
    let text = ui::file::to_string(&pr);
    assert!(text.contains(old), "the file names the old preset");
    let back = ui::file::from_str(&text).unwrap();
    let li = back.arrangement.instruments.lane(lane).unwrap();
    assert_eq!(li.name, old, "loading keeps the track's name for its sound");
    assert_eq!(li.inst, p.inst.inst, "and its sound");
    assert_eq!(bank::index_of(&li.name), bank::index_of(new));
}
