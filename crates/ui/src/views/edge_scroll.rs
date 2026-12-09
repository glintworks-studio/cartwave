//! Scrolling while a drag is held at the view's edge (F10): a clip, its edge
//! or a time selection dragged to the left or right edge of the arrangement
//! moves the view along, as Live does, faster the deeper the pointer is in
//! the edge band (and past it). The view never scrolls before the song's start.

use std::time::Duration;

/// The band at each side, in logical px, where a held drag scrolls.
pub const EDGE_BAND: f32 = 24.0;
/// How often the view steps while the pointer is held there.
pub const STEP_EVERY: Duration = Duration::from_millis(16);
/// Logical px per step at the band's inner edge and at its outer edge (or past it).
const SLOW: f32 = 1.5;
const FAST: f32 = 8.0;

/// How far (logical px, negative to the left) the view scrolls in one step
/// with the pointer at `x` in a view `width` px wide; 0 outside the bands.
pub fn step_px(x: f32, width: f32) -> f32 {
    if width <= 2.0 * EDGE_BAND {
        return 0.0;
    }
    let depth = if x > width - EDGE_BAND {
        (x - (width - EDGE_BAND)) / EDGE_BAND
    } else if x < EDGE_BAND {
        -(EDGE_BAND - x) / EDGE_BAND
    } else {
        return 0.0;
    };
    let d = depth.clamp(-1.0, 1.0);
    d.signum() * (SLOW + (FAST - SLOW) * d.abs())
}

/// The view's new left edge (ticks) after one step at `x`.
pub fn scrolled(view: &crate::state::Viewport, x: f32, width: f32) -> f64 {
    let px = step_px(x, width);
    (view.scroll_ticks + view.px_to_ticks(px as f64)).max(0.0)
}

/// How far (ticks) a drag has carried what it holds: the pointer's move
/// `dx` (logical px) plus how far the view scrolled under it since the press.
pub fn drag_ticks(view: &crate::state::Viewport, dx: f32, scroll_at_press: f64) -> f64 {
    view.px_to_ticks(dx as f64) + (view.scroll_ticks - scroll_at_press)
}
