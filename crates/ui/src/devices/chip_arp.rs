//! Chip Arp (MIDI effect; DC1 stub: the parameter table only, the note
//! rewrite is DC5's): chords into frame-locked arpeggios, one note at a time.
//!
//! Parameters from the device-chain spec §3, which reduces Live's
//! Arpeggiator (manual 30.1): Style (seeded Random, so a render repeats),
//! Rate in console frames per step (1–16, never a beat division), Gate in
//! frames (1 to Rate; a Gate above Rate plays as Rate, legato), Octaves
//! (0–3 above the chord) and Hold. Defaults the spec doesn't give are ours:
//! Up, 1 frame (as the instrument's own arpeggio speed), legato, no octaves,
//! Hold off (the spec's).

use super::{Choice, Param, Unit};

pub const STYLES: &[Choice] = &[
    Choice { key: "up", name: "Up" },
    Choice { key: "down", name: "Down" },
    Choice { key: "up_down", name: "Up-Down" },
    Choice { key: "as_played", name: "As Played" },
    Choice { key: "random", name: "Random" },
];

pub const PARAMS: &[Param] = &[
    Param::choice("style", "Style", STYLES, 0),
    Param::number("rate", "Rate", 1.0, 16.0, 1.0, 1.0, Unit::Frames),
    Param::number("gate", "Gate", 1.0, 16.0, 16.0, 1.0, Unit::Frames),
    Param::number("octaves", "Octaves", 0.0, 3.0, 0.0, 1.0, Unit::Count),
    Param::switch("hold", "Hold", false),
];
