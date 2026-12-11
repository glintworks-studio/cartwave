//! Compressor (audio effect; DC1 stub: the parameter table only, the DSP is
//! DC10's).
//!
//! From Live's Compressor (manual 29.9): Threshold, Ratio, Attack, Release,
//! Knee, Output and Dry/Wet. Sidechain, Lookahead, the Expand mode and the
//! Lin/Log envelope are left out. The manual gives no ranges; these are ours:
//! threshold −60…0 dB (−20), ratio 1…20 (4; 1 is no compression), attack
//! 0.1…100 ms (10), release 1…1000 ms (100), knee 0…18 dB (6; 0 is a hard
//! knee), output −24…+24 dB (0), dry/wet 0…100 % (100).

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::number("threshold", "Threshold", -60.0, 0.0, -20.0, 0.0, Unit::Db),
    Param::number("ratio", "Ratio", 1.0, 20.0, 4.0, 0.0, Unit::Ratio),
    Param::number("attack", "Attack", 0.1, 100.0, 10.0, 0.0, Unit::Ms),
    Param::number("release", "Release", 1.0, 1000.0, 100.0, 0.0, Unit::Ms),
    Param::number("knee", "Knee", 0.0, 18.0, 6.0, 0.0, Unit::Db),
    Param::number("output", "Output", -24.0, 24.0, 0.0, 0.0, Unit::Db),
    Param::number("dry_wet", "Dry/Wet", 0.0, 100.0, 100.0, 0.0, Unit::Percent),
];
