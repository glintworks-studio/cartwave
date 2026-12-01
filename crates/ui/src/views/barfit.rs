//! What gives way when the top bar runs out of room (UX.md TB8). Stubbed:
//! nothing gives way.

use crate::theme::tokens::*;

/// The least gap between two of the bar's groups (`.bar-group`'s own gap).
pub const GAP: f32 = 12.0;
/// One spectrum bar and its gap: the step the spectrum narrows in.
pub const STEP: f32 = 8.0;

/// What the bar's right group shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarFit {
    /// The spectrum well's width (0: hidden).
    pub spectrum: f32,
    pub cpu_mem: bool,
}

pub fn fit(_w: f32, _auto_keys: bool) -> BarFit {
    BarFit { spectrum: SPECTRUM_W, cpu_mem: true }
}

pub fn bars(_w: f32) -> usize {
    24
}

pub fn bands(k: usize, _n: usize) -> std::ops::Range<usize> {
    k..k + 1
}
