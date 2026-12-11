//! Chip Arp (MIDI effect; DC1 stub: the parameter table only, the note
//! rewrite is DC5's): chords into frame-locked arpeggios, one note at a time.
//!
//! From Live's Arpeggiator (manual 30.1), kept to what VISION.md's Chip Arp
//! needs: the style (note order), the rate, and the transposition by
//! Distance, Steps times. The rate counts console frames, not note values, so
//! the arpeggio is locked to the 60 Hz frame tick as game drivers played it.
//! Live gives no ranges; these are ours: rate 1–16 frames (default 1, as the
//! instrument's own arpeggio speed), distance ±24 semitones (default +12, the
//! manual's example), steps 0–4 (default 0: no transposition). Random is
//! seeded (it plays the same every time).

use super::{Choice, Param, Unit};

pub const STYLES: &[Choice] = &[
    Choice { key: "up", name: "Up" },
    Choice { key: "down", name: "Down" },
    Choice { key: "up_down", name: "Up Down" },
    Choice { key: "random", name: "Random" },
];

pub const PARAMS: &[Param] = &[
    Param::choice("style", "Style", STYLES, 0),
    Param::number("rate", "Rate", 1.0, 16.0, 1.0, 1.0, Unit::Frames),
    Param::number("distance", "Distance", -24.0, 24.0, 12.0, 1.0, Unit::Semitones),
    Param::number("steps", "Steps", 0.0, 4.0, 0.0, 1.0, Unit::Count),
];
