//! Chord's card in the device chain (DC6).
//!
//! Live's Chord (manual 30.3) lays its six Shift knobs out in one row, left
//! to right, with each Shift's own controls under its knob. The card keeps
//! that: one column per shift, its knob on top and its on/off key under it,
//! and Level (the added notes' volume) last, beside the knobs:
//!
//! | Shift 1 | Shift 2 | … | Shift 6 | Level |
//! |---------|---------|---|---------|-------|
//! | On      | On      | … | On      |       |
//!
//! Seven columns of the generic cells (the generic card would put a
//! shift's key and knob in different columns).

use super::{Cell, Layout};
use crate::devices::chord::{on_param, shift_param, LEVEL, SHIFTS};

pub fn layout() -> Layout {
    let mut cells = Vec::with_capacity(2 * SHIFTS + 1);
    for s in 0..SHIFTS {
        cells.push(Cell { param: shift_param(s), col: s, row: 0 });
        cells.push(Cell { param: on_param(s), col: s, row: 1 });
    }
    cells.push(Cell { param: LEVEL, col: SHIFTS, row: 0 });
    Layout { cols: SHIFTS + 1, cells }
}

#[cfg(test)]
#[path = "chord_tests.rs"]
mod tests;
