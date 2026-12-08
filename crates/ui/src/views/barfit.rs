//! What gives way when the top bar runs out of room (UX.md TB8). The order
//! is the owner's (2026-12-02): the right-hand utilities collapse first, then
//! labels shorten; the transport never hides. The read-outs are the
//! utilities (Live 12 manual, ch. 38, 38.1.1: the CPU meter is one the user
//! may switch off): the spectrum loses bars, then CPU / MEMORY goes, then the
//! spectrum goes. The keys, the display and TAP keep one size, and the
//! window's minimum is where the utilities have all gone, so no label ever
//! has to shorten. The manual gives no order for a narrow window. The export
//! key (SN7) is not a utility: it stays until the read-outs have all gone.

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
/// The narrowest spectrum beside CPU / MEMORY (12 bars), and alone (4 bars).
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

/// The width of what never gives way: the padding, the keys, the display and
/// TAP, with `GAP` on both sides of the middle group (the bar's two spacers
/// share what is left over, so the display stays between them with or
/// without read-outs): 1142 px with the automation keys. The window's
/// minimum is this on the 4 px grid (`TOPBAR_MIN_W`).
pub fn fixed_w(auto_keys: bool) -> f32 {
    2.0 * PAD + keys_w(auto_keys) + GAP + DISPLAY_W + GAP + KEY_TAP + GAP
}

/// The widest read-outs a window `w` logical px wide has room for, with
/// `GAP` between the bar's groups.
pub fn fit(w: f32, auto_keys: bool) -> BarFit {
    // The export key (SN7) comes first: the read-outs share what is left
    // after it and its gap.
    let room = w.floor() - fixed_w(auto_keys) - if export_key(w, auto_keys) { KEY_BIG + GAP } else { 0.0 };
    let spectrum = |room: f32| SPECTRUM_W - ((SPECTRUM_W - room).max(0.0) / STEP).ceil() * STEP;
    let beside = spectrum(room - GAP - CPU_MEM_W);
    if beside >= SPECTRUM_BESIDE {
        return BarFit { spectrum: beside, cpu_mem: true };
    }
    let alone = spectrum(room);
    BarFit { spectrum: if alone >= SPECTRUM_ALONE { alone } else { 0.0 }, cpu_mem: false }
}

/// The export key (Studio | NES spec §6.1, SN7): 40 px, 12 px after CPU /
/// MEMORY, the last thing in the bar. It is not a read-out: it keeps its
/// place while the spectrum and CPU / MEMORY give way, and goes only below
/// the room for itself (under 1182 px with the automation keys), where
/// Ctrl/Cmd+Shift+R and File ▸ Export… still open the dialog. The window's
/// minimum stays the fixed controls' (UX.md TB8, PL-05).
pub fn export_key(w: f32, auto_keys: bool) -> bool {
    w.floor() - fixed_w(auto_keys) >= KEY_BIG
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
