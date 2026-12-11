//! Limiter (audio effect; the DSP is `engine::fx::limiter`, DC11): nothing
//! leaves it above its ceiling. Not the engine's own safety limiter.
//!
//! Parameters and ranges from the device-chain spec §4: Ceiling (−12 to
//! 0 dB), Gain (0 to 24 dB), Release (10 ms to 1 s). The spec's fixed 1 ms
//! lookahead is left out (DC11): the engine has no delay compensation yet,
//! so the Limiter has no lookahead and adds no delay; it turns the gain down
//! on the very sample that would go over. Live's Limiter is manual 29.24.
//! Defaults the spec doesn't give are ours: −1 dB (the engine's safety
//! ceiling), 0 dB, 100 ms.
//!
//! The order here is the engine's (`engine::fx::limiter::PARAMS`): DC3 maps
//! them index for index, and a test holds the two tables together.

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::number("ceiling", "Ceiling", -12.0, 0.0, -1.0, 0.0, Unit::Db),
    Param::number("gain", "Gain", 0.0, 24.0, 0.0, 0.0, Unit::Db),
    Param::number("release", "Release", 10.0, 1000.0, 100.0, 0.0, Unit::Ms),
];

#[cfg(test)]
#[path = "limiter_tests.rs"]
mod tests;
