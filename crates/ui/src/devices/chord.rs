//! Chord (MIDI effect; DC1 stub: the parameter table only, the note rewrite
//! is DC6's): adds up to six pitches to every incoming note.
//!
//! From Live's Chord (manual 30.3): Shift 1–6, each within ±36 semitones of
//! the input note. 0 is no added note; a pitch on two shifts sounds once.
//! Velocity, Chance and Strum per shift are left out (VISION.md's Chord
//! makes chords; the console has no velocity). Defaults are ours: every
//! shift 0, so a new Chord changes nothing until a shift is set.

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::number("shift_1", "Shift 1", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::number("shift_2", "Shift 2", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::number("shift_3", "Shift 3", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::number("shift_4", "Shift 4", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::number("shift_5", "Shift 5", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::number("shift_6", "Shift 6", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
];
