//! Compressor (audio effect; DC1 stub: the parameter table only, the DSP is
//! DC10's).
//!
//! Parameters and ranges from the device-chain spec §4: Threshold (−60 to
//! 0 dB), Ratio (1:1 to 20:1, and ∞: the Infinite switch), Attack (0.1 to
//! 100 ms), Release (10 ms to 2 s), Knee (0 to 12 dB), Makeup (0 to 24 dB,
//! or Auto), Mix (0 to 100 %) and Peak/RMS detection; Live's Compressor is
//! manual 29.9. Defaults the spec doesn't give are ours: −20 dB, 4:1, 10 ms,
//! 100 ms, 6 dB, 0 dB, Auto off, 100 %, Peak.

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
