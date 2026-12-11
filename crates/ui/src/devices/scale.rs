//! Scale (MIDI effect; DC1 stub: the parameter table only, the note rewrite
//! and the shared scale list are DC7's): moves each note into a scale, one
//! note in, one note out.
//!
//! From Live's Scale (manual 30.7), kept to the root (Base), the scale and
//! Transpose (±36 semitones on the input). The user note matrix, Fold,
//! Lowest and Range are left out. The manual doesn't list its scales; these
//! are the common ones (DC7 settles the list). Choices are saved by key, so
//! the list can grow without changing saved songs.

use super::{Choice, Param, Unit};

pub const ROOTS: &[Choice] = &[
    Choice { key: "c", name: "C" },
    Choice { key: "c#", name: "C#" },
    Choice { key: "d", name: "D" },
    Choice { key: "d#", name: "D#" },
    Choice { key: "e", name: "E" },
    Choice { key: "f", name: "F" },
    Choice { key: "f#", name: "F#" },
    Choice { key: "g", name: "G" },
    Choice { key: "g#", name: "G#" },
    Choice { key: "a", name: "A" },
    Choice { key: "a#", name: "A#" },
    Choice { key: "b", name: "B" },
];

pub const SCALES: &[Choice] = &[
    Choice { key: "major", name: "Major" },
    Choice { key: "minor", name: "Minor" },
    Choice { key: "dorian", name: "Dorian" },
    Choice { key: "phrygian", name: "Phrygian" },
    Choice { key: "lydian", name: "Lydian" },
    Choice { key: "mixolydian", name: "Mixolydian" },
    Choice { key: "locrian", name: "Locrian" },
    Choice { key: "harmonic_minor", name: "Harmonic Minor" },
    Choice { key: "melodic_minor", name: "Melodic Minor" },
    Choice { key: "major_pentatonic", name: "Major Pentatonic" },
    Choice { key: "minor_pentatonic", name: "Minor Pentatonic" },
    Choice { key: "blues", name: "Blues" },
];

pub const PARAMS: &[Param] = &[
    Param::choice("root", "Root", ROOTS, 0),
    Param::choice("scale", "Scale", SCALES, 0),
    Param::number("transpose", "Transpose", -36.0, 36.0, 0.0, 1.0, Unit::Semitones),
];
