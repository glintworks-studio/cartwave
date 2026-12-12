//! Arrangement view (lanes, grid, clips, playhead) and the track header column.
//!
//! All clips are painted by this single view rather than one vizia view per
//! clip: hit-testing, snapping and z-order are trivial and 200+ clips cost one
//! draw call site instead of 200 entities with style/layout overhead.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use vizia::prelude::*;
use vizia::vg;

use super::clip::{self, ClipAnim, ClipPaint};
use super::gfx::{self, Face};
use super::chrome::TrackRow;
use super::lane_grid;

mod carry;
#[cfg(test)]
use carry::carry_moved;
mod copy_auto;
#[cfg(test)]
mod outside_tests;

thread_local! {
    /// The arrangement's left and right edges and scale as last drawn
    /// (physical px), so a browser drag can find the clip under the pointer.
    static ARRANGEMENT_AT: Cell<Option<(f32, f32, f32)>> = const { Cell::new(None) };
    /// Batch 5: copied envelope (its length in ticks and relative points).
    static AUTO_CLIPBOARD: RefCell<Option<(u32, Vec<crate::automation::Pt>)>> = const { RefCell::new(None) };
}

/// The arrangement's left and right edges and scale as last drawn
/// (physical px).
pub fn arrangement_at() -> Option<(f32, f32, f32)> {
    ARRANGEMENT_AT.with(|c| c.get())
}

/// The clip under a window position (physical px), on a lane the browser
/// knows the row of; the newest (topmost) clip wins.
/// Where a double-click at `x` (logical px) makes its one-bar clip (F2): on
/// the bar under the pointer while the grid follows the zoom, so a new clip
/// starts on the bar line, as Live's do; on the grid line at or before the
/// pointer when the person chose a fixed grid; at the pointer with the
/// grid off (or the bypass key held).
pub fn new_clip_start(a: &state::Arrangement, x: f32, no_snap: bool) -> u32 {
    let t = a.view.x_to_tick(x as f64).max(0.0) as i64;
    let grid = a.grid_held(no_snap);
    if !grid.step.on {
        return t as u32;
    }
    // The bar in force (MT2): the meter map's bar line.
    if a.grid_opts.adaptive { a.meter.floor_to_bar(t) } else { grid.floor(t) }.max(0) as u32
}

/// A new clip's length (A8): one bar of the meter in force where it starts
/// (MT2; 3840 ticks in 4/4); in a short bar, to its end (owner,
/// d-2026-12-10-49: the bar clicked in, ending on the next bar line).
pub fn new_clip_len(a: &state::Arrangement, start: u32) -> u32 {
    let bar = a.meter.bar_at(start as i64);
    if bar.is_short() { ((bar.end() - start as i64) as u32).max(MIN_CLIP_TICKS) } else { bar.sig.bar_ticks() }
}

pub fn clip_at(a: &state::Arrangement, x: f32, y: f32) -> Option<u32> {
    let (left, right, s) = ARRANGEMENT_AT.with(|c| c.get())?;
    if x < left || x > right {
        return None;
    }
    let lane = super::browser::lane_at(x, y)?;
    let tick = a.view.x_to_tick(((x - left) / s) as f64);
    a.clips
        .iter()
        .rev()
        .find(|c| c.lane == lane && (c.start_ticks as f64) <= tick && tick < c.end_ticks() as f64)
        .map(|c| c.id)
}
use crate::notes::Note;
use crate::state::{self, TimeSel, MIN_CLIP_TICKS, TICKS_PER_BAR};
use crate::theme::tokens::*;
use crate::Signals;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    /// The clip's title strip (its name bar): a drag there moves the clip
    /// (Live 12 manual 6.7: only the clip bar drags a clip).
    Title,
    /// Under the title strip: a drag there selects time (manual 6.9).
    Body,
    LeftEdge,
    RightEdge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragMode {
    Move,
    ResizeLeft,
    ResizeRight,
}

#[derive(Clone, Debug)]
struct Origin {
    id: u32,
    lane: usize,
    start: u32,
    len: u32,
    notes: Vec<Note>,
}

#[derive(Clone, Debug)]
struct Drag {
    mode: DragMode,
    /// Mouse position at press, logical px relative to the view.
    press: (f32, f32),
    anchor: u32,
    origins: Vec<Origin>,
    moved: bool,
    /// Plain click on an already-selected clip collapses the selection on release.
    collapse_to: Option<u32>,
    /// Ctrl/Cmd-click on a selected clip (R28): it leaves the selection on
    /// release, unless the press turned into a drag.
    toggle_off: Option<u32>,
    /// The view's left edge (ticks) at the press: a drag held at the
    /// view's edge scrolls it, and what is dragged goes along (F10).
    scroll0: f64,
    /// Ctrl-drag (Option-drag on macOS) copies: the copies are made when the
    /// drag starts moving, so a Ctrl-click alone copies nothing.
    duplicate: bool,
    /// The copies were made: `origins` are the copies, at the originals' places.
    copied: bool,
    /// The snapped tick and the track under the press: a click without a
    /// drag puts the insert marker there (A1, R38: Split acts on it).
    press_at: (u32, usize),
}

/// How many rows a drag moves its clips when the mouse has moved `want` rows
/// (R53, manual 6.7: a clip is dragged to another track). Every track takes
/// clips (none is dimmed for being "not hardware", VISION.md); where a clip
/// would land past the ends, the drag holds at the nearest rows on the way
/// that fit them all.
fn drag_rows(a: &state::Arrangement, origins: &[Origin], want: i64) -> i64 {
    let n = a.lanes.len() as i64;
    let fits = |d: i64| {
        origins.iter().all(|o| {
            let l = o.lane as i64 + d;
            (0..n).contains(&l)
        })
    };
    (0..want.abs().min(n)).rev().map(|i| (i + 1) * want.signum()).find(|&d| fits(d)).unwrap_or(0)
}

/// Shift-click on clip `id` (F7, Live 12 manual 6.9: Shift extends an
/// existing selection): the clips already selected stay, the range from the
/// last selected clip to `id` joins them, and `id` ends the list so the
/// next Shift-click ranges from it.
pub(crate) fn extend_selection(a: &state::Arrangement, id: u32) -> Vec<u32> {
    let mut v = a.selection.clone();
    for c in clip_range(a, a.selection.last().copied(), id) {
        if !v.contains(&c) {
            v.push(c);
        }
    }
    v.retain(|&c| c != id);
    v.push(id);
    v
}

/// Whether a point `ly` px below its lane's top (of pitch `lane_h`) is in a
/// clip's title strip (F3): the clip's border and its 16 px header. A clip
/// whose body is too short to drag in (8 px or less under the header, as in
/// a name-strip row) is all title strip, so it still moves.
pub(crate) fn in_title_strip(lane_h: f32, ly: f32) -> bool {
    let top = CLIP_V_INSET;
    let bottom = lane_h - CLIP_V_INSET - state::ROW_HAIRLINE;
    let title_end = top + state::ROW_HAIRLINE + CLIP_HEADER_HEIGHT;
    bottom - title_end <= SP_2 || ly < title_end
}

/// Shift-click's range (R28): every clip on the tracks from `anchor`'s to
/// `id`'s that overlaps the time from the earlier start to the later end.
/// Without an anchor, just `id`.
pub(crate) fn clip_range(a: &state::Arrangement, anchor: Option<u32>, id: u32) -> Vec<u32> {
    let (Some(x), Some(y)) = (anchor.and_then(|i| a.clip(i)), a.clip(id)) else { return vec![id] };
    let (l0, l1) = (x.lane.min(y.lane), x.lane.max(y.lane));
    let (t0, t1) = (x.start_ticks.min(y.start_ticks), x.end_ticks().max(y.end_ticks()));
    let mut v: Vec<u32> = a
        .clips
        .iter()
        .filter(|c| c.lane >= l0 && c.lane <= l1 && c.start_ticks < t1 && c.end_ticks() > t0)
        .map(|c| c.id)
        .filter(|&c| c != x.id)
        .collect();
    // The anchor stays the range's start (a second Shift-click re-ranges from it).
    v.insert(0, x.id);
    v
}

pub struct Arrangement {
    s: Signals,
    drag: Option<Drag>,
    hover: Option<(u32, Zone)>,
    cursor: CursorIcon,
    anim: RefCell<HashMap<u32, ClipAnim>>,
    last_draw: Cell<Option<Instant>>,
    /// Set by `draw` while any clip easing is still in flight.
    animating: Rc<Cell<bool>>,
    /// Retained layer: lanes, grid and all settled clips, re-rendered only
    /// when its content hash changes (see `draw`).
    layer: RefCell<StaticLayer>,
    /// Scrollbar thumb being dragged, and the scrollbar under the mouse.
    sb_drag: Option<BarDrag>,
    sb_hover: Option<Axis>,
    /// A time-selection drag in empty lane space.
    time_drag: Option<TimeDrag>,
    /// Ctrl+Alt (Cmd+Option) drag in the lanes pans the view: the last
    /// pointer position, in logical px on screen.
    pan: Option<(f32, f32)>,
    /// Alt/Option + wheel over a lane: whole height steps from trackpad deltas.
    wheel: crate::input::WheelSteps,
    /// Batch 5: the automation lanes' editor (Automation Mode).
    auto: super::autolanes::Editor,
    /// Steps the view while a drag is held at its edge (F10).
    edge_timer: Option<Timer>,
}

/// The edge timer's step (F10): sent to the view itself.
struct EdgeStep;

#[derive(Clone, Copy, Debug)]
struct TimeDrag {
    /// Snapped tick and lane under the press, and the press position.
    tick: u32,
    lane: usize,
    press: (f32, f32),
    moved: bool,
    /// Pressed in this clip's body (F3): a click selects the clip, a drag
    /// selects time across it, as in Live.
    clip: Option<u32>,
}

/// Which scrollbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    /// Time (bottom edge).
    H,
    /// Lanes (right edge), only while they overflow.
    V,
}

/// A scrollbar's geometry along its axis, in logical px relative to the view.
#[derive(Clone, Copy, Debug)]
struct Bar {
    axis: Axis,
    track_start: f32,
    track_len: f32,
    thumb_start: f32,
    thumb_len: f32,
    /// The bar's position across its axis (its top or left edge).
    cross: f32,
    /// Scroll units (ticks or lane px) per px of thumb travel.
    units_per_px: f64,
}

#[derive(Clone, Copy, Debug)]
struct BarDrag {
    axis: Axis,
    /// Mouse position along the axis at press, and the scroll value then.
    press: f32,
    start: f64,
    units_per_px: f64,
}

/// Scrollbar thickness, inset from the edges, the hit band, and the shortest
/// thumb (logical px); extra bars of room after the song's end. The piano
/// roll's scroll bar uses the same ones.
pub(super) const BAR_THICK: f32 = 4.0;
pub(super) const BAR_INSET: f32 = 4.0;
pub(super) const BAR_HIT: f32 = 12.0;
pub(super) const BAR_MIN_THUMB: f32 = 24.0;
const SONG_TAIL_BARS: u32 = 4;

/// A scroll bar (track and thumb, physical px): a thin pill that brightens on
/// hover and while dragged. The piano roll draws its own the same way.
pub(super) fn draw_scroll_bar(canvas: &Canvas, track: vg::Rect, thumb: vg::Rect, s: f32, active: bool, hot: bool) {
    let rad = BAR_THICK * 0.5 * s;
    canvas.draw_rrect(gfx::rrect(track, rad), &gfx::fill(Rgba::white(0.04)));
    let alpha = if active { 0.45 } else if hot { 0.32 } else { 0.18 };
    canvas.draw_rrect(gfx::rrect(thumb, rad), &gfx::fill(Rgba::white(alpha)));
}

/// Extra px the retained layer's surface is allocated with (see `draw`).
const LAYER_SLACK: i32 = 256;

#[derive(Default)]
struct StaticLayer {
    surface: Option<vg::Surface>,
    image: Option<vg::Image>,
    key: u64,
}

/// What a right-click selects before its menu opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ContextPress {
    /// The clip under it, and no time.
    Clip(u32),
    /// The bar under it: it was outside the time selection.
    Bar(TimeSel),
    Keep,
}

/// The menu of a right-click at (x, y) and what it selects first. A lane is
/// empty space too (A19): its press selects the bar, and where Insert Shape
/// goes is settled here, before that.
pub(crate) fn context_at(a: &state::Arrangement, sel: Option<&super::autolanes::LaneSel>, time: Option<TimeSel>, x: f32, y: f32) -> (crate::edit::MenuSite, ContextPress) {
    use crate::edit::{MenuSite, Under};
    let tick = a.view.x_to_tick(x as f64);
    let lanes = super::autolanes::lanes(a);
    let in_lane = |under| crate::lane_shapes::menu_site(a, &lanes, sel, time, (tick, y), under);
    if let Some((id, _)) = Arrangement::hit_test(a, x, y) {
        return (in_lane(Under::Clip(id)).unwrap_or(MenuSite::Clip(id)), ContextPress::Clip(id));
    }
    let site = in_lane(Under::Empty).unwrap_or(MenuSite::Empty);
    let row = a.lane_at_clamped(y);
    if time.is_some_and(|ts| ts.contains(tick, row)) {
        return (site, ContextPress::Keep);
    }
    // The bar under the pointer, as the meter map counts it (MT2).
    let bar = a.meter.bar_at(tick.max(0.0) as i64);
    let (start, end) = (bar.start as u32, bar.end() as u32);
    (site, ContextPress::Bar(TimeSel { start, end, lane0: row, lane1: row }))
}

impl Arrangement {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        let animating = Rc::new(Cell::new(false));
        Self {
            s,
            drag: None,
            hover: None,
            cursor: CursorIcon::Default,
            anim: RefCell::new(HashMap::new()),
            last_draw: Cell::new(None),
            animating: animating.clone(),
            layer: RefCell::new(StaticLayer::default()),
            sb_drag: None,
            sb_hover: None,
            time_drag: None,
            pan: None,
            wheel: Default::default(),
            auto: Default::default(),
            edge_timer: None,
        }
        .build(cx, |_| {})
        .navigable(true)
        .height(Stretch(1.0))
        .width(Stretch(1.0))
        .bind(s.arrangement, |mut h| h.needs_redraw())
        .bind(s.transport, |mut h| h.needs_redraw())
        .bind(s.loop_on, |mut h| h.needs_redraw())
        .bind(s.lane_scroll, |mut h| h.needs_redraw())
        .bind(s.lane_scroll_max, |mut h| h.needs_redraw())
        .bind(s.time_sel, |mut h| h.needs_redraw())
        .bind(s.drag_preset, |mut h| h.needs_redraw())
        .bind(s.midi_drag, |mut h| h.needs_redraw())
        .bind(s.target, |mut h| h.needs_redraw())
        .bind(s.checked, |mut h| h.needs_redraw())
        .bind(s.guide, |mut h| h.needs_redraw())
        // Per-frame redraws only while easing is in flight.
        .bind(s.frame, move |mut h| {
            // Note: NOT `Handle::modify` here, it emits a full-window redraw.
            if animating.get() {
                h.needs_redraw();
            }
        })
    }

    /// Logical mouse position in lane space: relative to the view, plus the
    /// vertical lane scroll (lanes scroll when the piano roll leaves too little
    /// room for all of them).
    /// The pointer in logical px, without the lanes' vertical scroll (a pan
    /// changes that scroll, so it measures its moves on screen).
    fn screen_mouse(&self, cx: &EventContext) -> (f32, f32) {
        let s = cx.scale_factor();
        (cx.mouse().cursor_x / s, cx.mouse().cursor_y / s)
    }

    /// One step of a pan: the view follows the pointer, in time and (while
    /// the lanes overflow) up and down.
    fn on_pan(&mut self, cx: &mut EventContext) {
        let Some((x0, y0)) = self.pan else { return };
        let (x, y) = self.screen_mouse(cx);
        let (dx, dy) = (x - x0, y - y0);
        if dx != 0.0 {
            self.s.arrangement.update(|a| {
                a.view.scroll_ticks = pan_scroll(a.view.scroll_ticks, a.view.px_to_ticks(dx as f64));
            });
        }
        if dy != 0.0 && self.s.lane_scroll_max.get_untracked() > 0.0 {
            cx.emit(crate::AppEvent::ScrollLanes(-dy));
        }
        self.pan = Some((x, y));
        cx.needs_redraw();
    }

    /// A click on an amber tag (the NES side) opens the fix list at its row.
    fn tag_press(&mut self, cx: &mut EventContext) -> bool {
        let (x, y) = self.local_mouse(cx);
        let hit = self.s.nes.with_untracked(|m| {
            self.s.arrangement.with_untracked(|a| m.tags.iter().find(|t| tag_rect(a, t).is_some_and(|r| x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3)).map(|t| t.key))
        });
        match hit {
            Some(k) => {
                cx.emit(crate::AppEvent::FixOpenAt(k));
                true
            }
            None => false,
        }
    }

    fn local_mouse(&self, cx: &EventContext) -> (f32, f32) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        (
            (cx.mouse().cursor_x - b.x) / s,
            (cx.mouse().cursor_y - b.y) / s + self.s.lane_scroll.get_untracked(),
        )
    }

    fn hit_test(a: &state::Arrangement, x: f32, y: f32) -> Option<(u32, Zone)> {
        let lane = a.lane_at(y)?;
        let lane_h = a.lanes[lane].pitch();
        let ly = y - a.lane_top(lane);
        if !(CLIP_V_INSET..=lane_h - CLIP_V_INSET).contains(&ly) {
            return None;
        }
        // Topmost first: clips are drawn in list order.
        for c in a.clips.iter().rev().filter(|c| c.lane == lane) {
            let x0 = a.view.tick_to_x(c.start_ticks as f64) as f32;
            let x1 = a.view.tick_to_x(c.end_ticks() as f64) as f32;
            if x >= x0 && x <= x1 {
                // Edge zones shrink on tiny clips so the body stays grabbable.
                let zone_w = CLIP_RESIZE_ZONE.min((x1 - x0) * 0.25);
                let zone = if x - x0 <= zone_w {
                    Zone::LeftEdge
                } else if x1 - x <= zone_w {
                    Zone::RightEdge
                } else if in_title_strip(lane_h, ly) {
                    Zone::Title
                } else {
                    Zone::Body
                };
                return Some((c.id, zone));
            }
        }
        None
    }

    /// Batch 5: the automation lane under the mouse: its breakpoint hover
    /// and its help in the status bar.
    fn auto_hover(&mut self, cx: &mut EventContext) {
        let (mx, my) = self.local_mouse(cx);
        let lanes = self.s.arrangement.with_untracked(super::autolanes::lanes);
        if lanes.is_empty() {
            return;
        }
        let was = self.auto.hover.as_ref().map(|h| h.0.clone());
        if self.s.arrangement.with_untracked(|a| self.auto.hover(a, &lanes, mx, my)) {
            cx.needs_redraw();
        }
        let draw = self.s.piano.with_untracked(|p| p.draw);
        let was_hot = self.auto.handles.hot;
        if self.s.arrangement.with_untracked(|a| self.auto.hover_handles(a, &lanes, draw, mx, my)) {
            cx.needs_redraw();
        }
        let hot = self.auto.handles.hot;
        let now = self.auto.hover.as_ref().map(|h| h.0.clone());
        if hot != was_hot && hot.is_some() {
            cx.emit(crate::AppEvent::HoverHelp(hot.map(super::lane_warp::help).unwrap_or_default()));
        } else if now != was || hot != was_hot {
            let text = now.and_then(|k| lanes.iter().find(|g| g.key == k)).map(|g| super::autolanes::help(g, draw, self.s.arrangement.with_untracked(|a| a.grid_opts.snap))).unwrap_or_default();
            cx.emit(crate::AppEvent::HoverHelp(text));
        }
    }

    fn set_cursor(&mut self, cx: &mut EventContext, icon: CursorIcon) {
        if self.cursor != icon {
            self.cursor = icon;
            cx.emit(WindowEvent::SetCursor(icon));
        }
    }

    fn on_press(&mut self, cx: &mut EventContext) {
        let (mx, my) = self.local_mouse(cx);
        let mods = *cx.modifiers();
        let arr = self.s.arrangement;
        // Live's pan (Navigation and Zooming): Ctrl+Alt / Cmd+Option drag
        // anywhere in the lanes moves the view with the pointer.
        if crate::input::pan_drag(&mods) {
            self.pan = Some(self.screen_mouse(cx));
            self.set_cursor(cx, CursorIcon::Grabbing);
            cx.capture();
            cx.focus();
            return;
        }
        // Batch 5: a press in an automation lane edits its envelope.
        let lanes = arr.with_untracked(super::autolanes::lanes);
        if !lanes.is_empty() {
            if self.auto.press(cx, &self.s, &lanes, mx, my) {
                self.s.time_sel.set(None);
                cx.capture();
                cx.focus();
                cx.needs_redraw();
                return;
            }
            if self.auto.sel.take().is_some() {
                cx.needs_redraw();
            }
        }
        let hit = arr.with_untracked(|a| Self::hit_test(a, mx, my));

        let extend = mods.shift() && self.s.time_sel.with_untracked(|t| t.is_some());
        let hit = if extend { None } else { hit };
        let Some((id, zone)) = hit else {
            if mods.shift() {
                if let Some(ts) = self.s.time_sel.get_untracked() {
                    let (tick, lane) = self.tick_lane_at(mx, my, !crate::input::bypass_snap(&mods));
                    let g = self.s.arrangement.with_untracked(|a| a.grid_in().ticks_at(tick as i64));
                    let sel = TimeSel {
                        start: ts.start.min(tick),
                        end: ts.end.max(if tick >= ts.end { tick + g } else { tick }).max(ts.start.min(tick) + 1),
                        lane0: ts.lane0.min(lane),
                        lane1: ts.lane1.max(lane),
                    };
                    self.s.time_sel.set(Some(sel));
                    cx.focus();
                    return;
                }
            }
            if !mods.shift() {
                arr.update(|a| a.selection.clear());
            }
            // Drag across empty space selects time; a click sets the
            // insert marker.
            let (tick, lane) = self.tick_lane_at(mx, my, !crate::input::bypass_snap(&mods));
            self.time_drag = Some(TimeDrag {
                tick,
                lane,
                press: (mx, my),
                moved: false,
                clip: None,
            });
            self.s.time_sel.set(None);
            cx.capture();
            cx.focus();
            return;
        };
        self.s.time_sel.set(None);

        // Selection modifiers (R28, Live 12 manual §42.5 / §42.9): Ctrl/Cmd-click
        // adds or removes one clip; Shift-click extends the selection (F7):
        // it keeps what is selected and adds the range from the last
        // selected clip to this one (every clip on the tracks between,
        // overlapping the time between). A plain click selects one.
        let mut collapse_to = None;
        let mut toggle_off = None;
        let toggle = crate::input::command(&mods);

        // F3 (Live 12 manual 6.7, 6.9): in a clip's body, a plain press
        // selects the clip on release and a drag selects time across it;
        // only its title strip and edges drag it. With Shift or Ctrl/Cmd the
        // press changes the clip selection (below) and drags nothing.
        if zone == Zone::Body && !mods.shift() && !toggle {
            let (tick, lane) = self.tick_lane_at(mx, my, !crate::input::bypass_snap(&mods));
            arr.update(|a| {
                if !a.is_selected(id) {
                    a.selection = vec![id];
                }
            });
            self.time_drag = Some(TimeDrag {
                tick,
                lane,
                press: (mx, my),
                moved: false,
                clip: Some(id),
            });
            cx.capture();
            cx.focus();
            return;
        }
        arr.update(|a| {
            if mods.shift() {
                a.selection = extend_selection(a, id);
            } else if toggle {
                if a.is_selected(id) {
                    toggle_off = Some(id);
                } else {
                    a.selection.push(id);
                }
            } else if !a.is_selected(id) {
                a.selection = vec![id];
            } else {
                collapse_to = Some(id);
            }
        });

        if zone == Zone::Body {
            // Shift or Ctrl/Cmd in the body: the selection changes at once.
            if let Some(off) = toggle_off {
                arr.update(|a| a.selection.retain(|s| *s != off));
            }
            cx.focus();
            return;
        }
        let still_selected = arr.with_untracked(|a| a.is_selected(id));
        if !still_selected {
            return;
        }

        let mode = match zone {
            Zone::Title | Zone::Body => DragMode::Move,
            Zone::LeftEdge => DragMode::ResizeLeft,
            Zone::RightEdge => DragMode::ResizeRight,
        };

        let anchor = id;
        // Ctrl-drag (Option-drag on macOS) duplicates the selection and drags
        // the copies, once the drag moves (`on_drag`).
        let duplicate = mode == DragMode::Move && crate::input::duplicate_drag(&mods);
        if duplicate {
            collapse_to = None;
        }

        let origins = arr.with_untracked(|a| {
            a.selection
                .iter()
                .filter_map(|sid| a.clip(*sid))
                .map(|c| Origin {
                    id: c.id,
                    lane: c.lane,
                    start: c.start_ticks,
                    len: c.len_ticks,
                    notes: c.notes.clone(),
                })
                .collect::<Vec<_>>()
        });
        let ids: Vec<u32> = origins.iter().map(|o| o.id).collect();
        arr.update(|a| {
            a.raise(&ids);
            // The engine hears these trimming what they overlap during the drag.
            a.editing = ids.clone();
        });

        cx.emit(crate::AppEvent::GestureBegin);
        let press_at = self.tick_lane_at(mx, my, !crate::input::bypass_snap(&mods));
        let scroll0 = arr.with_untracked(|a| a.view.scroll_ticks);
        self.drag = Some(Drag {
            scroll0,
            mode,
            press: (mx, my),
            anchor,
            origins,
            moved: false,
            collapse_to,
            toggle_off,
            duplicate,
            copied: false,
            press_at,
        });
        cx.capture();
        cx.focus();
    }

    /// Snapped (or exact) tick and the lane at lane-space point (x, y).
    fn tick_lane_at(&self, x: f32, y: f32, snap: bool) -> (u32, usize) {
        self.s.arrangement.with_untracked(|a| {
            let t = a.view.x_to_tick(x as f64).max(0.0) as i64;
            let t = if snap { a.grid_in().round(t) } else { t };
            let lane = a.lane_at_clamped(y);
            (t.max(0) as u32, lane)
        })
    }

    fn on_time_drag(&mut self, cx: &mut EventContext) {
        let (mx, my) = self.local_mouse(cx);
        let snap = !crate::input::bypass_snap(cx.modifiers());
        let Some(td) = self.time_drag.as_mut() else { return };
        if !td.moved && (mx - td.press.0).abs() < 3.0 && (my - td.press.1).abs() < 3.0 {
            return;
        }
        let first = !td.moved;
        td.moved = true;
        let td = *td;
        if first && td.clip.is_some() {
            // The time selection replaces the clip the press selected.
            self.s.arrangement.update(|a| a.selection.clear());
        }
        let (tick, lane) = self.tick_lane_at(mx, my, snap);
        let (start, end) = (td.tick.min(tick), td.tick.max(tick));
        let grid = self.s.arrangement.with_untracked(|a| a.grid_in().ticks_at(start as i64));
        let sel = TimeSel {
            start,
            end: if end > start { end } else { start + grid },
            lane0: td.lane.min(lane),
            lane1: td.lane.max(lane),
        };
        self.s.time_sel.set_if_changed(Some(sel));
    }

    fn on_drag(&mut self, cx: &mut EventContext) {
        let (mx, my) = self.local_mouse(cx);
        let no_snap = crate::input::bypass_snap(cx.modifiers());
        let Some(drag) = self.drag.as_mut() else {
            return;
        };
        let (dx, dy) = (mx - drag.press.0, my - drag.press.1);
        if !drag.moved && dx.abs() < 3.0 && dy.abs() < 3.0 {
            return;
        }
        drag.moved = true;
        if std::mem::take(&mut drag.duplicate) {
            // The copies take the originals' places in the drag; the
            // originals stay where they are.
            let d = &mut *drag;
            d.copied = true;
            self.s.arrangement.update(|a| {
                let mut new_sel = Vec::new();
                for o in d.origins.iter_mut() {
                    let Some(mut c) = a.clip(o.id).cloned() else { continue };
                    let new_id = a.next_id;
                    a.next_id += 1;
                    if d.anchor == o.id {
                        d.anchor = new_id;
                    }
                    c.id = new_id;
                    c.rev = state::Rev::next();
                    o.id = new_id;
                    new_sel.push(new_id);
                    a.push_clip(c);
                }
                a.selection = new_sel.clone();
                a.editing = new_sel;
            });
            d.toggle_off = None;
        }
        let drag = drag.clone();

        self.s.arrangement.update(|a| {
            let d_ticks = super::edge_scroll::drag_ticks(&a.view, dx, drag.scroll0);
            let d = d_ticks.round() as i64;
            let Some(anchor) = drag.origins.iter().find(|o| o.id == drag.anchor) else {
                return;
            };
            // Manual 6.7: the dragged edges snap to other clips' edges as
            // well as to the grid (the anchor's edge first); everyone moves
            // by the same delta.
            let ids: Vec<u32> = drag.origins.iter().map(|o| o.id).collect();
            let others = a.clip_edges(&ids);
            let starts = |o: &Origin| o.start as i64;
            let ends = |o: &Origin| (o.start + o.len) as i64;
            let snapped = |edge: &dyn Fn(&Origin) -> i64, both: bool| -> i64 {
                let mut e = vec![edge(anchor) + d];
                e.extend(drag.origins.iter().filter(|o| o.id != anchor.id).map(|o| edge(o) + d));
                if both {
                    e.extend(drag.origins.iter().map(|o| ends(o) + d));
                }
                d + a.snap_shift(&e, &others, no_snap)
            };
            match drag.mode {
                DragMode::Move => {
                    let mut delta = snapped(&starts, true);
                    let min_start = drag
                        .origins
                        .iter()
                        .map(|o| o.start as i64)
                        .min()
                        .unwrap_or(0);
                    delta = delta.max(-min_start);
                    // Whole rows: the row under the mouse against the row pressed.
                    let want = a.lane_at_clamped(drag.press.1 + dy) as i64 - a.lane_at_clamped(drag.press.1) as i64;
                    let dlane = drag_rows(a, &drag.origins, want);
                    for o in &drag.origins {
                        if let Some(c) = a.clip_mut(o.id) {
                            c.start_ticks = (o.start as i64 + delta) as u32;
                            c.lane = (o.lane as i64 + dlane) as usize;
                        }
                    }
                }
                DragMode::ResizeRight => {
                    let delta = snapped(&ends, false);
                    for o in &drag.origins {
                        if let Some(c) = a.clip_mut(o.id) {
                            c.len_ticks = (o.len as i64 + delta).max(MIN_CLIP_TICKS as i64) as u32;
                            c.notes = o.notes.clone();
                        }
                    }
                }
                DragMode::ResizeLeft => {
                    let delta = snapped(&starts, false);
                    for o in &drag.origins {
                        let end = o.start as i64 + o.len as i64;
                        let new_start =
                            (o.start as i64 + delta).clamp(0, end - MIN_CLIP_TICKS as i64);
                        let shift = new_start - o.start as i64;
                        if let Some(c) = a.clip_mut(o.id) {
                            c.start_ticks = new_start as u32;
                            c.len_ticks = (end - new_start) as u32;
                            // Keep notes at their absolute song positions.
                            c.notes = o
                                .notes
                                .iter()
                                .filter(|n| n.start as i64 >= shift)
                                .map(|n| Note {
                                    start: (n.start as i64 - shift) as u32,
                                    ..*n
                                })
                                .collect();
                        }
                    }
                }
            }
        });
    }

    fn start_edge_timer(&mut self, cx: &mut EventContext) {
        let t = *self.edge_timer.get_or_insert_with(|| {
            cx.add_timer(super::edge_scroll::STEP_EVERY, None, |cx, action| {
                if let TimerAction::Tick(_) = action {
                    cx.emit(EdgeStep);
                }
            })
        });
        cx.start_timer(t);
    }

    /// One step of the edge timer: while a clip, its edge or a time
    /// selection is dragged at the view's left or right edge, the view
    /// scrolls and the drag follows the pointer's new place in time (F10).
    fn edge_step(&mut self, cx: &mut EventContext) {
        if self.drag.is_none() && self.time_drag.is_none() {
            if let Some(t) = self.edge_timer {
                cx.stop_timer(t);
            }
            return;
        }
        let (mx, _) = self.local_mouse(cx);
        let w = cx.bounds().w / cx.scale_factor();
        if super::edge_scroll::step_px(mx, w) == 0.0 {
            return;
        }
        // Only a gesture that has started moving drags the view along.
        if !self.drag.as_ref().is_some_and(|d| d.moved) && !self.time_drag.is_some_and(|t| t.moved) {
            return;
        }
        let before = self.s.arrangement.with_untracked(|a| a.view.scroll_ticks);
        let after = self.s.arrangement.with_untracked(|a| super::edge_scroll::scrolled(&a.view, mx, w));
        if after == before {
            return;
        }
        self.s.arrangement.update(|a| a.view.scroll_ticks = after);
        if self.drag.is_some() {
            self.on_drag(cx);
        } else {
            self.on_time_drag(cx);
        }
        cx.needs_redraw();
    }

    fn on_release(&mut self, cx: &mut EventContext) {
        if let Some(t) = self.edge_timer {
            cx.stop_timer(t);
        }
        if self.pan.take().is_some() {
            cx.release();
            self.set_cursor(cx, CursorIcon::Default);
            return;
        }
        if let Some(td) = self.time_drag.take() {
            cx.release();
            // A click (no drag) moves the insert marker; while stopped the
            // playhead goes there (playback starts from it).
            if !td.moved {
                if let Some(id) = td.clip {
                    self.s.arrangement.update(|a| a.selection = vec![id]);
                }
                cx.emit(crate::AppEvent::SetInsert(td.tick, td.lane));
            }
            return;
        }
        if let Some(drag) = self.drag.take() {
            cx.release();
            cx.emit(crate::AppEvent::GestureEnd);
            // Drop: the moved/resized/duplicated clips win and trim (or split)
            // whatever they overlap in their lane.
            self.s.arrangement.update(|a| {
                let winners = std::mem::take(&mut a.editing);
                if drag.moved {
                    a.resolve_overlaps(&winners);
                }
            });
            // Batch 5: moved clips take their automation with them, unless
            // Lock Envelopes is on (manual 26.9.2).
            if drag.moved && drag.mode == DragMode::Move && !self.s.settings.with_untracked(|st| st.lock_envelopes) {
                self.s.arrangement.update(|a| copy_auto::dropped(a, &drag.origins, drag.copied));
            }
            if !drag.moved {
                if let Some(id) = drag.collapse_to {
                    self.s.arrangement.update(|a| a.selection = vec![id]);
                }
                if let Some(id) = drag.toggle_off {
                    self.s.arrangement.update(|a| a.selection.retain(|s| *s != id));
                }
                cx.emit(crate::AppEvent::SetInsert(drag.press_at.0, drag.press_at.1));
            }
        }
    }

    fn update_hover(&mut self, cx: &mut EventContext) {
        let (mx, my) = self.local_mouse(cx);
        let hit = self.s.arrangement.with_untracked(|a| Self::hit_test(a, mx, my));
        if hit.map(|h| h.0) != self.hover.map(|h| h.0) {
            cx.needs_redraw();
        }
        // The clip's whole name in the status line (FX1, CL-07: the clip
        // truncates it; no tooltip, VISION.md principle 3). Leaving a clip
        // ends its line.
        match hit {
            Some((id, zone)) => {
                let name = self.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.name.clone()));
                if let Some(name) = name {
                    let words = match zone {
                        Zone::Body => crate::help_words::clip_body(&name),
                        Zone::Title => crate::help_words::clip(&name, false),
                        Zone::LeftEdge | Zone::RightEdge => crate::help_words::clip(&name, true),
                    };
                    cx.emit(crate::AppEvent::HoverHelp(words));
                }
            }
            None if self.hover.is_some() => cx.emit(crate::AppEvent::HoverHelp(String::new())),
            None => {}
        }
        self.hover = hit;
        let icon = match hit {
            Some((_, Zone::LeftEdge | Zone::RightEdge)) => CursorIcon::EwResize,
            // A hand over the title strip, as over a note in the piano roll:
            // it moves (F3). The body selects time: the plain pointer.
            Some((_, Zone::Title)) => CursorIcon::Grab,
            Some((_, Zone::Body)) => CursorIcon::Default,
            None => CursorIcon::Default,
        };
        self.set_cursor(cx, icon);
    }

    /// Right-click: a menu for the clip under the mouse (A18), or for the
    /// time selection / empty space (A19; outside a selection a one-bar
    /// selection is made where you clicked).
    fn on_context_menu(&mut self, cx: &mut EventContext) {
        let (mx, my) = self.local_mouse(cx);
        let time = self.s.time_sel.get_untracked();
        let (site, press) = self.s.arrangement.with_untracked(|a| context_at(a, self.auto.sel.as_ref(), time, mx, my));
        match press {
            ContextPress::Clip(id) => {
                self.s.arrangement.update(|a| {
                    if !a.is_selected(id) {
                        a.selection = vec![id];
                    }
                });
                self.s.time_sel.set(None);
            }
            ContextPress::Bar(ts) => {
                self.s.time_sel.set(Some(ts));
                self.s.arrangement.update(|a| a.selection.clear());
                cx.emit(crate::AppEvent::SetInsert(ts.start, ts.lane0));
            }
            ContextPress::Keep => {}
        }
        let s = cx.scale_factor();
        cx.emit(crate::AppEvent::ContextMenu(site, cx.mouse().cursor_x / s, cx.mouse().cursor_y / s));
    }

    /// Shift+F10 or the Menu key (MN-13, FX3): the selection's menu, placed
    /// at it: the selected clip's, else the time selection's, else the
    /// selected track's (beside its header), else the empty lane's at the
    /// insert marker. A place scrolled out of view is held at the view's edge.
    fn key_menu(&mut self, cx: &mut EventContext) {
        use crate::edit::MenuSite;
        let b = cx.bounds();
        let s = cx.scale_factor();
        if b.w <= 0.0 || b.h <= 0.0 {
            return;
        }
        let (bx, by, bw, bh) = (b.x / s, b.y / s, b.w / s, b.h / s);
        let time = self.s.time_sel.get_untracked();
        let scroll = self.s.lane_scroll.get_untracked();
        let (site, tick, lane) = self.s.arrangement.with_untracked(|a| {
            if let Some(c) = a.first_selected() {
                (MenuSite::Clip(c.id), Some(c.start_ticks), c.lane)
            } else if let Some(t) = time {
                (MenuSite::Empty, Some(t.start), t.lane0)
            } else if let Some(&l) = a.track_sel.first() {
                (MenuSite::Track(l), None, l)
            } else {
                (MenuSite::Empty, Some(a.insert.0), a.insert.1)
            }
        });
        let Some(mid) = self.s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| a.lane_top(lane) - scroll + l.height * 0.5)) else { return };
        let y = by + mid.clamp(0.0, bh);
        let x = match tick {
            Some(t) => {
                let x = self.s.arrangement.with_untracked(|a| a.view.tick_to_x(t as f64)) as f32;
                // A clip's menu opens a little inside it; the marker's on it.
                let inset = if matches!(site, MenuSite::Clip(_)) { SP_2 } else { 0.0 };
                bx + (x + inset).clamp(0.0, bw)
            }
            // Beside the track's header (left or right of the lanes).
            None => match super::browser::lane_row(lane) {
                Some(r) => (r.x + r.w) / s - SP_2,
                None => bx + SP_2,
            },
        };
        cx.emit(crate::AppEvent::ContextMenu(site, x, y));
    }

    /// Mouse position relative to the view, without the lane scroll.
    fn view_mouse(cx: &EventContext) -> (f32, f32) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s)
    }

    /// The time scrollbar along the bottom (always shown) and the lane
    /// scrollbar along the right (only while lanes overflow), for a view of
    /// `w` x `h` logical px.
    fn bars(&self, a: &state::Arrangement, w: f32, h: f32) -> (Bar, Option<Bar>) {
        let v_max = self.s.lane_scroll_max.get_untracked();
        let has_v = v_max > 0.0;
        let corner = if has_v { BAR_INSET + BAR_THICK } else { 0.0 };

        // Time: the song (clips and loop end) plus a tail, or as far as the
        // view already reaches.
        let ppt = a.view.px_per_tick;
        let view_ticks = w as f64 / ppt;
        let song_end = a
            .clips
            .iter()
            .map(|c| c.end_ticks() as f64)
            .fold(self.s.transport.with_untracked(|t| t.loop_end_ticks), f64::max);
        let total = (song_end + (SONG_TAIL_BARS * TICKS_PER_BAR) as f64)
            .max(a.view.scroll_ticks + view_ticks);
        let len = (w - 2.0 * BAR_INSET - corner).max(1.0);
        let thumb = (len * (view_ticks / total) as f32).clamp(BAR_MIN_THUMB.min(len), len);
        let range = (total - view_ticks).max(0.0);
        let t = if range > 0.0 { (a.view.scroll_ticks / range).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let hbar = Bar {
            axis: Axis::H,
            track_start: BAR_INSET,
            track_len: len,
            thumb_start: BAR_INSET + t * (len - thumb),
            thumb_len: thumb,
            cross: h - BAR_INSET - BAR_THICK,
            units_per_px: if len > thumb { range / (len - thumb) as f64 } else { 0.0 },
        };

        let vbar = has_v.then(|| {
            let content = a.lanes_height();
            let len = (h - 2.0 * BAR_INSET - BAR_INSET - BAR_THICK).max(1.0);
            let thumb = (len * h / content).clamp(BAR_MIN_THUMB.min(len), len);
            let t = (self.s.lane_scroll.get_untracked() / v_max).clamp(0.0, 1.0);
            Bar {
                axis: Axis::V,
                track_start: BAR_INSET,
                track_len: len,
                thumb_start: BAR_INSET + t * (len - thumb),
                thumb_len: thumb,
                cross: w - BAR_INSET - BAR_THICK,
                units_per_px: if len > thumb { (v_max / (len - thumb)) as f64 } else { 0.0 },
            }
        });
        (hbar, vbar)
    }

    /// The scrollbar under view-relative point (x, y), if any.
    fn bar_at(&self, cx: &EventContext, x: f32, y: f32) -> Option<Bar> {
        let s = cx.scale_factor();
        let (w, h) = (cx.bounds().w / s, cx.bounds().h / s);
        let (hb, vb) = self.s.arrangement.with_untracked(|a| self.bars(a, w, h));
        if let Some(vb) = vb {
            if x >= w - BAR_HIT && y >= vb.track_start && y <= vb.track_start + vb.track_len {
                return Some(vb);
            }
        }
        (y >= h - BAR_HIT && x >= hb.track_start && x <= hb.track_start + hb.track_len)
            .then_some(hb)
    }

    fn scroll_value(&self, axis: Axis) -> f64 {
        match axis {
            Axis::H => self.s.arrangement.with_untracked(|a| a.view.scroll_ticks),
            Axis::V => self.s.lane_scroll.get_untracked() as f64,
        }
    }

    fn set_scroll(&self, cx: &mut EventContext, axis: Axis, v: f64) {
        match axis {
            Axis::H => self.s.arrangement.update(|a| a.view.scroll_ticks = v.max(0.0)),
            Axis::V => {
                let cur = self.s.lane_scroll.get_untracked();
                cx.emit(crate::AppEvent::ScrollLanes(v as f32 - cur));
            }
        }
    }

    /// Mouse down on a scrollbar: grab the thumb, or jump so the thumb is
    /// centred on the click and grab it there. Returns false if no bar was hit.
    fn bar_press(&mut self, cx: &mut EventContext) -> bool {
        let (x, y) = Self::view_mouse(cx);
        let Some(bar) = self.bar_at(cx, x, y) else { return false };
        let pos = if bar.axis == Axis::H { x } else { y };
        let mut start = self.scroll_value(bar.axis);
        let on_thumb = pos >= bar.thumb_start && pos <= bar.thumb_start + bar.thumb_len;
        if !on_thumb {
            let centre = bar.thumb_start + bar.thumb_len * 0.5;
            start = (start + (pos - centre) as f64 * bar.units_per_px).max(0.0);
            self.set_scroll(cx, bar.axis, start);
        }
        self.sb_drag = Some(BarDrag {
            axis: bar.axis,
            press: pos,
            start,
            units_per_px: bar.units_per_px,
        });
        cx.capture();
        cx.needs_redraw();
        true
    }

    fn bar_drag(&mut self, cx: &mut EventContext) {
        let Some(d) = self.sb_drag else { return };
        let (x, y) = Self::view_mouse(cx);
        let pos = if d.axis == Axis::H { x } else { y };
        let v = (d.start + (pos - d.press) as f64 * d.units_per_px).max(0.0);
        self.set_scroll(cx, d.axis, v);
        if d.axis == Axis::H {
            crate::pause_follow(&self.s, crate::FollowWhy::Scroll);
        }
    }

    /// Hover over a scrollbar; returns true while the mouse is on one.
    fn bar_hover(&mut self, cx: &mut EventContext) -> bool {
        let (x, y) = Self::view_mouse(cx);
        let axis = self.bar_at(cx, x, y).map(|b| b.axis);
        if axis != self.sb_hover {
            self.sb_hover = axis;
            cx.needs_redraw();
        }
        axis.is_some()
    }

    /// Lanes, grid and loop shading (the bottom of the retained layer).
    fn draw_background(
        &self,
        canvas: &Canvas,
        a: &state::Arrangement,
        rect: vg::Rect,
        s: f32,
        lanes_bottom: f32,
        loop_end: f64,
    ) {
        let view = a.view;
        let lanes_top = lanes_bottom - a.lanes_height() * s;
        let row_y = |i: usize| lanes_top + a.lane_top(i) * s;
        // Below the lanes: the canvas gradient (no lanes to draw there).
        canvas.draw_rect(rect, &gfx::vgrad(rect, CANVAS_TOP, CANVAS_BOTTOM));
        // Lane rows (VISUAL-SPEC.md §2.4): alternating #171717 / #141414,
        // each 72 px over its #1A1A1A hairline.
        let hl = gfx::hairline(s);
        for i in 0..a.lanes.len() {
            let y0 = row_y(i).round();
            let y1 = row_y(i + 1).round();
            if y1 < rect.top || y0 > rect.bottom {
                continue;
            }
            canvas.draw_rect(vg::Rect::from_ltrb(rect.left, y0, rect.right, y1 - hl), &gfx::fill(if i % 2 == 1 { ROW_B } else { ROW_A }));
            canvas.draw_rect(vg::Rect::from_ltrb(rect.left, y1 - hl, rect.right, y1), &gfx::fill(LINE));
        }

        // The grid in effect over the rows, as in the lanes (`lane_grid`;
        // hairlines stop at each row's hairline): one draw call, and
        // only the part in `rect` (64 rows reach far below it).
        let grid_top = lanes_top.round();
        let grid_bottom = row_y(a.lanes.len()).round();
        lane_grid::draw_lines_in(canvas, &view, &a.grid_in(), (rect.left, rect.width(), s), (grid_top, grid_bottom, hl), rect, |l| Some(l.color()));
        // Row hairlines stay on top of the grid (those in `rect`).
        for i in 1..=a.lanes.len() {
            let y1 = row_y(i).round();
            if y1 < rect.top || y1 - hl > rect.bottom {
                continue;
            }
            canvas.draw_rect(vg::Rect::from_ltrb(rect.left, y1 - hl, rect.right, y1), &gfx::fill(LINE));
        }
        let _ = loop_end;
    }
}

impl View for Arrangement {
    fn element(&self) -> Option<&'static str> {
        Some("arrangement")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|_: &EdgeStep, meta| {
            meta.consume();
            self.edge_step(cx);
        });
        event.map(|k: &crate::edit::KeyMenu, _| {
            if k.0 == crate::shortcuts::Ctx::Arrangement {
                self.key_menu(cx);
            }
        });
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                cx.emit(crate::AppEvent::EditorFocus(crate::shortcuts::Ctx::Arrangement));
                if self.s.guide.get_untracked() {
                    cx.emit(crate::AppEvent::CloseGuide);
                }
                if !self.bar_press(cx) && !self.tag_press(cx) {
                    self.on_press(cx);
                    if self.drag.is_some() || self.time_drag.is_some() {
                        self.start_edge_timer(cx);
                    }
                }
                meta.consume();
            }
            WindowEvent::MouseDown(MouseButton::Right) => {
                cx.emit(crate::AppEvent::EditorFocus(crate::shortcuts::Ctx::Arrangement));
                self.on_context_menu(cx);
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left)
                if {
                    let (x, y) = Self::view_mouse(cx);
                    self.bar_at(cx, x, y).is_some()
                } =>
            {
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left)
                if {
                    let (mx, my) = self.local_mouse(cx);
                    let lanes = self.s.arrangement.with_untracked(super::autolanes::lanes);
                    !lanes.is_empty() && lanes.iter().any(|g| g.contains(my)) && {
                        let s = self.s;
                        self.auto.double_click(cx, &s, &lanes, mx, my)
                    }
                } =>
            {
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                // On a clip: open it in the piano roll. On empty lane space: a
                // new 1-bar clip at the snapped position (it wins overlaps).
                let (mx, my) = self.local_mouse(cx);
                let hit = self.s.arrangement.with_untracked(|a| Self::hit_test(a, mx, my));
                match hit {
                    Some((id, _)) => cx.emit(crate::AppEvent::OpenPiano(id)),
                    None => {
                        let lane = self.s.arrangement.with_untracked(|a| a.lane_at(my));
                        let no_snap = crate::input::bypass_snap(cx.modifiers());
                        if let Some(lane) = lane {
                            let random = self.s.settings.with_untracked(|st| st.new_clip_colour == "random");
                            self.s.arrangement.update(|a| {
                                let start = new_clip_start(a, mx, no_snap);
                                let id = a.add_clip(lane, start, new_clip_len(a, start));
                                a.colour_new_clips(&[id], random);
                                a.selection = vec![id];
                            });
                            cx.emit(crate::AppEvent::Commit);
                        }
                    }
                }
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) => {
                if self.auto.busy() {
                    let (mx, my) = self.local_mouse(cx);
                    let lanes = self.s.arrangement.with_untracked(super::autolanes::lanes);
                    let s = self.s;
                    self.auto.drag(cx, &s, &lanes, mx, my);
                    cx.needs_redraw();
                    return;
                }
                if self.pan.is_some() {
                    self.on_pan(cx);
                } else if self.sb_drag.is_some() {
                    self.bar_drag(cx);
                } else if self.time_drag.is_some() {
                    self.on_time_drag(cx);
                } else if self.drag.is_none() && self.bar_hover(cx) {
                    // Over a scrollbar: no clip hover.
                    if self.hover.take().is_some() {
                        cx.needs_redraw();
                    }
                    self.set_cursor(cx, CursorIcon::Default);
                } else if self.drag.is_some() {
                    self.on_drag(cx);
                    let icon = match self.drag.as_ref().map(|d| d.mode) {
                        Some(DragMode::Move) => CursorIcon::Grabbing,
                        _ => CursorIcon::EwResize,
                    };
                    self.set_cursor(cx, icon);
                } else {
                    self.update_hover(cx);
                    self.auto_hover(cx);
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.auto.busy() => {
                cx.release();
                let s = self.s;
                self.auto.release(cx, &s);
                cx.needs_redraw();
            }
            WindowEvent::MouseUp(MouseButton::Left) => {
                if self.sb_drag.take().is_some() {
                    cx.release();
                    cx.needs_redraw();
                    self.bar_hover(cx);
                    return;
                }
                self.on_release(cx);
                self.update_hover(cx);
            }
            WindowEvent::GeometryChanged(_) => {
                let w = cx.bounds().w / cx.scale_factor();
                if self.s.arrangement.with_untracked(|a| a.view_w != w) {
                    self.s.arrangement.update(|a| a.view_w = w);
                }
            }
            WindowEvent::MouseLeave if self.drag.is_none() => {
                self.hover = None;
                self.s.arrangement.with_untracked(|a| self.auto.leave(a));
                if self.sb_drag.is_none() {
                    self.sb_hover = None;
                }
                cx.needs_redraw();
                self.set_cursor(cx, CursorIcon::Default);
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) => {
                let (mx, _) = self.local_mouse(cx);
                let Some(d) = crate::input::Scroll::of(we, cx.scale_factor()) else { return };
                let sy = d.lines.1;
                // Alt/Option + wheel over a track's lane: that track gets one
                // step taller or shorter, as over its header (Live).
                if !crate::input::zoom_wheel(cx.modifiers()) && crate::input::height_wheel(cx.modifiers()) && sy != 0.0 {
                    let (_, my) = self.local_mouse(cx);
                    // Small deltas (a trackpad's swipe) add up to a notch
                    // first, on every platform (AR-28).
                    let steps = self.wheel.steps(sy) as f32;
                    let lane = self.s.arrangement.with_untracked(|a| a.lane_at(my).map(|l| (l, a.lanes[l].height)));
                    if let Some((lane, h)) = lane {
                        if steps != 0.0 {
                            cx.emit(crate::AppEvent::SetLaneHeight(lane, h + steps * super::chrome::ROW_WHEEL_STEP));
                            cx.emit(crate::AppEvent::Commit);
                        }
                    }
                    meta.consume();
                    return;
                }
                wheel(cx, &self.s, mx as f64, d, true);
                meta.consume();
            }
            WindowEvent::KeyDown(..) if self.s.dialog_open() || self.s.menu_open() => {}
            WindowEvent::KeyDown(code, key) => {
                use crate::shortcuts::{lookup, Action, Ctx};
                let mods = *cx.modifiers();
                // Match the logical key too: the physical code can be
                // unidentified (e.g. remote desktop, injected input).
                let logical_delete = matches!(key, Some(Key::Delete | Key::Backspace)) && !crate::input::command(&mods);
                let action = if logical_delete { Some(Action::Delete) } else { lookup(*code, &mods, Ctx::Arrangement) };
                // Batch 5: a lane's selected time takes Copy, Cut, Paste and
                // Delete (its envelope).
                if let Some(sel) = self.auto.sel.clone() {
                    let done = match action {
                        Some(Action::Copy) | Some(Action::Cut) => {
                            let clip = self.s.arrangement.with_untracked(|a| super::autolanes::copy(a, &sel));
                            AUTO_CLIPBOARD.with(|c| *c.borrow_mut() = Some((sel.t1 - sel.t0, clip)));
                            if action == Some(Action::Cut) {
                                self.s.arrangement.update(|a| {
                                    a.automation.edit(&sel.key).delete_range(sel.t0, sel.t1);
                                    a.automation.prune();
                                });
                                cx.emit(crate::AppEvent::Commit);
                            }
                            true
                        }
                        Some(Action::Paste) => {
                            if let Some((len, clip)) = AUTO_CLIPBOARD.with(|c| c.borrow().clone()) {
                                self.s.arrangement.update(|a| a.automation.edit(&sel.key).paste(sel.t0, len, &clip));
                                self.auto.sel = Some(super::autolanes::LaneSel { t1: sel.t0 + len, ..sel.clone() });
                                cx.emit(crate::AppEvent::Commit);
                            }
                            true
                        }
                        Some(Action::Delete) => {
                            self.s.arrangement.update(|a| {
                                a.automation.edit(&sel.key).delete_range(sel.t0, sel.t1);
                                a.automation.prune();
                            });
                            cx.emit(crate::AppEvent::Commit);
                            true
                        }
                        _ => false,
                    };
                    if done {
                        cx.needs_redraw();
                        meta.consume();
                        return;
                    }
                }
                // Esc and the app-wide keys bubble up to the app (F-30).
                match action {
                    Some(Action::Delete) => {
                        // The time selection's contents or the clips (A11).
                        cx.emit(crate::AppEvent::Run(Action::Delete));
                        meta.consume();
                    }
                    Some(Action::OpenClip) => {
                        let one = self.s.arrangement.with_untracked(|a| {
                            (a.selection.len() == 1).then(|| a.selection[0])
                        });
                        if let Some(id) = one {
                            cx.emit(crate::AppEvent::OpenPiano(id));
                            meta.consume();
                        }
                    }
                    Some(Action::SelectAll) => {
                        self.s.arrangement.update(|a| a.selection = a.clips.iter().map(|c| c.id).collect());
                        meta.consume();
                    }
                    _ => {}
                }
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Arrangement);
        crate::perf::log_gl_info_once();
        let b = cx.bounds();
        let s = cx.scale_factor();
        let rect: vg::Rect = b.into();
        ARRANGEMENT_AT.with(|a| a.set(Some((rect.left, rect.right, s))));
        super::browser::register_lanes_area(rect.left, rect.top, rect.right, rect.bottom);
        super::browser::register_track_count(self.s.arrangement.with_untracked(|a| a.lanes.len()));

        let dt = gfx::frame_dt(&self.last_draw);

        let playhead = self.s.transport.with_untracked(|t| t.playhead_ticks);
        let playing = self.s.transport.with_untracked(|t| t.playing);
        let hover = self.hover.map(|h| h.0);
        let dragging = self.drag.as_ref().filter(|d| d.moved);

        canvas.save();
        canvas.clip_rect(rect, None, None);

        self.s.arrangement.with_untracked(|a| {
            let view = a.view;
            let x_of = |t: f64| rect.left + view.tick_to_x(t) as f32 * s;
            // Lanes scroll vertically when they don't all fit; rows have
            // their own heights (polish 2 §4).
            let lanes_top = (rect.top - self.s.lane_scroll.get_untracked() * s).round();
            let lanes_bottom = lanes_top + a.lanes_height() * s;
            let row_y = |i: usize| lanes_top + a.lane_top(i) * s;
            let row_h = |i: usize| a.lanes[i].pitch() * s;
            let loop_end = self.s.transport.with_untracked(|t| t.loop_end_ticks);

            // Animation targets; a clip is "live" (drawn every frame on top of
            // the retained layer) while hovered, dragged or easing.
            let mut anim = self.anim.borrow_mut();
            let mut any_animating = false;
            anim.retain(|id, _| a.clips.iter().any(|c| c.id == *id));

            let px_per_tick = view.px_per_tick as f32 * s;
            let checked = self.s.checked.get_untracked();
            // The Studio side shows no marks at all (spec §2, SN4 job 2).
            let marks = super::chrome::marks_shown(&self.s);
            let marked_clips = if marks { checked.marked_clips() } else { &[] };
            let nes = self.s.nes.get_untracked();
            // The settled clips' (id, revision): what their notes are, for
            // the retained layer's key below.
            let mut settled: Vec<(u32, u64)> = Vec::with_capacity(a.clips.len());
            let paints: Vec<(bool, ClipPaint)> = a
                .clips
                .iter()
                .filter_map(|c| {
                    let x0 = x_of(c.start_ticks as f64);
                    let x1 = x_of(c.end_ticks() as f64);
                    let st = anim.entry(c.id).or_default();
                    let is_dragged =
                        dragging.is_some_and(|d| d.origins.iter().any(|o| o.id == c.id));
                    let target = ClipAnim {
                        hover: if hover == Some(c.id) && self.drag.is_none() {
                            1.0
                        } else {
                            0.0
                        },
                        selected: if a.is_selected(c.id) { 1.0 } else { 0.0 },
                        drag: if is_dragged { 1.0 } else { 0.0 },
                    };
                    let easing = st.step(target, dt);
                    any_animating |= easing;
                    let live = easing || st.hover > 0.0 || st.drag > 0.0;
                    if x1 < rect.left - 20.0 * s || x0 > rect.right + 20.0 * s {
                        return None;
                    }
                    let (y, lane_h) = (row_y(c.lane) + CLIP_V_INSET * s, row_h(c.lane));
                    // Snap edges to device pixels for crisp borders. A clip
                    // starts on its grid line and ends 1 px short, so abutting
                    // clips show a 1 px gap (the owner's call over the
                    // mockup's 2 px inset on both ends, DP-D23).
                    let r = vg::Rect::from_ltrb(
                        x0.round(),
                        y.round(),
                        (x1.round() - gfx::hairline(s)).max(x0.round() + s),
                        (y + lane_h - gfx::hairline(s) - 2.0 * CLIP_V_INSET * s).round(),
                    );
                    // Lift dragged clips by a pixel as they "float".
                    let r = r.with_offset((0.0, -st.drag * 1.5 * s));
                    if !live {
                        settled.push((c.id, c.rev.0));
                    }
                    Some((
                        live,
                        ClipPaint {
                            rect: r,
                            color: c.color.unwrap_or(a.lanes[c.lane].color),
                            name: &c.name,
                            inst: c
                                .instrument
                                .filter(|id| *id != a.instruments.lane_id(c.lane))
                                .and_then(|id| a.instruments.get(id))
                                .map(|i| i.name.as_str()),
                            notes: &c.notes,
                            len_ticks: c.len_ticks,
                            anim: *st,
                            px_per_tick,
                            visible: (rect.left, rect.right),
                            scale: s,
                            marked: marked_clips.binary_search(&c.id).is_ok(),
                            fixed: crate::parts::is_fixed_clip(a, c.id),
                            faint: nes.faint(c.id),
                        },
                    ))
                })
                .collect();
            drop(anim);
            self.animating.set(any_animating);

            // Retained layer: re-render only when what it shows changes.
            let key = {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for v in [rect.left, rect.top, rect.width(), rect.height(), s] {
                    v.to_bits().hash(&mut h);
                }
                view.px_per_tick.to_bits().hash(&mut h);
                view.scroll_ticks.to_bits().hash(&mut h);
                a.grid().ticks.hash(&mut h);
                (a.grid_is_bars(), crate::snap::meter_key(&a.meter)).hash(&mut h);
                lanes_top.to_bits().hash(&mut h);
                loop_end.to_bits().hash(&mut h);
                self.s.transport.with_untracked(|t| t.loop_start_ticks).to_bits().hash(&mut h);
                self.s.loop_on.get_untracked().hash(&mut h);
                // A clip's notes by its revision, which every edit stamps
                // fresh (`state::Rev`), not note by note: hashing every note
                // here was most of this view's time a frame on stress64
                // (32,768 notes), and its speed moved with unrelated code
                // (SN4's faint notes: +50 µs a frame on Windows; SP1). Which
                // notes are faint follows from the NES side's marks and the
                // clip ids (both hashed here).
                settled.hash(&mut h);
                nes.hash_faint(&mut h);
                for (live, p) in &paints {
                    if !live {
                        for v in [
                            p.rect.left,
                            p.rect.top,
                            p.rect.right,
                            p.rect.bottom,
                            p.anim.selected,
                        ] {
                            v.to_bits().hash(&mut h);
                        }
                        for v in [p.color.r, p.color.g, p.color.b] {
                            v.to_bits().hash(&mut h);
                        }
                        p.name.hash(&mut h);
                        p.marked.hash(&mut h);
                        p.fixed.hash(&mut h);
                        p.inst.hash(&mut h);
                        p.len_ticks.hash(&mut h);
                    }
                }
                h.finish()
            };
            let mut layer = self.layer.borrow_mut();
            if layer.image.is_none() || layer.key != key {
                layer.image = None;
                // Room to grow by a few hundred px (a header-width drag or a
                // window resize changes the width every frame): keep the
                // surface while it fits, so it isn't reallocated per frame.
                let (w, h) = (rect.width().ceil() as i32, rect.height().ceil() as i32);
                let reuse = layer
                    .surface
                    .as_ref()
                    .is_some_and(|sf| sf.width() >= w && sf.height() >= h && sf.width() <= w + 2 * LAYER_SLACK && sf.height() <= h + 2 * LAYER_SLACK);
                let (w, h) = (w + LAYER_SLACK, h + LAYER_SLACK);
                if !reuse {
                    layer.surface =
                        canvas.new_surface(&vg::ImageInfo::new_n32_premul((w, h), None), None);
                }
                if let Some(surface) = layer.surface.as_mut() {
                    let lc = surface.canvas();
                    lc.clear(vg::Color::TRANSPARENT);
                    lc.save();
                    lc.translate((-rect.left, -rect.top));
                    self.draw_background(lc, a, rect, s, lanes_bottom, loop_end);
                    for (_, p) in paints.iter().filter(|(live, _)| !live) {
                        clip::draw_clip_shadow(lc, p);
                    }
                    for (_, p) in paints.iter().filter(|(live, _)| !live) {
                        clip::draw_clip_body(lc, p);
                    }
                    lc.restore();
                    layer.image = Some(surface.image_snapshot());
                    layer.key = key;
                }
            }
            match layer.image.as_ref() {
                Some(img) => {
                    canvas.draw_image(img, (rect.left, rect.top), None);
                }
                None => self.draw_background(canvas, a, rect, s, lanes_bottom, loop_end),
            }
            drop(layer);

            // Ghost outlines at original positions while dragging.
            if let Some(d) = dragging {
                for o in &d.origins {
                    let x0 = x_of(o.start as f64);
                    let x1 = x_of((o.start + o.len) as f64);
                    let (y, lane_h) = (row_y(o.lane) + CLIP_V_INSET * s, row_h(o.lane));
                    let r = vg::Rect::from_ltrb(
                        x0.round(),
                        y.round(),
                        x1.round(),
                        (y + lane_h - gfx::hairline(s) - 2.0 * CLIP_V_INSET * s).round(),
                    );
                    let col = a.clip(o.id).and_then(|c| c.color).unwrap_or(a.lanes[o.lane].color);
                    clip::draw_ghost(canvas, r, col, s);
                }
            }

            // Live clips on top: hovered/easing first, then dragged ("floating")
            // ones so their raised shadow falls over neighbours.
            let is_floating = |p: &ClipPaint| p.anim.drag > 0.01;
            for (_, p) in paints.iter().filter(|(live, p)| *live && !is_floating(p)) {
                clip::draw_clip_shadow(canvas, p);
                clip::draw_clip_body(canvas, p);
            }
            for (_, p) in paints.iter().filter(|(live, p)| *live && is_floating(p)) {
                clip::draw_clip_shadow(canvas, p);
                clip::draw_clip_body(canvas, p);
            }

            // The NES side's amber tags (spec §2, SN4 job 2), over the clips.
            for t in &nes.tags {
                if let Some(r) = tag_rect(a, t) {
                    let r = vg::Rect::from_xywh(rect.left + r.0 * s, lanes_top + r.1 * s, r.2 * s, r.3 * s);
                    if r.right >= rect.left && r.left <= rect.right && r.bottom >= rect.top && r.top <= rect.bottom {
                        draw_tag(canvas, r, &t.text, s);
                    }
                }
            }

            // Snap guide while dragging/resizing.
            if let Some(d) = dragging {
                if let Some(c) = a.clip(d.anchor) {
                    let t = match d.mode {
                        DragMode::ResizeRight => c.end_ticks(),
                        _ => c.start_ticks,
                    };
                    let gx = x_of(t as f64).round();
                    canvas.draw_rect(
                        vg::Rect::from_xywh(gx, rect.top, s, lanes_bottom - rect.top),
                        &gfx::fill(NEUTRAL_HI.with_alpha(0.6)),
                    );
                    let f = gfx::font(Face::MonoMedium, 10.0 * s);
                    let label = crate::state::Transport::position_string(t as f64);
                    let w = gfx::text_width(&f, &label) + 12.0 * s;
                    let pill = vg::Rect::from_xywh(gx + 4.0 * s, rect.top + 4.0 * s, w, 16.0 * s);
                    let rr = gfx::rrect(pill, 8.0 * s);
                    gfx::drop_shadow(canvas, &rr, 0.0, 2.0 * s, 6.0 * s, 0.0, Rgba::black(0.4));
                    canvas.draw_rrect(rr, &gfx::vgrad(pill, NEUTRAL_HI.lighten(0.05), NEUTRAL_HI.darken(0.15)));
                    gfx::top_sheen(canvas, &rr, s, NEUTRAL_HI, Rgba::white(0.8));
                    gfx::draw_text(
                        canvas,
                        &label,
                        pill.left + 6.0 * s,
                        gfx::baseline_for_center(&f, pill.center_y()).round(),
                        &f,
                        Rgba::hex(0x0A0A0A),
                    );
                }
            }

            // Batch 5: the automation lanes over their bands (Automation Mode).
            if a.auto_mode {
                let lanes = super::autolanes::lanes(a);
                let bpm = self.s.transport.with_untracked(|t| t.bpm);
                super::autolanes::draw(canvas, a, (self.s.master_db.get_untracked(), bpm), &lanes, rect, lanes_top, s, &self.auto);
            }

            // Playhead: 1 px #E6E6E6 at 85% (neutral; the display shows the state).
            let px = x_of(playhead).round();
            if px >= rect.left && px <= rect.right {
                canvas.draw_rect(
                    vg::Rect::from_xywh(px, rect.top, gfx::hairline(s), lanes_bottom - rect.top),
                    &gfx::fill(NEUTRAL_HI.with_alpha(0.85)),
                );
            }

            // The insert marker while playing (stopped, the playhead sits on it).
            if playing {
                let ix = x_of(a.insert.0 as f64).round();
                if ix >= rect.left && ix <= rect.right {
                    let lane = a.insert.1.min(a.lanes.len() - 1);
                    canvas.draw_rect(vg::Rect::from_xywh(ix, row_y(lane), s, row_h(lane)), &gfx::fill(TEXT_HI.with_alpha(0.7)));
                }
            }

            // Getting started (A22, F-14): until the first clip exists, or
            // when Help > Getting Started asks for it.
            if a.clips.is_empty() || self.s.guide.get_untracked() {
                draw_guide(canvas, rect, lanes_bottom, s, !a.clips.is_empty());
            }

            // Time selection: an accent wash over the selected lanes and range.
            if let Some(ts) = self.s.time_sel.get_untracked() {
                let sel = vg::Rect::from_ltrb(
                    x_of(ts.start as f64).round(),
                    row_y(ts.lane0.min(a.lanes.len())).round(),
                    x_of(ts.end as f64).round(),
                    row_y((ts.lane1 + 1).min(a.lanes.len())).round(),
                );
                canvas.draw_rect(sel, &gfx::fill(Rgba::white(0.045)));
                let edge = gfx::fill(Rgba::white(0.14));
                let hl = gfx::hairline(s);
                canvas.draw_rect(vg::Rect::from_xywh(sel.left, sel.top, hl, sel.height()), &edge);
                canvas.draw_rect(vg::Rect::from_xywh(sel.right - hl, sel.top, hl, sel.height()), &edge);
            }

            // Scrollbars: time along the bottom, lanes along the right while
            // they overflow. Thin pills that brighten on hover and drag.
            let (hb, vb) = self.bars(a, rect.width() / s, rect.height() / s);
            for bar in std::iter::once(hb).chain(vb) {
                let (track, thumb) = match bar.axis {
                    Axis::H => (
                        vg::Rect::from_xywh(bar.track_start, bar.cross, bar.track_len, BAR_THICK),
                        vg::Rect::from_xywh(bar.thumb_start, bar.cross, bar.thumb_len, BAR_THICK),
                    ),
                    Axis::V => (
                        vg::Rect::from_xywh(bar.cross, bar.track_start, BAR_THICK, bar.track_len),
                        vg::Rect::from_xywh(bar.cross, bar.thumb_start, BAR_THICK, bar.thumb_len),
                    ),
                };
                let to_px = |r: vg::Rect| {
                    gfx::snap(vg::Rect::from_xywh(
                        rect.left + r.left * s,
                        rect.top + r.top * s,
                        r.width() * s,
                        r.height() * s,
                    ))
                };
                let active = self.sb_drag.is_some_and(|d| d.axis == bar.axis);
                let hot = self.sb_hover == Some(bar.axis);
                draw_scroll_bar(canvas, to_px(track), to_px(thumb), s, active, hot);
            }
        });

        // Dragging a preset from the browser: dim lanes it can't play on,
        // tint the one it would land on.
        if self.s.drag_preset.with_untracked(|d| d.is_some()) {
            for lane in 0..self.s.arrangement.with_untracked(|a| a.lanes.len()) {
                let (Some((fits, target)), Some((y0, y1))) =
                    (super::browser::drag_state(&self.s, lane), super::browser::lane_span(lane))
                else {
                    continue;
                };
                let band = vg::Rect::from_ltrb(rect.left, y0.max(rect.top), rect.right, y1.min(rect.bottom));
                if band.height() <= 0.0 {
                    continue;
                }
                if !fits {
                    canvas.draw_rect(band, &gfx::fill(Rgba::black(0.55)));
                } else if target {
                    canvas.draw_rect(band, &gfx::fill(NEUTRAL_HI.with_alpha(0.06)));
                }
            }
            // Over a clip: the preset becomes that clip's own instrument.
            if let Some(id) = self.s.drag_preset.get_untracked().and_then(|d| d.clip) {
                self.s.arrangement.with_untracked(|a| {
                    let (Some(c), Some((y0, y1))) = (a.clip(id), a.clip(id).and_then(|c| super::browser::lane_span(c.lane))) else { return };
                    let x0 = rect.left + a.view.tick_to_x(c.start_ticks as f64) as f32 * s;
                    let x1 = rect.left + a.view.tick_to_x(c.end_ticks() as f64) as f32 * s;
                    let r = vg::Rect::from_ltrb(x0.max(rect.left), y0 + CLIP_V_INSET * s, x1.min(rect.right), y1 - CLIP_V_INSET * s);
                    let rr = gfx::rrect(r, RADIUS_CLIP * s);
                    canvas.draw_rrect(rr, &gfx::fill(NEUTRAL_HI.with_alpha(0.12)));
                    gfx::ring(canvas, &rr, 2.0 * s, &gfx::fill(NEUTRAL_HI));
                });
            }
        }

        // A .mid dragged over the window (Batch 4b §6): one ghost per part
        // where the drop would put it, with its name and note count, and a
        // warning on a part the profile can't play.
        if let Some(d) = self.s.midi_drag.get_untracked() {
            let lanes_top = (rect.top - self.s.lane_scroll.get_untracked() * s).round();
            self.s.arrangement.with_untracked(|a| draw_midi_ghosts(canvas, a, &d, rect, lanes_top, s));
        }

        // (No shade under the ruler: Option D has one hairline, no stacked edges.)
        canvas.restore();
    }
}

/// The MIDI drop preview's text: Inter 600 11 in the clip header's place.
const GHOST_NAME_PX: f32 = 11.0;
const GHOST_INK: Rgba = Rgba::hex(0xE6E6E6);

fn draw_midi_ghosts(canvas: &Canvas, a: &crate::state::Arrangement, d: &crate::midi_drop::DragView, rect: vg::Rect, lanes_top: f32, s: f32) {
    use crate::midi_tracks::Target;
    let (target, at) = crate::midi_drop::target_at(a, d.pos);
    let row = crate::state::ROW_H_DEFAULT + crate::state::ROW_HAIRLINE;
    // The ghost rows (logical y from the first row's top, height).
    let rows: Vec<(f32, f32)> = (0..d.ghosts.len())
        .map(|k| match target {
            Target::Onto(i) if k == 0 => (a.lane_top(i), a.lanes[i].pitch()),
            Target::Onto(i) => (a.lane_top(i) + a.lanes[i].pitch() + (k - 1) as f32 * row, row),
            Target::End => (a.lanes_height() + k as f32 * row, row),
        })
        .collect();
    let f = gfx::font(Face::SemiBold, GHOST_NAME_PX * s);
    let x_of = |t: f64| rect.left + a.view.tick_to_x(t) as f32 * s;
    for (g, (y, h)) in d.ghosts.iter().zip(rows) {
        let x0 = x_of((at + g.first) as f64).round();
        let x1 = x_of((at + g.first + g.len) as f64).round();
        let r = vg::Rect::from_ltrb(x0, (lanes_top + (y + 2.0) * s).round(), x1.max(x0 + 24.0 * s), (lanes_top + (y + h - 2.0 - crate::state::ROW_HAIRLINE) * s).round());
        if r.bottom < rect.top || r.top > rect.bottom {
            continue;
        }
        // Neutral (not lime): a dashed outline over a faint wash.
        super::clip::draw_ghost(canvas, r, GHOST_INK, s);
        let label = format!("{}  ·  {} notes", g.name, g.count);
        let base = gfx::css_baseline(&f, r.top, crate::theme::tokens::CLIP_HEADER_HEIGHT * s).round();
        let tx = (r.left + 8.0 * s).round();
        gfx::draw_text_clipped(canvas, &label, tx, base, r.width() - 16.0 * s, &f, GHOST_INK);
        if !g.warn.is_empty() {
            // The amber warning (the status bar's, not lime): while dragging.
            let wtext = format!("Doesn't fit the target: {}", g.warn);
            let wb = (base + 16.0 * s).round();
            gfx::draw_text_clipped(canvas, &wtext, tx, wb, r.width() - 16.0 * s, &f, super::chrome::WARN_INK);
        }
    }
}

/// An amber tag (spec §2, screen 3): 20 px tall, 8 px padding, the amber
/// mark, then Inter 600 11 in amber on `#1A1408`, a 1 px amber border,
/// radius 4.
const TAG_H: f32 = 20.0;
const TAG_PAD: f32 = 8.0;
const TAG_GAP: f32 = 4.0;
const TAG_PX: f32 = 11.0;
const TAG_BG: Rgba = Rgba::hex(0x1A1408);

/// A tag's box (x, y, w, h), logical px: x from the lanes' left, y from the
/// first row's top. It sits on its clip where its chord starts, 4 px above
/// the clip's bottom; `None` when the clip is too short for it under its
/// header (a compact row: the badge's ring still marks the part).
pub fn tag_rect(a: &state::Arrangement, t: &crate::nes_marks::Tag) -> Option<(f32, f32, f32, f32)> {
    let c = a.clip(t.clip)?;
    let lane = a.lanes.get(c.lane)?;
    let top = a.lane_top(c.lane) + CLIP_V_INSET;
    let bottom = a.lane_top(c.lane) + lane.pitch() - CLIP_V_INSET - 1.0;
    let y = (bottom - 4.0 - TAG_H).floor();
    if y < top + CLIP_HEADER_HEIGHT + 4.0 {
        return None;
    }
    let left = a.view.tick_to_x(c.start_ticks as f64) as f32 + 4.0;
    let x = (a.view.tick_to_x(t.at as f64) as f32).max(left).round();
    let w = (TAG_PAD + super::chrome::WARN_W + TAG_GAP + gfx::text_width(&gfx::font(Face::SemiBold, TAG_PX), &t.text) + TAG_PAD).ceil();
    Some((x, y, w, TAG_H))
}

fn draw_tag(canvas: &Canvas, r: vg::Rect, text: &str, s: f32) {
    let r = gfx::snap(r);
    let rr = gfx::rrect(r, RADIUS_KEY * s);
    canvas.draw_rrect(rr, &gfx::fill(TAG_BG));
    gfx::ring(canvas, &rr, gfx::hairline(s), &gfx::fill(super::chrome::WARN_INK));
    let mx = r.left + TAG_PAD * s;
    super::chrome::draw_warn_mark(canvas, (mx.round(), (r.center_y() - super::chrome::WARN_H * 0.5 * s).round()), s);
    let f = gfx::font(Face::SemiBold, TAG_PX * s);
    let tx = (mx + (super::chrome::WARN_W + TAG_GAP) * s).round();
    gfx::draw_text(canvas, text, tx, gfx::css_baseline(&f, r.top, r.height()).round(), &f, super::chrome::WARN_INK);
}

/// Where the getting-started card goes (logical or device px alike: all in
/// one unit): centred across the lane area `(left, top, right, bottom)`, in
/// the empty space under the lanes (`lanes_bottom`), so it never covers the
/// lanes it asks you to double-click (MS6, F14). With too little room under
/// them it sits on the area's bottom edge, over as little of them as it can.
/// Returns (x, y).
pub fn guide_pos((left, top, right, bottom): (f32, f32, f32, f32), lanes_bottom: f32, (w, h): (f32, f32), gap: f32) -> (f32, f32) {
    let x = (left + right) * 0.5 - w * 0.5;
    let below = lanes_bottom.max(top) + gap;
    let y = if below + h + gap <= bottom { below } else { (bottom - gap - h).max(top) };
    (x, y)
}

/// The getting-started card (A22, F-14) under the lanes ([`guide_pos`]).
/// `dismiss`: it was opened from the Help menu and closes on a click.
fn draw_guide(canvas: &Canvas, rect: vg::Rect, lanes_bottom: f32, s: f32, dismiss: bool) {
    use crate::shortcuts::{label, Action};
    let lines: [String; 5] = [
        "Double-click an empty lane to make a clip; double-click the clip to write notes.".into(),
        "Drag a preset from the browser onto a track to give it a sound.".into(),
        "Drop a MIDI file on the window to start from it (File > New from MIDI File).".into(),
        format!("Space plays from the insert marker · {} to undo.", label(Action::Undo)),
        "Help > Keyboard Shortcuts lists every key.".into(),
    ];
    let w = GUIDE_W * s;
    let h = (GUIDE_PAD * 2.0 + GUIDE_TITLE_H + lines.len() as f32 * GUIDE_LINE_H + if dismiss { GUIDE_LINE_H } else { 0.0 }) * s;
    let (x, y) = guide_pos((rect.left, rect.top, rect.right, rect.bottom), lanes_bottom, (w, h), GUIDE_GAP * s);
    let card = gfx::snap(vg::Rect::from_xywh(x, y, w, h));
    let rr = gfx::rrect(card, RADIUS_BOX * s);
    gfx::drop_shadow(canvas, &rr, 0.0, 6.0 * s, 18.0 * s, 0.0, Rgba::black(0.55));
    canvas.draw_rrect(rr, &gfx::vgrad(card, BAND_TOP, BAND_BOTTOM));
    gfx::ring_vgrad(canvas, &rr, gfx::hairline(s), STROKE, Rgba::black(0.5));
    let ft = gfx::font(Face::SemiBold, GUIDE_TITLE_PX * s);
    let f = gfx::font(Face::Medium, GUIDE_TEXT_PX * s);
    let x = card.left + GUIDE_PAD * s;
    let mut y = card.top + GUIDE_PAD * s;
    gfx::draw_text(canvas, "GETTING STARTED", x.round(), (y + GUIDE_TITLE_PX * s).round(), &ft, NEUTRAL_HI);
    y += GUIDE_TITLE_H * s;
    for l in &lines {
        gfx::draw_text_clipped(canvas, l, x.round(), (y + GUIDE_TEXT_PX * s).round(), w - 2.0 * GUIDE_PAD * s, &f, TEXT_HI);
        y += GUIDE_LINE_H * s;
    }
    if dismiss {
        gfx::draw_text(canvas, "Click anywhere or press Esc to close.", x.round(), (y + GUIDE_TEXT_PX * s).round(), &f, TEXT_MID);
    }
}

/// Guide card geometry (logical px).
const GUIDE_W: f32 = 600.0;
const GUIDE_PAD: f32 = 20.0;
const GUIDE_TITLE_H: f32 = 28.0;
const GUIDE_TITLE_PX: f32 = 13.0;
const GUIDE_LINE_H: f32 = 24.0;
const GUIDE_TEXT_PX: f32 = 13.0;
/// The space between the lanes and the card, and under the card.
const GUIDE_GAP: f32 = 24.0;

/// Lane scroll per wheel notch (logical px).
pub const LANE_SCROLL_PER_NOTCH: f32 = 60.0;

/// Time scroll per wheel notch over the arrangement (logical px).
const SCROLL_PX_PER_NOTCH: f64 = 60.0;

/// The wheel over the arrangement: the lanes, and as over them (AR-13) the
/// ruler, the Overview and the Main row. Ctrl / Cmd + wheel zooms around `x`
/// (the pointer, in lane px); otherwise the wheel scrolls in time, or the
/// tracks when `rows` and they overflow (Shift: in time anyway). A scroll by
/// hand pauses Follow until playback starts or stops (AR-65, as Live does).
pub fn wheel(cx: &mut EventContext, s: &Signals, x: f64, d: crate::input::Scroll, rows: bool) {
    let zoom = crate::input::zoom_wheel(cx.modifiers());
    let overflow = s.lane_scroll_max.get_untracked() > 0.0;
    let (sx, sy) = d.lines;
    if rows && overflow && !zoom && !cx.modifiers().shift() && sy != 0.0 {
        // A notch moves the tracks 60 px; a swipe as far as the fingers.
        cx.emit(crate::AppEvent::ScrollLanes(-d.content((0.0, LANE_SCROLL_PER_NOTCH)).1));
        // A diagonal swipe moves time too (AR-07).
        if sx != 0.0 {
            s.arrangement.update(|a| scroll_view(&mut a.view, x, d.across(), false));
            crate::pause_follow(s, crate::FollowWhy::Scroll);
        }
        return;
    }
    if sx == 0.0 && sy == 0.0 {
        return;
    }
    s.arrangement.update(|a| scroll_view(&mut a.view, x, d, zoom));
    crate::pause_follow(s, if zoom { crate::FollowWhy::Zoom } else { crate::FollowWhy::Scroll });
}

/// What one wheel or swipe event does to the arrangement's view (see
/// `wheel`): zoom by its lines, or scroll in time, a notch 60 px and a swipe
/// as far as the fingers (1:1).
pub fn scroll_view(view: &mut state::Viewport, x: f64, d: crate::input::Scroll, zoom: bool) {
    if zoom {
        view.zoom_at(x, 1.15f64.powf(d.lines.1 as f64));
    } else {
        // Vertical wheel scrolls horizontally: all lanes fit on screen.
        // A sideways wheel or swipe arrives with winit's sign (positive:
        // left), the same as the piano roll's (BA1), so both deltas are
        // negated: right / down moves later.
        let px = match d.px {
            Some((px, py)) => -(px as f64 + py as f64),
            None => -(d.lines.0 as f64 + d.lines.1 as f64) * SCROLL_PX_PER_NOTCH,
        };
        view.scroll_ticks = (view.scroll_ticks + view.px_to_ticks(px)).max(0.0);
    }
}

// ───────────────────────────── Track headers ─────────────────────────────

/// The header column's surface: `#0A0A0A` behind the rows (its 1 px
/// `#1E1E1E` divider on the lanes' side is the `.col-divider` view beside it).
pub struct HeaderColumn {
    s: Signals,
}

impl View for HeaderColumn {
    fn element(&self) -> Option<&'static str> {
        Some("track-column")
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let s = cx.scale_factor();
        let _ = (s, &self.s);
        let r = gfx::snap(cx.bounds().into());
        canvas.draw_rect(r, &gfx::fill(BG_0));
    }
}

/// The cell beside the ruler: "PARTS" (Inter 600 11, tracking .08em,
/// #808080, 16 px in) on the ruler's #0F0F0F, over its one #1E1E1E hairline.
pub struct TracksCell {
    s: Signals,
}

/// A header-column cell's surface: the band colour and the one hairline
/// under it.
fn band_cell(canvas: &Canvas, r: vg::Rect, s: f32, _l: &super::header_layout::HeaderLayout) {
    let hl = gfx::hairline(s);
    canvas.draw_rect(r, &gfx::fill(RULER_BG));
    canvas.draw_rect(vg::Rect::from_ltrb(r.left, r.bottom - hl, r.right, r.bottom), &gfx::fill(LINE_SOFT));
}

/// The cells' label: 16 px in from the header's left edge, wherever the
/// headers are (text is always left-aligned, §5.3); a right-side column
/// starts after its 1 px divider.
const CELL_LABEL_X: f32 = 16.0;

/// The cell's label (Studio | NES spec §7.1: today's TRACKS).
pub const PARTS_CELL: &str = "PARTS";

impl View for TracksCell {
    fn element(&self) -> Option<&'static str> {
        Some("tracks-cell")
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        band_cell(canvas, r, s, &self.s.header.get_untracked());
        let f = gfx::font(Face::SemiBold, 11.0 * s);
        let base = super::ruler::label_base(r.top, r.height(), s);
        let off = self.s.header.get_untracked().row_off();
        gfx::draw_text_tracked(canvas, PARTS_CELL, (r.left + (CELL_LABEL_X - off) * s).round(), base, &f, 0.08 * 11.0 * s, TEXT_LO);
        // SN10 (Studio | NES spec §7.2): the voice counts moved to the
        // cell's hover help, in words; what's over shows on the NES side's
        // banner, never in red here.
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, _| {
            if let WindowEvent::MouseMove(..) = we {
                let chip = self.s.target.get_untracked();
                let b = self.s.arrangement.with_untracked(|a| crate::tracks::budget(a, chip));
                let help = if b.rows.is_empty() {
                    "Parts · just music: every part plays in Studio, with no limits".to_string()
                } else {
                    crate::help_words::part_budget(chip.label(), &b.part_text(), b.over())
                };
                cx.emit(crate::AppEvent::HoverHelp(help));
            }
        });
    }
}

/// A budget type over its channels (Batch 4a §5.4): the record colour, made
/// light enough to read as text (≥ 4.5:1 on the band).
pub const BUDGET_OVER: Rgba = Rgba::hex(0xF07075);

/// The Overview's label cell (polish 2 §7.3): "OVERVIEW" in the TRACKS
/// style and the song's length ("24 BARS", Inter 600 10, #808080) at the
/// right, 16 px in.
pub struct OverviewCell {
    s: Signals,
}

impl View for OverviewCell {
    fn element(&self) -> Option<&'static str> {
        Some("overview-cell")
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        band_cell(canvas, r, s, &self.s.header.get_untracked());
        let base = super::overview::label_base(r.top, r.height(), s);
        let f = gfx::font(Face::SemiBold, 11.0 * s);
        let off = self.s.header.get_untracked().row_off();
        gfx::draw_text_tracked(canvas, "OVERVIEW", (r.left + (CELL_LABEL_X - off) * s).round(), base, &f, 0.08 * 11.0 * s, TEXT_LO);
        let bars = super::overview::song_bars(&self.s);
        let text = format!("{bars} BAR{}", if bars == 1 { "" } else { "S" });
        let f2 = gfx::font(Face::SemiBold, 10.0 * s);
        // The board: letter-spacing .1em.
        let tr = 0.1 * 10.0 * s;
        let w = gfx::tracked_width(&text, &f2, tr);
        gfx::draw_text_tracked(canvas, &text, (r.right - CELL_LABEL_X * s - w).round(), base, &f2, tr, TEXT_LO);
    }
}

/// The boundary between the headers and the lanes (polish 2 §5.1): drag it
/// to make the headers 380 … 600 px wide; extra width goes to the name.
/// Saved per user when the drag ends.
pub struct HeaderEdge {
    s: Signals,
    drag: Option<(f32, f32)>,
}

/// The edge's grab band inside the column (logical px).
pub const HEADER_EDGE_GRAB: f32 = 4.0;

impl View for HeaderEdge {
    fn element(&self) -> Option<&'static str> {
        Some("header-edge")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                let x = cx.mouse().cursor_x / cx.scale_factor();
                self.drag = Some((x, self.s.header.get_untracked().w));
                cx.capture();
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) => {
                if let Some((x0, w0)) = self.drag {
                    let x = cx.mouse().cursor_x / cx.scale_factor();
                    let right = self.s.header.get_untracked().right;
                    let w = super::header_layout::clamp_width(if right { w0 - (x - x0) } else { w0 + (x - x0) });
                    self.s.header.update(|l| l.w = w);
                }
                cx.emit(crate::AppEvent::HoverHelp("Track headers: drag to make them wider or narrower (380 to 600 px)".into()));
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.drag.is_some() => {
                self.drag = None;
                cx.release();
                let w = self.s.header.get_untracked().w;
                cx.emit(crate::AppEvent::SetSetting(crate::views::modal::Set::HeaderWidth(w)));
                meta.consume();
            }
            WindowEvent::MouseLeave => cx.emit(crate::AppEvent::HoverHelp(String::new())),
            _ => {}
        });
    }
}

/// Builds the track headers: the column (the Overview's label cell when
/// shown, the cell beside the ruler, then one [`TrackRow`] per lane, and the
/// width edge on the lanes' side) and its 1 px divider toward the lanes.
pub fn track_headers(cx: &mut Context, s: Signals, overview: bool) {
    let right = s.header.get_untracked().right;
    if right {
        Element::new(cx).class("col-divider");
    }
    header_column(cx, s, overview);
    if !right {
        Element::new(cx).class("col-divider");
    }
}

fn header_column(cx: &mut Context, s: Signals, overview: bool) -> Handle<'_, HeaderColumn> {
    HeaderColumn { s }
        .build(cx, move |cx| {
            if overview {
                // Redraw only when the song's length changes: a scroll or zoom
                // mustn't add this cell's damage rect (a renderer pass) per frame.
                let bars = Rc::new(Cell::new(0u32));
                let b2 = bars.clone();
                OverviewCell { s }
                    .build(cx, |_| {})
                    .height(Pixels(OVERVIEW_HEIGHT))
                    .bind(s.arrangement, move |mut h| {
                        let n = super::overview::song_bars(&s);
                        if bars.get() != n {
                            bars.set(n);
                            h.needs_redraw();
                        }
                    })
                    .bind(s.transport, move |mut h| {
                        let n = super::overview::song_bars(&s);
                        if b2.get() != n {
                            b2.set(n);
                            h.needs_redraw();
                        }
                    })
                    .bind(s.header, |mut h| h.needs_redraw());
            }
            // The channel budget's compact form (Batch 4a §5.4): redraw when it changes.
            let budget = Memo::new(move |_| {
                let chip = s.target.get();
                s.arrangement.with(|a| crate::tracks::budget(a, chip))
            });
            TracksCell { s }
                .build(cx, |_| {})
                .class("band-cell")
                .bind(s.header, |mut h| h.needs_redraw())
                .bind(budget, |mut h| h.needs_redraw());
            // The rows scroll with the lanes; the viewport clips them.
            super::row_edge::RowsViewport::new(cx, s, |cx| {
                VStack::new(cx, |cx| {
                    // Rebuilt when tracks are added or removed (Batch 4a); a
                    // move or an edit only redraws the rows.
                    // Batch 5: and when Automation Mode turns on or off. The
                    // lane headers exist only in the mode, so outside it the
                    // rows are main's views (each header redraws with the
                    // transport: 64 of them cost +0.6 M cycles a frame; B5-D14).
                    let count = Memo::new(move |_| s.arrangement.with(|a| (a.lanes.len(), a.auto_mode)));
                    Binding::new(cx, count, move |cx| {
                        let (n, auto_mode) = count.get();
                        for i in 0..n {
                            TrackRow::new(cx, s, i).height(Memo::new(move |_| s.arrangement.with(|a| a.lanes.get(i).map_or(state::ROW_H_DEFAULT + state::ROW_HAIRLINE, |l| l.pitch()))).map(|h| Pixels(*h)));
                            if auto_mode {
                                super::autolanes::AutoLaneHeaders::new(cx, s, i)
                                    .height(Memo::new(move |_| s.arrangement.with(|a| a.row_pitch(i) - a.lanes.get(i).map_or(0.0, |l| l.pitch()))).map(|h| Pixels(*h)));
                            }
                        }
                    });
                })
                .height(Auto)
                .position_type(PositionType::Absolute)
                .top(s.lane_scroll.map(|v| Pixels(-*v)));
            })
            .height(Stretch(1.0))
            .overflow(Overflow::Hidden);
            // The Main track (Batch 4a §7): pinned under the rows, never scrolls.
            super::main_track::MainHeader::new(cx, s);
            // Its lanes' headers, as the tracks': only in Automation Mode.
            let main_lanes = Memo::new(move |_| s.arrangement.with(|a| a.main_lane_count()));
            Binding::new(cx, main_lanes, move |cx| {
                let n = main_lanes.get();
                if n > 0 {
                    super::autolanes::AutoLaneHeaders::new(cx, s, usize::MAX).height(Pixels(super::main_track::MAIN_LANE_PITCH * n as f32));
                }
            });
            super::main_track::MainShadow::pinned(cx, s);
            HeaderEdge { s, drag: None }
                .build(cx, |_| {})
                .position_type(PositionType::Absolute)
                .left(s.header.map(|l| Pixels(if l.right { 0.0 } else { l.row_w() - HEADER_EDGE_GRAB })))
                .top(Pixels(0.0))
                .width(Pixels(HEADER_EDGE_GRAB))
                .height(Stretch(1.0))
                .cursor(CursorIcon::EwResize);
        })
        .class("track-column")
        .width(s.header.map(|l| Pixels(l.row_w())))
        .bind(s.header, |mut h| h.needs_redraw())
}

/// AU-04 for a drag of several clips: each clip's automation goes with it,
/// wherever the others land.
#[cfg(test)]
mod carry_tests {
    use super::{carry_moved, Origin};
    use crate::automation::{AutoKey, AutoOwner, Automation, Envelope, Pt};
    use crate::state::{Arrangement, TICKS_PER_BAR};

    const BAR: u32 = TICKS_PER_BAR;

    fn key(a: &Arrangement, lane: usize) -> AutoKey {
        (AutoOwner::Track(a.lanes[lane].id), "track.gain".to_string())
    }

    /// One-bar clips at (track, bar), the n-th one's envelope flat at its
    /// level −(n + 1) dB over its bar; 0 dB everywhere else.
    fn song(at: &[(usize, u32)]) -> (Arrangement, Vec<u32>) {
        let mut a = Arrangement::empty();
        let ids: Vec<u32> = at.iter().map(|&(lane, bar)| a.add_clip(lane, bar * BAR, BAR)).collect();
        for lane in at.iter().map(|c| c.0) {
            let k = key(&a, lane);
            *a.automation.edit(&k) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(16 * BAR, 0.0)]);
        }
        for (n, &(lane, bar)) in at.iter().enumerate() {
            let (k, v) = (key(&a, lane), level(n));
            a.automation.edit(&k).paste(bar * BAR, BAR, &[Pt::new(0, v), Pt::new(BAR, v)]);
        }
        (a, ids)
    }

    fn level(n: usize) -> f32 {
        -(n as f32 + 1.0)
    }

    /// Drags the clips `ids` (in this order) by `bars` and `rows`, and drops.
    fn drag(a: &mut Arrangement, ids: &[u32], bars: i64, rows: usize) {
        let origins: Vec<Origin> = ids
            .iter()
            .map(|id| {
                let c = a.clip(*id).unwrap();
                Origin { id: c.id, lane: c.lane, start: c.start_ticks, len: c.len_ticks, notes: c.notes.clone() }
            })
            .collect();
        for o in &origins {
            let c = a.clip_mut(o.id).unwrap();
            c.start_ticks = (o.start as i64 + bars * BAR as i64) as u32;
            c.lane = o.lane + rows;
        }
        a.resolve_overlaps(ids);
        carry_moved(a, &origins);
    }

    /// The envelope's value in the middle of a bar.
    fn mid(a: &Arrangement, lane: usize, bar: u32) -> Option<f32> {
        a.automation.get(&key(a, lane))?.value_at((bar * BAR + BAR / 2) as f64)
    }

    /// The first clip lands on the second one's old place.
    #[test]
    fn b3_a_clip_landing_on_the_next_keeps_both_envelopes() {
        for (bars, at) in [(1, [(0, 2), (0, 3)]), (-1, [(0, 2), (0, 3)]), (2, [(0, 2), (0, 4)]), (-2, [(0, 2), (0, 4)])] {
            for reversed in [false, true] {
                let (mut a, mut ids) = song(&at);
                if reversed {
                    ids.reverse();
                }
                drag(&mut a, &ids, bars, 0);
                for (n, &(lane, bar)) in at.iter().enumerate() {
                    let to = (bar as i64 + bars) as u32;
                    assert_eq!(mid(&a, lane, to), Some(level(n)), "clip {n}, {bars} bars, reversed {reversed}");
                }
            }
        }
    }

    /// The same between tracks: the first clip lands on the track and time
    /// the second one leaves.
    #[test]
    fn b3_clips_moving_down_the_tracks_keep_their_envelopes() {
        for bars in [0, 1, -1] {
            for reversed in [false, true] {
                // Each clip's target is the next one's old place.
                let at = [(0, 4), (1, (4 + bars) as u32), (2, (4 + 2 * bars) as u32)];
                let (mut a, mut ids) = song(&at);
                if reversed {
                    ids.reverse();
                }
                drag(&mut a, &ids, bars, 1);
                for (n, &(lane, bar)) in at.iter().enumerate() {
                    let to = (bar as i64 + bars) as u32;
                    assert_eq!(mid(&a, lane + 1, to), Some(level(n)), "clip {n}, {bars} bars, reversed {reversed}");
                }
            }
        }
    }

    /// A single clip's carry as it was before B3, written out.
    fn single(a: &mut Automation, from: AutoOwner, to: AutoOwner, start: u32, len: u32, dt: i64) {
        if dt == 0 && from == to {
            return;
        }
        let keys: Vec<AutoKey> = a.envs.keys().filter(|(o, _)| *o == from).cloned().collect();
        for k in keys {
            let clip = a.edit(&k).copy_range(start, start + len);
            a.edit(&k).delete_range(start, start + len);
            a.edit(&(to, k.1.clone())).paste((start as i64 + dt).max(0) as u32, len, &clip);
        }
        a.prune();
    }

    /// A single clip's move is the same as before, point for point.
    #[test]
    fn b3_a_single_clip_moves_as_before() {
        for (bars, rows) in [(0, 0), (1, 0), (-1, 0), (5, 0), (0, 1), (2, 1), (-2, 1)] {
            let (mut a, ids) = song(&[(0, 4), (0, 5), (1, 4)]);
            let k = key(&a, 0);
            a.automation.edit(&k).set_curve(1, 0.5);
            let mut want = a.automation.clone();
            let (from, to) = (key(&a, 0).0, key(&a, rows).0);
            single(&mut want, from, to, 4 * BAR, BAR, bars * BAR as i64);
            drag(&mut a, &ids[..1], bars, rows);
            assert_eq!(a.automation, want, "{bars} bars, {rows} rows");
        }
    }
}

#[cfg(test)]
mod drag_tests {
    use super::{drag_rows, Origin};
    use crate::state::Arrangement;

    /// Eight tracks, the `vrc6` ones on a VRC6 channel (which the NES target
    /// lacks: C-01; they used to be dimmed and refuse clips, F-04).
    fn tracks(vrc6: &[usize]) -> Arrangement {
        let mut a = Arrangement::empty();
        assert_eq!(a.lanes.len(), 8);
        for (i, l) in a.lanes.iter_mut().enumerate() {
            l.channel = vrc6.contains(&i).then_some(chip::driver::LANE_V1);
        }
        a
    }

    /// The tracks that clips on `from` land on when the mouse moves `want` rows.
    fn drag(vrc6: &[usize], from: &[usize], want: i64) -> Vec<usize> {
        let origins: Vec<Origin> = from
            .iter()
            .enumerate()
            .map(|(i, &lane)| Origin { id: i as u32 + 1, lane, start: 0, len: 1, notes: Vec::new() })
            .collect();
        let d = drag_rows(&tracks(vrc6), &origins, want);
        from.iter().map(|&l| (l as i64 + d) as usize).collect()
    }

    /// R53 (manual 6.7): a clip is dragged onto another track, a track on a
    /// channel the target lacks too (it is a studio track then, C-01; nothing
    /// is dimmed for being "not hardware", VISION.md).
    #[test]
    fn a_drag_lands_on_a_track_whose_channel_the_target_lacks() {
        assert_eq!(drag(&[3], &[1], 2), [3]);
        assert_eq!(drag(&[3], &[5], -2), [3]);
        assert_eq!(drag(&[3, 4], &[1, 2], 2), [3, 4]);
    }

    /// The ends of the list hold the drag at the last tracks that fit.
    #[test]
    fn a_drag_stops_at_the_last_track_that_fits() {
        assert_eq!(drag(&[], &[2], 100), [7]);
        assert_eq!(drag(&[], &[2], -100), [0]);
        assert_eq!(drag(&[], &[1, 3], -100), [0, 2]);
        assert_eq!(drag(&[], &[1, 3], 100), [5, 7]);
        assert_eq!(drag(&[5, 6, 7], &[3], 4), [7]);
    }

    /// The specification, over every song of 1 to 6 tracks, every set of
    /// tracks on a channel the target lacks, every set of tracks with a
    /// dragged clip and every distance, past both ends:
    ///  1. the clips move towards the mouse, never further than it went;
    ///  2. if they move, every clip lands on a track;
    ///  3. no distance between theirs and the mouse's would do (so they stay
    ///     only if none would).
    #[test]
    fn every_drag_over_up_to_six_tracks_follows_the_specification() {
        let full = tracks(&[]);
        let (mut cases, mut moved, mut held) = (0u32, 0u32, 0u32);
        for n in 1..=6usize {
            for vrc6 in 0..1u32 << n {
                let mut a = full.clone();
                a.lanes.truncate(n);
                for (i, l) in a.lanes.iter_mut().enumerate() {
                    l.channel = (vrc6 >> i & 1 == 1).then_some(chip::driver::LANE_V1);
                }
                for set in 1..1u32 << n {
                    let from: Vec<usize> = (0..n).filter(|i| set >> i & 1 == 1).collect();
                    let origins: Vec<Origin> = from
                        .iter()
                        .map(|&lane| Origin { id: lane as u32 + 1, lane, start: 0, len: 1, notes: Vec::new() })
                        .collect();
                    let lands = |d: i64| from.iter().all(|&l| usize::try_from(l as i64 + d).is_ok_and(|to| to < n));
                    for want in -(n as i64) - 1..=n as i64 + 1 {
                        let d = drag_rows(&a, &origins, want);
                        let case = || format!("{n} tracks, VRC6 {vrc6:b}, clips on {from:?}, mouse {want}: moved {d}");
                        assert!(d == 0 || (d.signum() == want.signum() && d.abs() <= want.abs()), "1. {}", case());
                        assert!(d == 0 || lands(d), "2. {}", case());
                        for further in d.abs() + 1..=want.abs() {
                            assert!(!lands(further * want.signum()), "3. {further} rows would do: {}", case());
                        }
                        cases += 1;
                        moved += (d != 0) as u32;
                        held += (d != want) as u32;
                    }
                }
            }
        }
        println!("drag_rows: {cases} cases; {moved} moved, {held} stopped short");
        // Every case ran: n tracks have 2^n channel sets, 2^n - 1 clip sets, 2n + 3 distances.
        assert_eq!(cases, (1..=6u32).map(|n| (1 << n) * ((1 << n) - 1) * (2 * n + 3)).sum::<u32>());
        assert!(moved > 0 && held > 0);
    }

    /// 64 tracks and 1024 dragged clips, in the slowest case (the last clip
    /// is on the bottom track, so most distances are tried in full), is a
    /// small part of a frame.
    #[test]
    fn a_drag_over_64_tracks_is_fast() {
        let mut a = tracks(&[]);
        a.lanes = vec![a.lanes[0].clone(); 64];
        let one = |lane: usize| Origin { id: 1, lane, start: 0, len: 1, notes: Vec::new() };
        let mut origins: Vec<Origin> = (0..1023).map(|_| one(0)).collect();
        origins.push(one(63));
        const N: u32 = 200;
        let t0 = std::time::Instant::now();
        for _ in 0..N {
            assert_eq!(std::hint::black_box(drag_rows(&a, std::hint::black_box(&origins), 63)), 0);
        }
        let us = t0.elapsed().as_secs_f64() * 1e6 / N as f64;
        println!("drag_rows: 64 tracks, 1024 clips, slowest case: {us:.2} us");
        // The speed limit is for optimised code; debug builds still run the rest.
        if !cfg!(debug_assertions) {
            assert!(us < 1000.0, "{us:.2} us");
        }
    }
}

#[cfg(test)]
mod selection_tests {
    use super::clip_range;
    use crate::state::{Arrangement, TICKS_PER_BAR};

    /// R28: Shift-click selects every clip in the tracks-by-time rectangle
    /// between the last selected clip and the clicked one.
    #[test]
    fn shift_click_selects_the_range() {
        let mut a = Arrangement::empty();
        let bar = TICKS_PER_BAR;
        let c1 = a.add_clip(0, 0, bar); // track 1, bar 1
        let c2 = a.add_clip(1, bar, bar); // track 2, bar 2
        let c3 = a.add_clip(2, 2 * bar, bar); // track 3, bar 3
        let far = a.add_clip(1, 8 * bar, bar); // track 2, bar 9: outside the time
        let below = a.add_clip(4, bar, bar); // track 5: outside the tracks
        let mut r = clip_range(&a, Some(c1), c3);
        r.sort();
        assert_eq!(r, vec![c1, c2, c3]);
        assert!(!r.contains(&far) && !r.contains(&below));
        assert_eq!(clip_range(&a, None, c2), vec![c2], "no anchor: just the clip");
        assert_eq!(clip_range(&a, Some(c3), c1)[0], c3, "the anchor stays first");
    }
}

/// The view's new start after a pan by `dticks` (the pointer's move, in
/// ticks): dragging left shows later, never before the start.
fn pan_scroll(scroll: f64, dticks: f64) -> f64 {
    (scroll - dticks).max(0.0)
}

#[cfg(test)]
mod pan_tests {
    use super::pan_scroll;

    /// BA14 (Live's Ctrl+Alt drag): the content follows the pointer, so a drag
    /// to the left shows later time and a drag to the right earlier, never
    /// before the song's start.
    #[test]
    fn pan_follows_the_pointer() {
        assert_eq!(pan_scroll(1000.0, -240.0), 1240.0);
        assert_eq!(pan_scroll(1000.0, 240.0), 760.0);
        assert_eq!(pan_scroll(100.0, 240.0), 0.0);
    }
}
