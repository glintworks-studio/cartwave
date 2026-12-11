//! Delay's card in the device chain (DC12).
//!
//! The reference's Delay (manual 29.11) reads left to right: the time, then
//! the feedback, then the filter and the dry/wet. DC1's table is already in
//! that order, so the generic card's three columns are the grouping:
//!
//! | Time  | Repeats   | Tone and output |
//! |-------|-----------|-----------------|
//! | Sync  | Time (ms) | Low Cut         |
//! | Beats | Feedback  | High Cut        |
//! | Feel  | Ping-pong | Mix             |
//!
//! Sync, Beats and Feel (the synced time) sit together; Time, the free
//! time, heads the next column, next to Sync. The reference shows only the
//! time Sync chooses; greying out the other one needs a per-cell "inactive"
//! hook in DC4's card drawing (the same one DC10's Infinite and Auto ask
//! for). Until then both stay live, and the one Sync doesn't choose has
//! no effect.

use crate::devices::{AudioEffect, Kind};

pub fn layout() -> super::Layout {
    super::generic(Kind::Audio(AudioEffect::Delay))
}

#[cfg(test)]
#[path = "delay_tests.rs"]
mod tests;
