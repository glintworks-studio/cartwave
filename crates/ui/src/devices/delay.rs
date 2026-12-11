//! Delay (audio effect; the sound is the engine's, `engine::fx::delay`,
//! DC12).
//!
//! Parameters from the device-chain spec §4: Time (1 ms to 2 s, or synced
//! to the tempo in beats, straight, dotted or triplet, following tempo
//! automation), Feedback (0 to 100 %, which the DSP caps below runaway),
//! Ping-pong, a low cut and a high cut in the feedback path, and Mix. Live's
//! Delay is manual 29.11. Defaults the spec doesn't give are ours: synced, one
//! beat (Live's 4 sixteenths), straight, 250 ms, 50 %, ping-pong off, cuts at
//! 20 Hz and 20 kHz (open), Mix 50 %.
//!
//! What they mean in the sound (DC12): a synced time follows the song's
//! clock, so an echo lands on its beat even when the tempo changes between
//! a hit and its echo; Sync off uses Time. 100 % feedback is 0.95 (a repeat
//! 0.45 dB under the one before). The cuts are 12 dB per octave, −3 dB at
//! the set frequency, inside the loop (the first echo is cut once, each
//! repeat once more); at 20 Hz and 20 kHz they are off. Ping-pong sends the
//! input's middle to the left, then the repeats go right, left …. The
//! longest echo is 5 s (a longer synced time is held there). The engine's
//! table (`engine::fx::delay::PARAMS`) is this one, index for index: the
//! values go over as they are (`devices::engine_map`).

use super::{Choice, Param, Unit};

pub const FEELS: &[Choice] = &[
    Choice { key: "straight", name: "Straight" },
    Choice { key: "dotted", name: "Dotted" },
    Choice { key: "triplet", name: "Triplet" },
];

pub const PARAMS: &[Param] = &[
    Param::switch("sync", "Sync", true),
    Param::number("beats", "Beats", 0.25, 4.0, 1.0, 0.25, Unit::Beats),
    Param::choice("feel", "Feel", FEELS, 0),
    Param::number("time", "Time", 1.0, 2000.0, 250.0, 0.0, Unit::Ms),
    Param::number("feedback", "Feedback", 0.0, 100.0, 50.0, 0.0, Unit::Percent),
    Param::switch("ping_pong", "Ping-pong", false),
    Param::number("low_cut", "Low Cut", 20.0, 20000.0, 20.0, 0.0, Unit::Hz),
    Param::number("high_cut", "High Cut", 20.0, 20000.0, 20000.0, 0.0, Unit::Hz),
    Param::number("mix", "Mix", 0.0, 100.0, 50.0, 0.0, Unit::Percent),
];

#[cfg(test)]
#[path = "delay_tests.rs"]
mod tests;
