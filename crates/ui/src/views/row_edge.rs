//! The line between two track rows, as a grab handle for the upper row's
//! height (UX.md T11, RS1).
//!
//! One [`RowEdge`] per track, laid over the header rows (after them, so it
//! is hit first): a band [`GRAB`] px above the hairline under the track, the
//! hairline, and [`GRAB`] px below it, across the whole header. Its own
//! pointer shape is ↕, so the toolkit shows it whenever the band is under
//! the pointer, whichever view the pointer came from (a row's own edge band,
//! before RS1, was 3 px above the hairline only and lost its ↕ to the row
//! below's leave). While hovered or dragged it marks the hairline with a line.
//!
//! Live: the manual (Arrangement View, "Selecting Clips and Time") has an
//! unfolded track's height dragged by the split line in its header, with
//! Alt / Option for every track; it doesn't say how wide the grab is or
//! whether the clip area takes it too (unverified). Ours: the header only.

use vizia::context::TreeProps;
use vizia::prelude::*;
use vizia::vg;

use super::chrome::CLIP_HIT_H;
use super::gfx;
use super::header_layout::{row, HeaderLayout, COL_B_W};
use crate::state::{Arrangement, ROW_HAIRLINE, ROW_H_DEFAULT};
use crate::theme::tokens::NEUTRAL_HI;
use crate::{AppEvent, Signals};

/// How far the band reaches on each side of the hairline (logical px). The
/// compact line's controls sit 4 px inside the row on both sides, so the band
/// never covers one.
pub const GRAB: f32 = 4.0;
/// The band's height: [`GRAB`] above, the hairline, [`GRAB`] below.
pub const BAND_H: f32 = 2.0 * GRAB + ROW_HAIRLINE;
/// Under the band's lower half, a full row's too-loud light keeps a click
/// target (it sits at the top of the fader column): this wide, centred on it.
pub const CLIP_NOTCH_W: f32 = 16.0;
/// What the band says on hover.
pub const HELP: &str = "Track height: drag the row's bottom edge \u{B7} Alt+wheel over a track";

/// The top of track `i`'s band in lane space (logical px from the first
/// row's top): [`GRAB`] above the hairline under its row.
pub fn band_top(a: &Arrangement, i: usize) -> f32 {
    a.lane_top(i) + a.lanes.get(i).map_or(ROW_H_DEFAULT, |l| l.height) - GRAB
}

/// What a point in track `i`'s band does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Drag: track `i`'s height.
    Resize,
    /// The next track's too-loud light (a click resets it).
    ClipMark(usize),
}

/// What the point (`x` across the header, `y` down from the band's top,
/// logical px) in track `i`'s band does.
pub fn part_at(a: &Arrangement, l: &HeaderLayout, i: usize, x: f32, y: f32) -> Part {
    let next = i + 1;
    // Right under this row is the next track's row (not an automation lane).
    let next_row = next < a.lanes.len() && !(a.auto_mode && a.row_pitch(i) > a.lanes[i].pitch());
    let below = (GRAB + ROW_HAIRLINE..GRAB + ROW_HAIRLINE + CLIP_HIT_H).contains(&y);
    let mid = l.col_b() + COL_B_W * 0.5;
    if next_row && below && row::parts(a.lanes[next].height).full && (x - mid).abs() < CLIP_NOTCH_W * 0.5 {
        Part::ClipMark(next)
    } else {
        Part::Resize
    }
}

/// Alt+wheel over a track changes its height (R35, P2-R); without Alt the
/// header column scrolls with the lanes. True when the wheel was used.
pub fn track_wheel(cx: &mut EventContext, s: &Signals, lane: usize, sy: f32, wheel: &mut crate::input::WheelSteps) -> bool {
    if cx.modifiers().alt() && sy != 0.0 {
        // ⌥+wheel in whole steps: a trackpad sends many small deltas per
        // swipe (MAC-CATCHUP.md, MC-D14); a mouse notch is one step.
        #[cfg(target_os = "macos")]
        let steps = wheel.steps(sy) as f32;
        #[cfg(not(target_os = "macos"))]
        let steps = {
            let _ = wheel;
            sy.signum()
        };
        if steps != 0.0 {
            let h = s.arrangement.with_untracked(|a| a.lanes.get(lane).map_or(ROW_H_DEFAULT, |l| l.height));
            cx.emit(AppEvent::SetLaneHeight(lane, h + steps * super::chrome::ROW_WHEEL_STEP));
            cx.emit(AppEvent::Commit);
        }
        true
    } else if s.lane_scroll_max.get_untracked() > 0.0 && sy != 0.0 {
        // The header column scrolls with the lanes.
        cx.emit(AppEvent::ScrollLanes(-sy * super::arrangement::LANE_SCROLL_PER_NOTCH));
        true
    } else {
        false
    }
}

/// The grab band under one track's row.
pub struct RowEdge {
    s: Signals,
    lane: usize,
    hover: bool,
    /// A drag in progress: (press y in window logical px, the height then).
    drag: Option<(f32, f32)>,
    wheel: crate::input::WheelSteps,
}

impl RowEdge {
    /// Track `lane`'s band, placed in the rows' container (absolute, in lane
    /// space).
    pub fn new(cx: &mut Context, s: Signals, lane: usize) -> Handle<'_, Self> {
        Self { s, lane, hover: false, drag: None, wheel: Default::default() }
            .build(cx, |_| {})
            .position_type(PositionType::Absolute)
            .left(Pixels(0.0))
            .width(s.header.map(|l| Pixels(l.row_w())))
            .height(Pixels(BAND_H))
            // A memo: only a change of this band's place re-applies it.
            .top(Memo::new(move |_| s.arrangement.with(|a| band_top(a, lane))).map(|t| Pixels(*t)))
            .cursor(CursorIcon::NsResize)
    }

    fn part(&self, cx: &EventContext) -> Part {
        let b = cx.bounds();
        let k = cx.scale_factor();
        let (x, y) = ((cx.mouse().cursor_x - b.x) / k, (cx.mouse().cursor_y - b.y) / k);
        let l = self.s.header.get_untracked();
        self.s.arrangement.with_untracked(|a| part_at(a, &l, self.lane, x, y))
    }

    /// The pointer shape and the help line for where the pointer is. Sent on
    /// every move: a view the pointer just left may have set its own shape
    /// after the toolkit set this band's.
    fn show(&self, cx: &mut EventContext) {
        let part = if self.drag.is_some() { Part::Resize } else { self.part(cx) };
        let (cursor, help) = match part {
            Part::Resize => (CursorIcon::NsResize, HELP),
            Part::ClipMark(_) => (CursorIcon::Default, super::chrome::VolumeFader::CLIP_HELP),
        };
        cx.emit(WindowEvent::SetCursor(cursor));
        cx.emit(AppEvent::HoverHelp(help.into()));
    }
}

impl View for RowEdge {
    fn element(&self) -> Option<&'static str> {
        Some("row-edge")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            // A quick pass can queue the enter behind the move that already
            // left: only the view still under the pointer sets its shape.
            WindowEvent::MouseEnter if cx.is_hovered() => {
                self.hover = true;
                self.show(cx);
                cx.needs_redraw();
            }
            WindowEvent::MouseLeave => {
                self.hover = false;
                // Into a row, the row says what it is on its own move; out of
                // the rows (the window, the lanes), the line ends.
                let (mx, my) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                let rows = cx.cache.get_bounds(cx.parent());
                if self.drag.is_none() && !rows.contains_point(mx, my) {
                    cx.emit(AppEvent::HoverHelp(String::new()));
                }
                cx.needs_redraw();
            }
            WindowEvent::MouseMove(_, _) => {
                if let Some((y0, h0)) = self.drag {
                    let y = cx.mouse().cursor_y / cx.scale_factor();
                    // Alt while dragging: every track takes the height (P2-R20).
                    if cx.modifiers().alt() {
                        let n = self.s.arrangement.with_untracked(|a| a.lanes.len());
                        for l in 0..n {
                            cx.emit(AppEvent::SetLaneHeight(l, h0 + (y - y0)));
                        }
                    } else {
                        cx.emit(AppEvent::SetLaneHeight(self.lane, h0 + (y - y0)));
                    }
                }
                self.show(cx);
            }
            WindowEvent::MouseDown(MouseButton::Left) => {
                match self.part(cx) {
                    Part::Resize => {
                        let h = self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).map_or(ROW_H_DEFAULT, |l| l.height));
                        self.drag = Some((cx.mouse().cursor_y / cx.scale_factor(), h));
                        cx.emit(AppEvent::GestureBegin);
                        cx.capture();
                        // The ↕ stays while the pointer runs ahead of the
                        // edge (a 4 px step, the height's limits).
                        cx.lock_cursor_icon();
                        cx.emit(WindowEvent::SetCursor(CursorIcon::NsResize));
                        cx.needs_redraw();
                    }
                    Part::ClipMark(next) => cx.emit(AppEvent::ResetTrackPeak(next)),
                }
                meta.consume();
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.drag.is_some() => {
                self.drag = None;
                cx.release();
                cx.unlock_cursor_icon();
                cx.emit(AppEvent::GestureEnd);
                // The rows moved under a still pointer: one move where it is
                // finds the view under it again (BA14: a second drag of the
                // same edge, then with Alt).
                let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                cx.emit_custom(Event::new(WindowEvent::MouseMove(x, y)).origin(Entity::root()).direct(Entity::root()));
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseScroll(_, sy) if track_wheel(cx, &self.s, self.lane, *sy, &mut self.wheel) => meta.consume(),
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        // Hovered or dragged: a neutral line over the hairline and the row
        // pixel above it, where to grab.
        if !(self.hover || self.drag.is_some()) {
            return;
        }
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        let hl = gfx::hairline(s);
        let hair = (r.top + GRAB * s).round();
        canvas.draw_rect(vg::Rect::from_ltrb(r.left, hair - hl, r.right, hair + hl), &gfx::fill(NEUTRAL_HI.with_alpha(0.5)));
    }
}
