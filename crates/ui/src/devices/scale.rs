//! Scale (MIDI effect; DC1 stub: the parameter table only, the note rewrite
//! and the shared scale list are DC7's): moves each note into a scale, one
//! note in, one note out.
//!
//! Parameters from the device-chain spec §3: Root (C to B), Scale (the piano
//! roll's list, VISION.md "Scales"; it doesn't exist yet, so these are the
//! common scales until DC7's shared list replaces them) and Mode: Snap (an
//! out-of-scale note goes to the nearest in-scale pitch below it) or Degrees
//! (a re-key). Live's Transpose, note matrix, Fold, Lowest and Range (manual
//! 30.7) are not in the spec. Choices are saved by key, so the list can grow
//! without changing saved songs. Defaults are ours: C, Major, Snap.

use super::{Choice, Param};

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

pub const MODES: &[Choice] = &[Choice { key: "snap", name: "Snap" }, Choice { key: "degrees", name: "Degrees" }];

pub const PARAMS: &[Param] = &[
    Param::choice("root", "Root", ROOTS, 0),
    Param::choice("scale", "Scale", SCALES, 0),
    Param::choice("mode", "Mode", MODES, 0),
];
