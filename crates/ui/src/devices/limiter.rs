//! Limiter (audio effect; DC1 stub: the parameter table only, the DSP is
//! DC11's): nothing above the ceiling.
//!
//! From Live's Limiter (manual 29.24): Input Gain, Ceiling, Release and
//! Lookahead (1.5, 3 or 6 ms, as in Live). Link, Maximize, the ceiling modes
//! and M/S routing are left out. The manual gives no ranges; these are ours:
//! gain 0…24 dB (0), ceiling −24…0 dB (−0.3), release 1…1000 ms (300),
//! lookahead 3 ms.

use super::{Choice, Param, Unit};

pub const LOOKAHEADS: &[Choice] = &[
    Choice { key: "1.5ms", name: "1.5 ms" },
    Choice { key: "3ms", name: "3 ms" },
    Choice { key: "6ms", name: "6 ms" },
];

pub const PARAMS: &[Param] = &[
    Param::number("gain", "Gain", 0.0, 24.0, 0.0, 0.0, Unit::Db),
    Param::number("ceiling", "Ceiling", -24.0, 0.0, -0.3, 0.0, Unit::Db),
    Param::number("release", "Release", 1.0, 1000.0, 300.0, 0.0, Unit::Ms),
    Param::choice("lookahead", "Lookahead", LOOKAHEADS, 1),
];
