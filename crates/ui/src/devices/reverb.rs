//! Reverb (audio effect; DC1 stub: the parameter table only, the reverb, a
//! feedback-delay network of our own, is DC13's).
//!
//! Parameters from the device-chain spec §4: Size (room to hall), Decay (0.1
//! to 20 s), Pre-delay (0 to 250 ms), Damping (high-frequency decay), Width
//! and Mix. Live's Reverb is manual 29.32. Ranges and defaults the spec
//! doesn't give are ours: Size, Damping, Width and Mix in % (50, 50, 100,
//! 30), Decay 2 s, Pre-delay 20 ms.

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::number("size", "Size", 0.0, 100.0, 50.0, 0.0, Unit::Percent),
    Param::number("decay", "Decay", 0.1, 20.0, 2.0, 0.0, Unit::Seconds),
    Param::number("predelay", "Pre-delay", 0.0, 250.0, 20.0, 0.0, Unit::Ms),
    Param::number("damping", "Damping", 0.0, 100.0, 50.0, 0.0, Unit::Percent),
    Param::number("width", "Width", 0.0, 100.0, 100.0, 0.0, Unit::Percent),
    Param::number("mix", "Mix", 0.0, 100.0, 30.0, 0.0, Unit::Percent),
];
