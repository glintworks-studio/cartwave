//! Reverb's card in the device chain (DC13).
//!
//! The reference's Reverb (manual 29.32) keeps the room in its Global
//! section, in the order Predelay, Size, Decay, and the sound's color and
//! output after it. The card keeps that order in two columns of the generic
//! cells:
//!
//! | Room      | Output  |
//! |-----------|---------|
//! | Pre-delay | Damping |
//! | Size      | Width   |
//! | Decay     | Mix     |
//!
//! Two columns: the same width as the generic card.

use super::{Cell, Layout};
use crate::devices::reverb::PARAMS;

/// A parameter's index in the table, by its key.
fn index(key: &str) -> usize {
    PARAMS.iter().position(|p| p.key == key).unwrap_or(0)
}

/// The cells: (key, column, row).
pub const CELLS: [(&str, usize, usize); 6] = [
    ("predelay", 0, 0),
    ("size", 0, 1),
    ("decay", 0, 2),
    ("damping", 1, 0),
    ("width", 1, 1),
    ("mix", 1, 2),
];

pub fn layout() -> Layout {
    Layout { cols: 2, cells: CELLS.iter().map(|&(k, col, row)| Cell { param: index(k), col, row }).collect() }
}

#[cfg(test)]
#[path = "reverb_tests.rs"]
mod tests;
