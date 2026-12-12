//! What gives way when the top bar runs out of room (UX.md TB8). The order
//! is the owner's (2026-12-02): the right-hand utilities collapse first, then
//! labels shorten; the transport never hides. The read-outs are the
//! utilities (Live 12 manual, ch. 38, 38.1.1: the CPU meter is one the user
//! may switch off). Since the Studio | NES switch (spec §2, SN1) the
//! spectrum has the second row to itself (beside the switch), so row 1's only
//! read-out is CPU / MEMORY. The keys, the display and TAP keep one size, and
//! the window's minimum is where the right group has all gone, so no label
//! ever has to shorten. The manual gives no order for a narrow window. The
//! export key (SN7) is not a utility: it stays until CPU / MEMORY has gone.

use super::topbar::CPU_MEM_W;
use crate::theme::tokens::*;

/// The bar's side padding (`.topbar`).
pub const PAD: f32 = 16.0;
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

/// What the bar's right group shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarFit {
    /// Row 2's spectrum well's width beside the switch (SN1; without a
    /// switch it takes the whole row: `row2_spectrum`).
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

/// The width of what never gives way: the padding, the keys, the display and
/// TAP, with `GAP` on both sides of the middle group (the bar's two spacers
/// share what is left over, so the display stays between them with or
/// without read-outs): 1206 px with the automation keys (1142 before the
/// display's METER cell). The window's
/// minimum is this on the 4 px grid (`TOPBAR_MIN_W`).
pub fn fixed_w(auto_keys: bool) -> f32 {
    2.0 * PAD + keys_w(auto_keys) + GAP + DISPLAY_W + GAP + KEY_TAP + GAP
}

/// The window's minimum width may never pass this (the owner,
/// d-2026-12-10-53): 1208 px since MT5's METER cell. Anything added to the
/// top bar later (RC8's Metronome key …) must fit by compacting the bar, not
/// by widening it past 1280; `topbar_meter_cell_tests` fails if it does.
pub const MIN_W_CEILING: f32 = 1280.0;

/// What row 1's right group shows in a window `w` logical px wide, and row
/// 2's spectrum. The export key (SN7) comes first; CPU / MEMORY is shown
/// while the room after the key and its gap holds it (from 1370 px with the
/// automation keys). Since SN1 the spectrum is in row 2, from the left
/// padding to 12 px before the switch.
pub fn fit(w: f32, auto_keys: bool) -> BarFit {
    let room = w.floor() - fixed_w(auto_keys) - if export_key(w, auto_keys) { KEY_BIG + GAP } else { 0.0 };
    BarFit { spectrum: row2_spectrum(w, true), cpu_mem: room >= CPU_MEM_W }
}

/// Row 2's spectrum well (SN1): the row's width less its 16 px sides, and
/// the switch with 12 px before it when the project has one.
pub fn row2_spectrum(w: f32, switch: bool) -> f32 {
    w.floor() - 2.0 * PAD - if switch { GAP + SWITCH_W } else { 0.0 }
}

/// The export key (Studio | NES spec §6.1, SN7): 40 px, 12 px after CPU /
/// MEMORY, the last thing in the bar. It is not a read-out: it keeps its
/// place while CPU / MEMORY gives way, and goes only below
/// the room for itself (under 1246 px with the automation keys), where
/// Ctrl/Cmd+Shift+R and File ▸ Export… still open the dialog. The window's
/// minimum stays the fixed controls' (UX.md TB8, PL-05).
pub fn export_key(w: f32, auto_keys: bool) -> bool {
    w.floor() - fixed_w(auto_keys) >= KEY_BIG
}

/// The bars a well `w` logical px wide shows: all 24 at 216 px; a wider
/// well (row 2, SN1) shows more, one bar every 8 px.
pub fn bars(w: f32) -> usize {
    ((w - 2.0 * SPECTRUM_PAD_X + STEP - SPECTRUM_BAR_W) / STEP).floor().max(1.0) as usize
}

/// The bands bar `k` of `n` shows the loudest of: between them the bars show
/// every band once (with all 24, its own).
pub fn bands(k: usize, n: usize) -> std::ops::Range<usize> {
    k * SPECTRUM_BARS / n..(k + 1) * SPECTRUM_BARS / n
}

/// Bar `k` of `n`'s level from the 24 bands `v`: with 24 bars or fewer the
/// loudest of its bands; with more (a wide well) the bands drawn as a curve
/// across the well, each bar the level between its two nearest bands.
pub fn level(v: &[f32; SPECTRUM_BARS], k: usize, n: usize) -> f32 {
    if n <= SPECTRUM_BARS {
        return v[bands(k, n)].iter().copied().fold(0.0, f32::max);
    }
    let x = k as f32 * (SPECTRUM_BARS - 1) as f32 / (n - 1) as f32;
    let i = (x.floor() as usize).min(SPECTRUM_BARS - 2);
    let t = x - i as f32;
    v[i] + (v[i + 1] - v[i]) * t
}
