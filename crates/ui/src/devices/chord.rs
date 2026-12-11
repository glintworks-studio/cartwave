//! Chord (MIDI effect; DC1 stub: the parameter table only, the note rewrite
//! is DC6's): adds up to six pitches to every incoming note.
//!
//! Parameters from the device-chain spec §3, which reduces Live's Chord
//! (manual 30.3): six shifts, each on/off and −36 to +36 semitones, and
//! Level, the added notes' volume (0–100 %). A pitch on two shifts sounds
//! once (as in Live). Defaults the spec doesn't give are ours: every shift
//! off at 0, Level 100 %, so a new Chord changes nothing until a shift is on.

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::switch("shift_1_on", "Shift 1 On", false),
    Param::number("shift_1", "Shift 1", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_2_on", "Shift 2 On", false),
    Param::number("shift_2", "Shift 2", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_3_on", "Shift 3 On", false),
    Param::number("shift_3", "Shift 3", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_4_on", "Shift 4 On", false),
    Param::number("shift_4", "Shift 4", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_5_on", "Shift 5 On", false),
    Param::number("shift_5", "Shift 5", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::switch("shift_6_on", "Shift 6 On", false),
    Param::number("shift_6", "Shift 6", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
    Param::number("level", "Level", 0.0, 100.0, 100.0, 0.0, Unit::Percent),
];
