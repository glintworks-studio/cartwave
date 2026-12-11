//! Reverb (audio effect; DC1 stub: the parameter table only, the fixed
//! algorithmic reverb is DC13's).
//!
//! From Live's Reverb (manual 29.32): Predelay, Size, Decay, the input
//! filter's low and high cut, Stereo width (up to 120 degrees, as in Live)
//! and Dry/Wet. Early-reflection spin and shape, the diffusion network's
//! shelves, chorus, Freeze and Density are left out. The manual gives no
//! ranges for Size and Decay; ours: predelay 0…250 ms (20), size 0…100 %
//! (50), decay 100…20 000 ms (2000), low cut 20…2000 Hz (20), high cut
//! 500…20 000 Hz (8000), stereo 0…120 degrees (100), dry/wet 30 %.

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::number("predelay", "Predelay", 0.0, 250.0, 20.0, 0.0, Unit::Ms),
    Param::number("size", "Size", 0.0, 100.0, 50.0, 0.0, Unit::Percent),
    Param::number("decay", "Decay", 100.0, 20000.0, 2000.0, 0.0, Unit::Ms),
    Param::number("low_cut", "Low Cut", 20.0, 2000.0, 20.0, 0.0, Unit::Hz),
    Param::number("high_cut", "High Cut", 500.0, 20000.0, 8000.0, 0.0, Unit::Hz),
    Param::number("stereo", "Stereo", 0.0, 120.0, 100.0, 0.0, Unit::Degrees),
    Param::number("dry_wet", "Dry/Wet", 0.0, 100.0, 30.0, 0.0, Unit::Percent),
];
