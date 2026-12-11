//! Limiter's card in the device chain (DC11): one column, in the order the
//! sound goes through it (the manual's 29.24 puts the input gain before the
//! limiting): Gain drives the input, Ceiling is the most that comes out,
//! Release is how it lets go.
//! The table's order (Ceiling, Gain, Release) stays the engine's; only the
//! cells move.

use super::{Cell, Layout};
use crate::devices::limiter::PARAMS;

/// Indices into the table (`devices::limiter::PARAMS`).
const CEILING: usize = 0;
const GAIN: usize = 1;
const RELEASE: usize = 2;

pub fn layout() -> Layout {
    debug_assert_eq!(PARAMS.len(), 3);
    let cells = [GAIN, CEILING, RELEASE].iter().enumerate().map(|(row, &param)| Cell { param, col: 0, row }).collect();
    Layout { cols: 1, cells }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Gain, Ceiling, Release top to bottom, every parameter once.
    #[test]
    fn gain_then_ceiling_then_release() {
        let l = layout();
        let names: Vec<_> = l.cells.iter().map(|c| (PARAMS[c.param].name, c.col, c.row)).collect();
        assert_eq!(names, vec![("Gain", 0, 0), ("Ceiling", 0, 1), ("Release", 0, 2)]);
        assert_eq!(l.width(), super::super::MIN_W);
    }
}
