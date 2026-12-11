//! Compressor (audio effect; the sound is the engine's,
//! `engine::fx::compressor`, DC10).
//!
//! Parameters and ranges from the device-chain spec §4: Threshold (−60 to
//! 0 dB), Ratio (1:1 to 20:1, and ∞: the Infinite switch), Attack (0.1 to
//! 100 ms), Release (10 ms to 2 s), Knee (0 to 12 dB), Makeup (0 to 24 dB,
//! or Auto), Mix (0 to 100 %) and Peak/RMS detection; Live's Compressor is
//! manual 29.9. Defaults the spec doesn't give are ours: −20 dB, 4:1, 10 ms,
//! 100 ms, 6 dB, 0 dB, Auto off, 100 %, Peak.
//!
//! What they mean in the sound (DC10): Attack and Release are time
//! constants (63 % of a change in gain reduction); Knee is measured on each
//! side of the threshold, as in the reference (a 6 dB knee at −20 dB starts
//! at −26 and is fully on at −14); Auto makeup gives back half of what the
//! curve takes from a 0 dBFS level, up to Makeup's 24 dB; RMS averages over
//! a fixed 10 ms, not a setting (both the owner's, d-2026-12-10-29). The engine's table
//! (`engine::fx::compressor::PARAMS`) is this one, index for index: the
//! values go over as they are (`devices::engine_map`).

use super::{Choice, Param, Unit};

pub const DETECTION: &[Choice] = &[Choice { key: "peak", name: "Peak" }, Choice { key: "rms", name: "RMS" }];

pub const PARAMS: &[Param] = &[
    Param::number("threshold", "Threshold", -60.0, 0.0, -20.0, 0.0, Unit::Db),
    Param::number("ratio", "Ratio", 1.0, 20.0, 4.0, 0.0, Unit::Ratio),
    Param::switch("ratio_infinite", "Infinite", false),
    Param::number("attack", "Attack", 0.1, 100.0, 10.0, 0.0, Unit::Ms),
    Param::number("release", "Release", 10.0, 2000.0, 100.0, 0.0, Unit::Ms),
    Param::number("knee", "Knee", 0.0, 12.0, 6.0, 0.0, Unit::Db),
    Param::number("makeup", "Makeup", 0.0, 24.0, 0.0, 0.0, Unit::Db),
    Param::switch("makeup_auto", "Auto", false),
    Param::number("mix", "Mix", 0.0, 100.0, 100.0, 0.0, Unit::Percent),
    Param::choice("detection", "Detection", DETECTION, 0),
];

#[cfg(test)]
#[path = "compressor_tests.rs"]
mod tests;
