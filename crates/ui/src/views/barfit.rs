//! What gives way when the top bar runs out of room (UX.md TB8). The
//! transport, the tempo display, TAP and every key stay. The read-outs are
//! secondary (Live 12 manual, ch. 38, 38.1.1: the CPU meter is one the user
//! may switch off) and give way in this order: the spectrum loses bars, then
//! CPU / MEM goes, then the spectrum goes. The manual doesn't give an order
//! for a narrow window; this one is ours.

use super::topbar::CPU_MEM_W;
use crate::theme::tokens::*;

/// The bar's side padding (`.topbar`).
const PAD: f32 = 16.0;
/// The least gap between two of the bar's groups (`.bar-group`'s own gap).
pub const GAP: f32 = 12.0;
/// Between the keys of a group (`.key-group`).
const KEY_GAP: f32 = 8.0;
/// `.bar-divider`.
const DIVIDER: f32 = 1.0;
/// One spectrum bar and its gap: the step the spectrum narrows in.
pub const STEP: f32 = 8.0;
/// The spectrum well's side padding and bars.
pub const SPECTRUM_PAD_X: f32 = 12.0;
pub const SPECTRUM_BAR_W: f32 = 4.0;
pub const SPECTRUM_BARS: usize = 24;
/// The narrowest spectrum beside CPU / MEM (12 bars), and alone (4 bars).
const SPECTRUM_BESIDE: f32 = 120.0;
const SPECTRUM_ALONE: f32 = 56.0;

/// What the bar's right group shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarFit {
    /// The spectrum well's width (0: hidden).
    pub spectrum: f32,
    pub cpu_mem: bool,
}

/// The automation keys are in the bar (a dev hook leaves them out).
pub fn auto_keys() -> bool {
    // Asked on every tick, so the environment is read once.
    static SHOWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SHOWN.get_or_init(|| crate::dev::var("CARTWAVE_NO_AUTO_KEYS").is_none())
}

/// The keys: view (2), transport (4) and automation (3), a divider between.
fn keys_w(auto_keys: bool) -> f32 {
    let keys = |n: f32| n * KEY_BIG + (n - 1.0) * KEY_GAP;
    let divider = GAP + DIVIDER + GAP;
    keys(2.0) + divider + keys(4.0) + if auto_keys { divider + keys(3.0) } else { 0.0 }
}

/// The width of what never gives way (stub).
pub fn fixed_w(_auto_keys: bool) -> f32 {
    0.0
}

/// The widest read-outs a window `w` logical px wide has room for, with
/// `GAP` between the bar's groups.
pub fn fit(w: f32, auto_keys: bool) -> BarFit {
    let room = w.floor() - 2.0 * PAD - keys_w(auto_keys) - GAP - (DISPLAY_W + GAP + KEY_TAP) - GAP;
    let spectrum = |room: f32| SPECTRUM_W - ((SPECTRUM_W - room).max(0.0) / STEP).ceil() * STEP;
    let beside = spectrum(room - GAP - CPU_MEM_W);
    if beside >= SPECTRUM_BESIDE {
        return BarFit { spectrum: beside, cpu_mem: true };
    }
    let alone = spectrum(room);
    BarFit { spectrum: if alone >= SPECTRUM_ALONE { alone } else { 0.0 }, cpu_mem: false }
}

/// The bars a well `w` logical px wide shows: all 24 at its full width.
pub fn bars(w: f32) -> usize {
    (((w - 2.0 * SPECTRUM_PAD_X + STEP - SPECTRUM_BAR_W) / STEP).floor().max(1.0) as usize).min(SPECTRUM_BARS)
}

/// The bands bar `k` of `n` shows the loudest of: between them the bars show
/// every band once (with all 24, its own).
pub fn bands(k: usize, n: usize) -> std::ops::Range<usize> {
    k * SPECTRUM_BARS / n..(k + 1) * SPECTRUM_BARS / n
}
