//! Limiter (audio effect; DC1 stub: the parameter table only, the DSP is
//! DC11's): nothing above the ceiling. Not the engine's own safety limiter.
//!
//! Parameters and ranges from the device-chain spec §4: Ceiling (−12 to
//! 0 dB), Gain (0 to 24 dB), Release (10 ms to 1 s); its 1 ms lookahead is
//! fixed, so it is not a parameter. Live's Limiter is manual 29.24. Defaults
//! the spec doesn't give are ours: −1 dB (the engine's safety ceiling), 0 dB,
//! 100 ms.

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::number("ceiling", "Ceiling", -12.0, 0.0, -1.0, 0.0, Unit::Db),
    Param::number("gain", "Gain", 0.0, 24.0, 0.0, 0.0, Unit::Db),
    Param::number("release", "Release", 10.0, 1000.0, 100.0, 0.0, Unit::Ms),
];
