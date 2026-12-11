//! Reverb (audio effect; the sound is the engine's, `engine::fx::reverb`,
//! DC13: a fixed algorithmic reverb, a feedback-delay network of our own).
//!
//! Parameters from the device-chain spec §4: Size (room to hall), Decay (0.1
//! to 20 s), Pre-delay (0 to 250 ms), Damping (high-frequency decay), Width
//! and Mix. Live's Reverb is manual 29.32. Ranges and defaults the spec
//! doesn't give are ours: Size, Damping, Width and Mix in % (50, 50, 100,
//! 30), Decay 2 s, Pre-delay 20 ms.
//!
//! What they mean in the sound (DC13): Decay is the time for the tail to
//! fall 60 dB at low frequencies, as in the reference; Damping makes the
//! highs (4 kHz and up) die sooner, up to ten times sooner at 100 %; Size
//! scales the room from small and metallic to a hall (a decay shorter than
//! twice the room's longest echo shrinks the room to fit); Pre-delay delays
//! the wet signal only; Width narrows the wet signal to mono at 0 %; Mix at
//! 0 % gives the input back bit for bit. The engine's table
//! (`engine::fx::reverb::PARAMS`) is this one, index for index: the values
//! go over as they are (`devices::engine_map`).

use super::{Param, Unit};

pub const PARAMS: &[Param] = &[
    Param::number("size", "Size", 0.0, 100.0, 50.0, 0.0, Unit::Percent),
    Param::number("decay", "Decay", 0.1, 20.0, 2.0, 0.0, Unit::Seconds),
    Param::number("predelay", "Pre-delay", 0.0, 250.0, 20.0, 0.0, Unit::Ms),
    Param::number("damping", "Damping", 0.0, 100.0, 50.0, 0.0, Unit::Percent),
    Param::number("width", "Width", 0.0, 100.0, 100.0, 0.0, Unit::Percent),
    Param::number("mix", "Mix", 0.0, 100.0, 30.0, 0.0, Unit::Percent),
];

#[cfg(test)]
#[path = "reverb_tests.rs"]
mod tests;
