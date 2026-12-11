//! Compressor's card in the device chain (DC10).
//!
//! The reference's Compressor (manual 29.9) reads left to right from where
//! compression starts to what comes out: threshold and knee, then the
//! amount (ratio), then the times, then the output (makeup and dry/wet).
//! The card keeps that order in four columns of the generic cells:
//!
//! | Detector  | Amount   | Time    | Output |
//! |-----------|----------|---------|--------|
//! | Threshold | Ratio    | Attack  | Makeup |
//! | Knee      | Infinite | Release | Auto   |
//! | Peak/RMS  |          |         | Mix    |
//!
//! Each switch sits under the knob it replaces (Infinite under Ratio, Auto
//! under Makeup). Four columns: the same width as the generic card.

use super::{Cell, Layout};
use crate::devices::compressor::PARAMS;

/// A parameter's index in the table, by its key.
fn index(key: &str) -> usize {
    PARAMS.iter().position(|p| p.key == key).unwrap_or(0)
}

/// The cells: (key, column, row).
pub const CELLS: [(&str, usize, usize); 10] = [
    ("threshold", 0, 0),
    ("knee", 0, 1),
    ("detection", 0, 2),
    ("ratio", 1, 0),
    ("ratio_infinite", 1, 1),
    ("attack", 2, 0),
    ("release", 2, 1),
    ("makeup", 3, 0),
    ("makeup_auto", 3, 1),
    ("mix", 3, 2),
];

pub fn layout() -> Layout {
    Layout { cols: 4, cells: CELLS.iter().map(|&(k, col, row)| Cell { param: index(k), col, row }).collect() }
}

#[cfg(test)]
#[path = "compressor_tests.rs"]
mod tests;
