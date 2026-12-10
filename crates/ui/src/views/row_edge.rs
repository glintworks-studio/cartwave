//! The line between two track rows, as a grab handle for the upper row's
//! height (UX.md T11, RS1).
//!
//! The band: [`GRAB`] px above the hairline under a track, the hairline, and
//! [`GRAB`] px below it, across the whole header. No view of its own (RS2:
//! one per track cost every frame's drawing about 7 % on 64 tracks): the
//! header views it lies on find it themselves ([`EdgeGrab`]), the track's
//! row (its bottom, and the next row's top), the automation lanes'
//! headers under a row (their top) and, under the last row, the rows'
//! viewport ([`RowsViewport`]). Whichever of them the pointer is in,
//! the ↕ shows; the view it leaves never puts the arrow back over a band
//! (the toolkit sends that leave after the next view's move; before RS1 the
//! row below's leave took the ↕ away). While hovered or dragged the track's
//! row draws a line over the hairline ([`Signals::row_edge`]).
//!
//! Live: the manual (Arrangement View, "Selecting Clips and Time") has an
//! unfolded track's height dragged by the split line in its header, with
//! Alt / Option for every track; it doesn't say how wide the grab is or
//! whether the clip area takes it too (unverified). Ours: the header only.

use vizia::context::TreeProps;
use vizia::events::EventMeta;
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
pub fn track_wheel(cx: &mut EventContext, s: &Signals, lane: usize, d: crate::input::Scroll, wheel: &mut crate::input::WheelSteps) -> bool {
    let sy = d.lines.1;
    if cx.modifiers().alt() && sy != 0.0 {
        // ⌥+wheel in whole steps: a trackpad sends many small deltas per
        // swipe (MAC-CATCHUP.md, MC-D14); a mouse notch is one step. The
        // deltas add up to a notch first on every platform (AR-28; Windows
        // precision touchpads send fractions of a notch too).
        let steps = wheel.steps(sy) as f32;
        if steps != 0.0 {
            let h = s.arrangement.with_untracked(|a| a.lanes.get(lane).map_or(ROW_H_DEFAULT, |l| l.height));
            cx.emit(AppEvent::SetLaneHeight(lane, h + steps * super::chrome::ROW_WHEEL_STEP));
            cx.emit(AppEvent::Commit);
        }
        true
    } else if s.lane_scroll_max.get_untracked() > 0.0 && sy != 0.0 {
        // The header column scrolls with the lanes (a swipe 1:1).
        let per = super::arrangement::LANE_SCROLL_PER_NOTCH;
        cx.emit(AppEvent::ScrollLanes(-d.content((per, per)).1));
        true
    } else {
        false
    }
}

/// The track whose band holds the point (`x` across the header, `y` in
/// lane space), unless the point is on a too-loud light's notch.
pub fn edge_at(a: &Arrangement, l: &HeaderLayout, x: f32, y: f32) -> Option<usize> {
    if !(0.0..l.row_w()).contains(&x) {
        return None;
    }
    let mut top = 0.0;
    for i in 0..a.lanes.len() {
        let band = top + a.lanes[i].height - GRAB;
        if y < band {
            return None;
        }
        if y < band + BAND_H {
            return (part_at(a, l, i, x, y - band) == Part::Resize).then_some(i);
        }
        top += if a.auto_mode { a.row_pitch(i) } else { a.lanes[i].pitch() };
    }
    None
}

/// Whether a track's too-loud light (at `x` across its fader view, `w`
/// wide) takes a press `y` px from the row's top: on its notch under the
/// band of the row above, or anywhere across the column where no band is.
pub fn clip_mark_hit(a: &Arrangement, lane: usize, x: f32, w: f32, y: f32) -> bool {
    let above = lane > 0 && lane < a.lanes.len() && !(a.auto_mode && a.row_pitch(lane - 1) > a.lanes[lane - 1].pitch());
    y < CLIP_HIT_H && (!above || (x - w * 0.5).abs() < CLIP_NOTCH_W * 0.5)
}

/// The pointer in the coordinates of the header rows' container `rows`
/// (logical px, x across the header, y in lane space). None outside the
/// rows' viewport (rows scrolled out of it don't count).
fn pointer_in_rows(cx: &mut EventContext, rows: Entity) -> Option<(f32, f32)> {
    let viewport = cx.with_current(rows, |cx| cx.parent());
    let (mx, my) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
    if !cx.cache.get_bounds(viewport).contains_point(mx, my) {
        return None;
    }
    let b = cx.cache.get_bounds(rows);
    let k = cx.scale_factor();
    Some(((mx - b.x) / k, (my - b.y) / k))
}

/// The band under the pointer, for a header view in the rows' container.
pub fn edge_under_pointer(cx: &mut EventContext, s: &Signals) -> Option<usize> {
    let rows = cx.parent();
    band_under_pointer(cx, s, rows)
}

fn band_under_pointer(cx: &mut EventContext, s: &Signals, rows: Entity) -> Option<usize> {
    let (x, y) = pointer_in_rows(cx, rows)?;
    let l = s.header.get_untracked();
    s.arrangement.with_untracked(|a| edge_at(a, &l, x, y))
}

/// The line goes to track `lane`'s row (or away): the rows redraw.
fn mark(cx: &mut EventContext, s: &Signals, rows: Entity, lane: Option<usize>) {
    if s.row_edge.get_untracked() != lane {
        s.row_edge.set(lane);
        cx.with_current(rows, |cx| cx.needs_redraw());
    }
}

/// The band's part of a header view's pointer handling: a track row, the
/// automation lanes' headers under one and the rows' viewport (under the
/// last row) each keep one.
#[derive(Default)]
pub struct EdgeGrab {
    /// The pointer is on a band (this view showed its ↕).
    over: bool,
    /// The last move took the pointer off a band (`left_band`).
    left: bool,
    /// A drag in progress: (track, press y in window logical px, its height then).
    drag: Option<(usize, f32, f32)>,
}

impl EdgeGrab {
    /// A drag of a track's height is in progress.
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The last move took the pointer off a band (once): the view says
    /// again what is under it.
    pub fn left_band(&mut self) -> bool {
        std::mem::take(&mut self.left)
    }

    /// Handles `we` if it is the band's: true then (the view does nothing
    /// else with it). A move off the band and a leave are handled and still
    /// passed on (false). For a view in the rows' container.
    pub fn event(&mut self, cx: &mut EventContext, s: &Signals, we: &WindowEvent, meta: &mut EventMeta) -> bool {
        let rows = cx.parent();
        self.event_in(cx, s, rows, we, meta)
    }

    fn event_in(&mut self, cx: &mut EventContext, s: &Signals, rows: Entity, we: &WindowEvent, meta: &mut EventMeta) -> bool {
        match we {
            WindowEvent::MouseMove(..) => {
                if let Some((lane, y0, h0)) = self.drag {
                    let y = cx.mouse().cursor_y / cx.scale_factor();
                    // Alt while dragging: every track takes the height (P2-R20).
                    if cx.modifiers().alt() {
                        let n = s.arrangement.with_untracked(|a| a.lanes.len());
                        for l in 0..n {
                            cx.emit(AppEvent::SetLaneHeight(l, h0 + (y - y0)));
                        }
                    } else {
                        cx.emit(AppEvent::SetLaneHeight(lane, h0 + (y - y0)));
                    }
                    return true;
                }
                match band_under_pointer(cx, s, rows) {
                    Some(lane) => {
                        // On every move: a view the pointer just left may have
                        // set its own shape after this one's.
                        self.over = true;
                        cx.emit(WindowEvent::SetCursor(CursorIcon::NsResize));
                        cx.emit(AppEvent::HoverHelp(HELP.into()));
                        mark(cx, s, rows, Some(lane));
                        true
                    }
                    None => {
                        if std::mem::take(&mut self.over) {
                            self.left = true;
                            cx.emit(WindowEvent::SetCursor(CursorIcon::Default));
                            mark(cx, s, rows, None);
                        }
                        false
                    }
                }
            }
            WindowEvent::MouseDown(MouseButton::Left) if self.drag.is_none() => {
                let Some(lane) = band_under_pointer(cx, s, rows) else { return false };
                let h = s.arrangement.with_untracked(|a| a.lanes.get(lane).map_or(ROW_H_DEFAULT, |l| l.height));
                self.drag = Some((lane, cx.mouse().cursor_y / cx.scale_factor(), h));
                cx.emit(AppEvent::GestureBegin);
                cx.capture();
                // The ↕ stays while the pointer runs ahead of the edge (a
                // 4 px step, the height's limits).
                cx.lock_cursor_icon();
                cx.emit(WindowEvent::SetCursor(CursorIcon::NsResize));
                mark(cx, s, rows, Some(lane));
                meta.consume();
                true
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.drag.is_some() => {
                self.drag = None;
                self.over = false;
                cx.release();
                cx.unlock_cursor_icon();
                cx.emit(AppEvent::GestureEnd);
                mark(cx, s, rows, None);
                // The rows moved under a still pointer: one move where it is
                // finds the view under it again, which shows the ↕ and the
                // line if it is still on a band (BA14: a second drag of the
                // same edge, then with Alt).
                let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                cx.emit_custom(Event::new(WindowEvent::MouseMove(x, y)).origin(Entity::root()).direct(Entity::root()));
                meta.consume();
                true
            }
            // Out of this view or one inside it (a leave goes to the view
            // left only: from the fader's top the row would miss it).
            WindowEvent::MouseOut => {
                // Into another view on a band, that view already showed it
                // (its move comes first); elsewhere the toolkit has set the
                // new view's own shape, so only the line goes.
                if !cx.is_hovered() {
                    self.over = false;
                }
                if self.drag.is_none() && band_under_pointer(cx, s, rows).is_none() && s.row_edge.get_untracked().is_some() {
                    mark(cx, s, rows, None);
                }
                false
            }
            _ => false,
        }
    }
}

/// The line over track `lane`'s hairline while its band is hovered or
/// dragged: the row's last pixel and the hairline, across the row (`r`, the
/// row's snapped bounds, the hairline its last device pixels).
pub fn draw_line(s: &Signals, lane: usize, canvas: &Canvas, r: vg::Rect, scale: f32) {
    if s.row_edge.get_untracked() != Some(lane) {
        return;
    }
    let hl = gfx::hairline(scale);
    let hair = r.bottom - hl;
    canvas.draw_rect(vg::Rect::from_ltrb(r.left, hair - hl, r.right, hair + hl), &gfx::fill(NEUTRAL_HI.with_alpha(0.5)));
}

/// The rows' viewport (it clips them as they scroll): under the last row it
/// is the band's lower half there. A single view, whatever the track count.
pub struct RowsViewport {
    s: Signals,
    edge: EdgeGrab,
}

impl RowsViewport {
    pub fn new(cx: &mut Context, s: Signals, content: impl FnOnce(&mut Context)) -> Handle<'_, Self> {
        Self { s, edge: EdgeGrab::default() }.build(cx, content)
    }
}

impl View for RowsViewport {
    fn element(&self) -> Option<&'static str> {
        Some("rows-viewport")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| {
            // The rows handle their own part (their events bubble up here).
            if matches!(we, WindowEvent::MouseOut) || cx.is_hovered() || self.edge.dragging() {
                let rows = cx.first_child();
                self.edge.event_in(cx, &self.s, rows, we, meta);
            }
        });
    }
}
