//! The piano roll: edits the notes of one clip (PIANOROLL.md §2).
//!
//! One custom view paints everything (keys, ruler, grid, notes, volume lane),
//! like the arrangement: hit-testing is plain arithmetic and 2,000 notes cost
//! one draw call site. Static content (rows, grid, notes, volume bars) is
//! rendered into a retained GPU layer keyed by what it shows; the playhead,
//! the hovered row and the marquee are drawn live on top (PERF.md H2/H3).
//!
//! The look is deliberately plain (a redesign is under way); the interaction
//! and the model operations (`notes.rs`) are the permanent part.

use std::cell::RefCell;
use std::hash::{Hash, Hasher};

use vizia::prelude::*;
use vizia::vg;

use super::arrangement::{draw_scroll_bar, BAR_HIT, BAR_INSET, BAR_MIN_THUMB, BAR_THICK};
use super::gfx::{self, Face};
use super::overview::{CLICK_SLOP, ZOOM_PER_PX};
use super::ruler::{RULER_HELP, SCRUB_HELP};
use crate::ids::{Chan, TrackIx};
use crate::input;
use crate::notes::{self, Note, RowKind, MIN_NOTE_TICKS};
use crate::scales::{self, Key as ScaleKey};
use crate::shortcuts::{self, Action, Ctx};
use crate::state::{Clip, MeterMap, PianoState, PPQ, TICKS_PER_BAR};
use crate::theme::tokens::*;
use crate::{AppEvent, Signals};

/// Width of the key / row-label column.
pub const KEYS_W: f32 = 64.0;
/// Height of the bar-number ruler (BA2: 20, was 18, so the rows below it
/// sit on the 4 px grid).
pub const RULER_H: f32 = 20.0;
/// Height of the volume lane (lanes with volume only), and the gap above it
/// (BA2: 8, was 6, so the grid's bottom edge is on the 4 px grid too).
pub const VOL_H: f32 = 56.0;
pub const VOL_GAP: f32 = 8.0;
/// The note grid never gets shorter than this while the volume lane shows.
const MIN_GRID_H: f32 = 96.0;
/// Width of the resize zones at a note's ends.
const EDGE_PX: f32 = 5.0;
/// Pointer travel before a press becomes a drag.
const DRAG_SLOP: f32 = 3.0;
/// Row, ruler and lane labels (F-39: informative text is at least 11 px).
const LABEL_PX: f32 = 11.0;
/// Grid lines closer than this are not drawn.
const MIN_LINE_GAP: f32 = 5.0;
/// The wheel (R13): rows per notch for pitch, px per notch for time. A
/// trackpad's pixel deltas arrive as fractions of a notch (vizia_winit), so
/// a swipe moves smoothly at the same rate.
const ROWS_PER_NOTCH: f32 = 3.0;
const PX_PER_NOTCH: f64 = 60.0;

/// Auto-scroll while a note drag is held at the grid's top or bottom (F16;
/// Live scrolls while dragging, unverified in the manual): the band inside
/// each edge that starts it, the speed there and the extra speed per px
/// the pointer goes further, and how often it steps.
const EDGE_BAND: f32 = 8.0;
const EDGE_ROWS_PER_S: f32 = 6.0;
const EDGE_ROWS_PER_S_PER_PX: f32 = 0.25;
const EDGE_MAX_ROWS_PER_S: f32 = 48.0;
const EDGE_TICK: std::time::Duration = std::time::Duration::from_millis(16);

/// One step of the edge auto-scroll, for `secs` (the timer's interval). A
/// test sends it to the view to stand in for the timer.
#[derive(Clone, Copy, Debug)]
pub struct EdgeScroll(pub f32);

/// Rows per second the view scrolls with the pointer at `y` during a note
/// drag: negative up (the pointer at or above the grid's top), positive
/// down, 0 away from the edges.
fn edge_rate(y: f32, g: &Geo) -> f32 {
    let speed = |past: f32| (EDGE_ROWS_PER_S + past * EDGE_ROWS_PER_S_PER_PX).min(EDGE_MAX_ROWS_PER_S);
    if y < g.grid_y0 + EDGE_BAND {
        -speed(g.grid_y0 + EDGE_BAND - y)
    } else if y > g.grid_y1 - EDGE_BAND {
        speed(y - (g.grid_y1 - EDGE_BAND))
    } else {
        0.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Geo {
    w: f32,
    h: f32,
    grid_x0: f32,
    grid_y0: f32,
    grid_y1: f32,
    vol: Option<(f32, f32)>,
}

impl Geo {
    fn new(w: f32, h: f32, chan: Chan) -> Self {
        // A short pane drops the volume lane rather than squeezing the grid.
        let has_vol = RowKind::has_volume(chan.0) && h >= RULER_H + MIN_GRID_H + VOL_H + VOL_GAP;
        let grid_y1 = if has_vol { h - VOL_H - VOL_GAP } else { h };
        Self {
            w,
            h,
            grid_x0: KEYS_W,
            grid_y0: RULER_H,
            grid_y1: grid_y1.max(RULER_H + 1.0),
            vol: has_vol.then_some((h - VOL_H, h)),
        }
    }
}

/// Coordinate mapping for the open clip (logical px relative to the view).
#[derive(Clone, Copy, Debug)]
struct Map {
    geo: Geo,
    kind: RowKind,
    ppt: f64,
    scroll: f64,
    row_h: f32,
    top: f32,
    /// The largest `top`: the lowest row sits on the grid's bottom edge.
    max_top: f32,
    /// The rows shown, bottom and top (BA2): what the channel can play,
    /// widened to any note of the clip outside it. Scrolling stops at them.
    lo: u32,
    hi: u32,
    /// The largest time scroll (`PianoState::max_scroll`) and the ticks
    /// across the grid: the horizontal scroll bar.
    max_scroll: f64,
    vis: f64,
}

/// The rows the piano roll shows (BA2, PR-10/11): the channel's playable
/// rows, widened to the clip's notes (`notes`: their lowest and highest
/// row) so a note out of range is never hidden.
fn row_window(kind: RowKind, notes: Option<(u32, u32)>) -> (u32, u32) {
    let (lo, hi) = kind.playable_rows();
    match notes {
        Some((a, b)) => (lo.min(a), hi.max(b)),
        None => (lo, hi),
    }
}

/// The lowest and highest row of a clip's notes.
fn note_rows(c: &Clip, kind: RowKind) -> Option<(u32, u32)> {
    c.notes.iter().filter(|n| n.start < c.len_ticks).map(|n| kind.row_of(n.pitch)).fold(None, |acc, r| match acc {
        None => Some((r, r)),
        Some((a, b)) => Some((a.min(r), b.max(r))),
    })
}

/// The row height a clip opens at (F9): `row_h`, unless its `note_rows`
/// rows (plus one spare above and below) would not all show in a grid
/// `grid_h` tall; then the tallest 4 px step at which they do, but never
/// below the smallest step.
pub(crate) fn open_row_h(row_h: f32, grid_h: f32, note_rows: u32) -> f32 {
    let need = (note_rows + 2) as f32;
    if need * row_h <= grid_h {
        return row_h;
    }
    let step = PianoState::ROW_H_STEP;
    (((grid_h / need) / step).floor() * step).min(row_h).max(PianoState::ROW_H_MIN)
}

/// The smallest row height (a 4 px step) at which `rows` rows fill a grid
/// `grid_h` tall: rows never get shorter than that, so the grid never shows
/// empty space below the lowest row (BA2).
fn fill_row_h(grid_h: f32, rows: u32) -> f32 {
    let step = PianoState::ROW_H_STEP;
    ((grid_h / rows.max(1) as f32) / step).ceil() * step
}

impl Map {
    fn new(p: &PianoState, geo: Geo, kind: RowKind, notes: Option<(u32, u32)>, clip_len: u32) -> Self {
        // Rows keep their height when the pane is resized (the grid
        // scrolls), but never get shorter than what fills the grid. Noise
        // (16 rows) and DPCM (8) rows are taller so their labels fit.
        const DRUM_ROW_H: f32 = 24.0;
        let (lo, hi) = row_window(kind, notes);
        let n = hi - lo + 1;
        let grid_h = geo.grid_y1 - geo.grid_y0;
        let fill = fill_row_h(grid_h, n);
        let row_h = match kind {
            RowKind::Piano { .. } => p.row_h.clamp(PianoState::ROW_H_MIN, PianoState::ROW_H_MAX).max(fill),
            _ => DRUM_ROW_H.max(fill),
        };
        let visible = grid_h / row_h;
        let max_top = (n as f32 - visible).max(0.0);
        let top = match p.centre_row {
            Some(c) => (hi.saturating_sub(c.clamp(lo, hi))) as f32 + 0.5 - visible * 0.5,
            None => p.top,
        };
        let vis = (geo.w - geo.grid_x0).max(1.0) as f64 / p.px_per_tick;
        let max_scroll = PianoState::max_scroll_for(clip_len, vis);
        Self { geo, kind, ppt: p.px_per_tick, scroll: p.scroll_ticks, row_h, top: top.clamp(0.0, max_top), max_top, lo, hi, max_scroll, vis }
    }

    /// Rows shown (the window `lo..=hi`).
    fn rows(&self) -> u32 {
        self.hi - self.lo + 1
    }

/// The vertical scroll bar along the grid's right edge, while the rows
    /// don't all fit (the arrangement's bar style).
    fn vbar(&self) -> Option<VBar> {
        if self.max_top <= 0.0 {
            return None;
        }
        let g = self.geo;
        let start = g.grid_y0 + BAR_INSET;
        let len = (g.grid_y1 - g.grid_y0 - 2.0 * BAR_INSET).max(1.0);
        let rows = self.rows() as f32;
        let visible = rows - self.max_top;
        let thumb = (len * visible / rows).clamp(BAR_MIN_THUMB.min(len), len);
        let t = (self.top / self.max_top).clamp(0.0, 1.0);
        Some(VBar {
            x: g.w - BAR_INSET - BAR_THICK,
            track_start: start,
            track_len: len,
            thumb_start: start + t * (len - thumb),
            thumb_len: thumb,
            rows_per_px: if len > thumb { self.max_top / (len - thumb) } else { 0.0 },
        })
    }

    /// The horizontal scroll bar along the grid's bottom edge, while the
    /// clip is wider than the view (BA2, PR-09; the arrangement's style). It
    /// stops short of the vertical bar's column.
    fn hbar(&self) -> Option<VBar> {
        if self.max_scroll <= 0.0 && self.scroll <= 0.0 {
            return None;
        }
        let g = self.geo;
        let start = g.grid_x0 + BAR_INSET;
        let len = (g.w - BAR_HIT - start).max(1.0);
        let max = self.max_scroll.max(self.scroll);
        let total = max + self.vis;
        let thumb = (len * (self.vis / total) as f32).clamp(BAR_MIN_THUMB.min(len), len);
        let t = if max > 0.0 { (self.scroll / max).clamp(0.0, 1.0) as f32 } else { 0.0 };
        Some(VBar {
            x: g.grid_y1 - BAR_INSET - BAR_THICK,
            track_start: start,
            track_len: len,
            thumb_start: start + t * (len - thumb),
            thumb_len: thumb,
            rows_per_px: if len > thumb { (max / (len - thumb) as f64) as f32 } else { 0.0 },
        })
    }

    /// Whether (x, y) is on the horizontal bar's hit band.
    fn on_hbar(&self, x: f32, y: f32) -> bool {
        let g = self.geo;
        (self.max_scroll > 0.0 || self.scroll > 0.0) && y >= g.grid_y1 - BAR_HIT && y < g.grid_y1 && x >= g.grid_x0 && x < g.w - BAR_HIT
    }

    /// Whether (x, y) is on the scroll bar's hit band.
    fn on_vbar(&self, x: f32, y: f32) -> bool {
        self.max_top > 0.0 && x >= self.geo.w - BAR_HIT && y >= self.geo.grid_y0 && y < self.geo.grid_y1
    }

    fn x_of(&self, tick: f64) -> f32 {
        self.geo.grid_x0 + ((tick - self.scroll) * self.ppt) as f32
    }

    fn tick_at(&self, x: f32) -> f64 {
        self.scroll + (x - self.geo.grid_x0) as f64 / self.ppt
    }

    /// Top y of a row (rows count up from the bottom; the top row is drawn first).
    fn y_of_row(&self, row: u32) -> f32 {
        let from_top = self.hi as f32 - row as f32;
        self.geo.grid_y0 + (from_top - self.top) * self.row_h
    }

    /// The row at `y`, inside the rows shown.
    fn row_at(&self, y: f32) -> Option<u32> {
        let from_top = ((y - self.geo.grid_y0) / self.row_h + self.top).floor();
        (from_top >= 0.0 && from_top < self.rows() as f32).then_some(self.hi - from_top as u32)
    }

    /// The lowest and highest row at least partly in the grid.
    fn visible_rows(&self) -> (u32, u32) {
        let hi = self.row_at(self.geo.grid_y0).unwrap_or(self.hi);
        let lo = self.row_at(self.geo.grid_y1 - 0.01).unwrap_or(self.lo);
        (lo, hi)
    }

    /// Row delta for a vertical pointer movement (up = positive).
    fn rows_for_dy(&self, dy: f32) -> i32 {
        (-dy / self.row_h).round() as i32
    }
}

/// A scroll bar's geometry (logical px relative to the view). For the
/// horizontal bar, `x` is its top edge, the track runs along x, and
/// `rows_per_px` is ticks per px.
#[derive(Clone, Copy, Debug, PartialEq)]
struct VBar {
    /// Its left edge (vertical bar) or top edge (horizontal).
    x: f32,
    track_start: f32,
    track_len: f32,
    thumb_start: f32,
    thumb_len: f32,
    /// Rows scrolled per px of thumb travel.
    rows_per_px: f32,
}

/// What a wheel event does in the note grid (R13; Live's MIDI editor
/// "Navigation": the wheel scrolls the key tracks, Ctrl / Cmd with it zooms
/// time, and time scrolls with Shift or a sideways swipe).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Wheel {
    /// Zoom time around the pointer by `1.15^notches`.
    Zoom(f32),
    /// Rows taller (+) or shorter (-) by notches, around the pointer
    /// (Alt / Option + wheel: Live's key-track zoom; BA2, PR-21).
    RowZoom(f32),
    /// Rows down (+) or up (-), and px later (+) or earlier (-).
    Scroll { rows: f32, px: f64 },
}

/// One wheel or swipe event, winit's sign (positive: the content moves right
/// / down, showing what is left / up of it), over rows `row_h` logical px
/// tall. A wheel notch moves 3 rows or 60 px; a swipe moves the notes as far
/// as the fingers (1:1). Shift turns the vertical wheel into time; some
/// systems (macOS) already send it as a sideways delta, so both axes count
/// then. Zoom and row zoom count lines.
fn wheel(d: input::Scroll, row_h: f32, mods: &Modifiers) -> Wheel {
    let (sx, sy) = d.lines;
    if input::zoom_wheel(mods) {
        Wheel::Zoom(sy)
    } else if mods.alt() {
        // Some systems send Alt + wheel sideways: both axes count.
        Wheel::RowZoom(sx + sy)
    } else {
        match (d.px, mods.shift()) {
            (Some((px, py)), true) => Wheel::Scroll { rows: 0.0, px: -((px + py) as f64) },
            (Some((px, py)), false) => Wheel::Scroll { rows: -py / row_h.max(1.0), px: -(px as f64) },
            (None, true) => Wheel::Scroll { rows: 0.0, px: -((sx + sy) as f64) * PX_PER_NOTCH },
            (None, false) => Wheel::Scroll { rows: -sy * ROWS_PER_NOTCH, px: -(sx as f64) * PX_PER_NOTCH },
        }
    }
}

/// The highest and lowest (partly) visible row's pitch in a piano roll of
/// `w` × `h` logical px showing a track of channel `chan`, as drawn (the
/// stored scroll clamps to the rows). For `CARTWAVE_STATE_OUT`.
pub fn visible_pitches(p: &PianoState, w: f32, h: f32, chan: Chan, clip: Option<&Clip>) -> (u8, u8) {
    let kind = RowKind::for_lane(chan.0);
    let (notes, len) = clip.map_or((None, 4 * TICKS_PER_BAR), |c| (note_rows(c, kind), c.len_ticks));
    let m = Map::new(p, Geo::new(w, h, chan), kind, notes, len);
    let top = m.row_at(m.geo.grid_y0).unwrap_or(kind.rows() - 1);
    let bottom = m.row_at(m.geo.grid_y1 - 0.01).unwrap_or(0);
    (kind.pitch_of(top), kind.pitch_of(bottom))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Zone {
    Body,
    Left,
    Right,
}

#[derive(Clone, Debug)]
enum Drag {
    /// Drawing a new note: drag sets its length.
    Draw { id: u32, start: u32 },
    /// Moving notes; `top0`: the rows' scroll at the press (the view may
    /// scroll under the drag, F16).
    Move { anchor: u32, origins: Vec<Note>, press: (f32, f32), moved: bool, collapse_to: Option<u32>, row: i32, top0: f32 },
    Resize { left: bool, anchor: u32, origins: Vec<Note>, press: (f32, f32), moved: bool },
    Marquee { press: (f32, f32), cur: (f32, f32), base: Vec<u32> },
    /// Setting volumes; `paint` adds notes passed over.
    Volume { targets: Vec<u32>, paint: bool },
    /// A key held down (audition).
    Key,
    /// The ruler (BA2, as the arrangement's, UX.md N1–N3): a click places
    /// the playhead; a drag up or down zooms around the grabbed tick, sideways
    /// scrolls; with Shift, in the scrub area (the bottom band) or on the
    /// playhead marker it scrubs (PH1).
    Ruler { press: (f32, f32), anchor: f64, ppt0: f64, moved: bool, scrub: bool },
    /// The scroll bar's thumb: the press's y and `top` then.
    Bar { press: f32, start: f32, rows_per_px: f32 },
    /// The horizontal bar's thumb: the press's x and the scroll then.
    HBar { press: f32, start: f64, ticks_per_px: f64 },
}

pub struct PianoRoll {
    s: Signals,
    drag: Option<Drag>,
    hover_row: Option<u32>,
    hover_zone: Option<Zone>,
    cursor: CursorIcon,
    /// The scrub area's speaker is shown instead of `cursor` (CU1).
    speaker: bool,
    /// The pointer is over the scroll bar.
    bar_hot: bool,
    /// The pointer is over the horizontal scroll bar.
    hbar_hot: bool,
    /// The pointer is over the ruler (its zoom cursor and hover help show):
    /// `Some(true)` over its scrub area (PH1).
    ruler_hot: Option<bool>,
    /// Alt + wheel: whole row-height steps from a trackpad's fractions.
    row_steps: input::WheelSteps,
    layer: RefCell<Layer>,
    /// The playhead marker image (the arrangement ruler's) and its scale.
    handle: RefCell<Option<(f32, vg::Image)>>,
    /// Ticks while a note drag is held at the grid's top or bottom edge (F16).
    edge_timer: Timer,
    /// The hover line shown for a note outside the scale (MT9), so leaving
    /// it ends that line.
    scale_help: Option<String>,
}

#[derive(Default)]
struct Layer {
    surface: Option<vg::Surface>,
    image: Option<vg::Image>,
    key: u64,
}

impl PianoRoll {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        let edge_timer = cx.add_timer(EDGE_TICK, None, |cx, action| {
            if let TimerAction::Tick(_) = action {
                cx.emit(EdgeScroll(EDGE_TICK.as_secs_f32()));
            }
        });
        Self {
            s,
            drag: None,
            hover_row: None,
            hover_zone: None,
            cursor: CursorIcon::Default,
            speaker: false,
            bar_hot: false,
            hbar_hot: false,
            ruler_hot: None,
            row_steps: input::WheelSteps::default(),
            layer: RefCell::new(Layer::default()),
            handle: RefCell::new(None),
            edge_timer,
            scale_help: None,
        }
            .build(cx, |_| {})
            .navigable(true)
            .width(Stretch(1.0))
            .height(Stretch(1.0))
            .bind(s.arrangement, |mut h| h.needs_redraw())
            .bind(s.piano, |mut h| h.needs_redraw())
            .bind(s.checked, |mut h| h.needs_redraw())
            .bind(s.transport, |mut h| h.needs_redraw())
    }

    fn local(cx: &EventContext) -> (f32, f32) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s)
    }

    /// (open clip id, a copy of the clip's header data, piano state).
    fn open(&self) -> Option<(u32, usize, u32, u32, PianoState)> {
        let p = self.s.piano.get_untracked();
        let cid = p.clip?;
        self.s
            .arrangement
            .with_untracked(|a| a.clip(cid).map(|c| (cid, c.lane, c.start_ticks, c.len_ticks)))
            .map(|(id, lane, start, len)| (id, lane, start, len, p))
    }

    fn map(&self, cx: &EventContext, lane: usize, p: &PianoState) -> Map {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let chan = self.chan(TrackIx(lane));
        let kind = RowKind::for_lane(chan.0);
        let notes = p.clip.and_then(|cid| self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| note_rows(c, kind))));
        let len = p.clip.and_then(|cid| self.s.arrangement.with_untracked(|a| a.clip(cid).map(|c| c.len_ticks))).unwrap_or(0);
        Map::new(p, Geo::new(b.w / s, b.h / s, chan), kind, notes, len)
    }

    /// The channel of `track`: what its rows and controls are (a studio
    /// Pulse track has the pulse's piano rows). Past the last track the
    /// row's number stands for a channel (as before T14).
    fn chan(&self, track: TrackIx) -> Chan {
        self.s.arrangement.with_untracked(|a| a.channel_of(track)).unwrap_or(Chan(track.0))
    }

    /// Whether track `lane` is polyphonic (a studio track).
    fn poly(&self, lane: usize) -> bool {
        self.s.arrangement.with_untracked(|a| a.lanes.get(lane).is_some_and(|l| !l.locked()))
    }

    /// One edit of clip `cid`'s notes, under its track's overlap rule
    /// (locked: monophonic; studio: polyphonic).
    fn edit<R>(&self, cid: u32, f: impl FnOnce(&mut Clip) -> R) -> Option<R> {
        let mut out = None;
        // Every track edits polyphonically; a chord on a locked track is a
        // profile conflict the app asks about when the edit is committed
        // (Batch 4a §5.5).
        let _rule = notes::rule_scope(true);
        self.s.arrangement.update(|a| {
            if let Some(c) = a.clip_mut(cid) {
                out = Some(f(c));
            }
        });
        out
    }

    fn set_sel(&self, sel: Vec<u32>) {
        self.s.piano.update(|p| p.sel = sel);
    }

    fn hit_note(c: &Clip, m: &Map, x: f32, y: f32) -> Option<(u32, Zone)> {
        let row = m.row_at(y)?;
        let t = m.tick_at(x);
        c.notes
            .iter()
            .rev()
            .filter(|n| n.start < c.len_ticks && m.kind.row_of(n.pitch) == row)
            .find(|n| t >= n.start as f64 && t <= n.end().min(c.len_ticks) as f64)
            .map(|n| {
                let (x0, x1) = (m.x_of(n.start as f64), m.x_of(n.end().min(c.len_ticks) as f64));
                let zone_w = EDGE_PX.min((x1 - x0) * 0.25);
                let zone = if x - x0 <= zone_w {
                    Zone::Left
                } else if x1 - x <= zone_w {
                    Zone::Right
                } else {
                    Zone::Body
                };
                (n.id, zone)
            })
    }

    fn snap(cx: &EventContext, grid: notes::Grid, t: f64) -> i64 {
        if input::bypass_snap(cx.modifiers()) {
            t.round() as i64
        } else {
            grid.round(t.round() as i64)
        }
    }

    fn audition(cx: &mut EventContext, lane: usize, pitch: Option<u8>, volume: Option<u8>) {
        cx.emit(AppEvent::Preview { lane, note: pitch.map(|p| (p, volume)) });
    }

    /// (x, y), view px, is in the ruler's scrub area or on the playhead
    /// marker (PH1; as the arrangement's ruler, `ruler::in_scrub`).
    fn scrub_at(&self, m: &Map, clip_start: u32, x: f32, y: f32) -> bool {
        let ph = self.s.transport.with_untracked(|t| t.playhead_ticks) - clip_start as f64;
        x >= m.geo.grid_x0 && super::ruler::in_scrub(x, y, m.geo.grid_y0, m.x_of(ph))
    }

    fn on_press(&mut self, cx: &mut EventContext) {
        let Some((cid, lane, clip_start, clip_len, p)) = self.open() else { return };
        let (x, y) = Self::local(cx);
        let m = self.map(cx, lane, &p);
        let mods = *cx.modifiers();
        cx.focus();

        // The scroll bar: grab the thumb, or centre it on the press and grab
        // it there (as the arrangement's).
        if m.on_vbar(x, y) {
            if let Some(bar) = m.vbar() {
                let mut start = m.top;
                if y < bar.thumb_start || y > bar.thumb_start + bar.thumb_len {
                    let centre = bar.thumb_start + bar.thumb_len * 0.5;
                    start = (start + (y - centre) * bar.rows_per_px).clamp(0.0, m.max_top);
                    self.set_top(start, &m);
                }
                self.drag = Some(Drag::Bar { press: y, start, rows_per_px: bar.rows_per_px });
                cx.capture();
                cx.needs_redraw();
            }
            return;
        }

        // The horizontal bar (BA2, PR-09), as the vertical one. A note under
        // its band wins (the band covers the bottom row).
        let on_note = || self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| Self::hit_note(c, &m, x, y))).is_some();
        if m.on_hbar(x, y) && !on_note() {
            if let Some(bar) = m.hbar() {
                let mut start = m.scroll;
                let tpp = bar.rows_per_px as f64;
                if x < bar.thumb_start || x > bar.thumb_start + bar.thumb_len {
                    let centre = bar.thumb_start + bar.thumb_len * 0.5;
                    start = (start + (x - centre) as f64 * tpp).clamp(0.0, m.max_scroll);
                    self.set_scroll(start, clip_len);
                }
                self.drag = Some(Drag::HBar { press: x, start, ticks_per_px: tpp });
                cx.capture();
                cx.needs_redraw();
            }
            return;
        }

        // Ruler: a click places the playhead, a drag navigates; Shift, the
        // scrub area and the playhead marker scrub (PH1): the playhead goes
        // under the pointer at once, stopped or playing, and follows it.
        if y < m.geo.grid_y0 {
            let scrub = mods.shift() || x < m.geo.grid_x0 || self.scrub_at(&m, clip_start, x, y);
            if scrub {
                let t = Self::snap(cx, p.grid, m.tick_at(x)).clamp(0, clip_len as i64);
                cx.emit(AppEvent::SetPlayhead((clip_start as i64 + t) as f64));
            }
            let anchor = m.tick_at(x.max(m.geo.grid_x0));
            self.drag = Some(Drag::Ruler { press: (x, y), anchor, ppt0: p.px_per_tick, moved: false, scrub });
            cx.capture();
            return;
        }
        // Keys: audition the row.
        if x < m.geo.grid_x0 && y < m.geo.grid_y1 {
            if let Some(row) = m.row_at(y).filter(|r| m.kind.playable_row(*r)) {
                Self::audition(cx, lane, Some(m.kind.pitch_of(row)), None);
                self.drag = Some(Drag::Key);
                cx.capture();
            }
            return;
        }
        // Volume lane.
        if let Some((v0, v1)) = m.geo.vol.filter(|(v0, _)| y >= *v0) {
            let hit = self.s.arrangement.with_untracked(|a| {
                let c = a.clip(cid)?;
                let t = m.tick_at(x);
                c.notes
                    .iter()
                    .filter(|n| n.start < c.len_ticks)
                    .find(|n| t >= n.start as f64 && t < n.end().min(c.len_ticks) as f64)
                    .map(|n| n.id)
            });
            if let Some(id) = hit {
                let multi = p.sel.contains(&id) && p.sel.len() > 1;
                let targets = if multi { p.sel.clone() } else { vec![id] };
                let v = volume_at(y, v0, v1);
                self.edit(cid, |c| notes::set_volume(&mut c.notes, &targets, Some(v)));
                self.drag = Some(Drag::Volume { targets, paint: !multi });
                cx.emit(AppEvent::GestureBegin);
                cx.capture();
            }
            return;
        }
        if x < m.geo.grid_x0 || y >= m.geo.grid_y1 {
            return;
        }

        let hit = self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| Self::hit_note(c, &m, x, y)));
        // Draw Mode (R6): a click on a note erases it.
        if let (Some((id, _)), true) = (hit, p.draw) {
            self.edit(cid, |c| notes::delete(&mut c.notes, &[id]));
            self.s.piano.update(|p| p.sel.retain(|s| *s != id));
            cx.emit(AppEvent::Commit);
            return;
        }
        let Some((id, zone)) = hit else {
            if !p.draw || mods.shift() {
                // P3 (R76): a click deselects and a drag selects (Shift adds
                // to the selection).
                let base = if mods.shift() { p.sel.clone() } else { Vec::new() };
                if !mods.shift() {
                    self.set_sel(Vec::new());
                }
                self.drag = Some(Drag::Marquee { press: (x, y), cur: (x, y), base });
                cx.capture();
                return;
            }
            // Draw Mode (P4): draw a note of the current grid length.
            let Some(row) = m.row_at(y).filter(|r| m.kind.playable_row(*r)) else { return };
            let t = m.tick_at(x);
            let start = if input::bypass_snap(&mods) { t.floor() as i64 } else { p.grid.floor(t.floor() as i64) };
            if start < 0 || start >= clip_len as i64 {
                return;
            }
            let pitch = m.kind.pitch_of(row);
            let start = start as u32;
            let len = p.grid.ticks().min(clip_len - start).max(1);
            let new_id = self.edit(cid, |c| {
                let mut next = c.next_note_id;
                let id = notes::add(&mut c.notes, &mut next, start, len, pitch);
                c.next_note_id = next;
                id
            });
            if let Some(id) = new_id {
                self.set_sel(vec![id]);
                self.s.arrangement.update(|a| a.editing_notes = Some((cid, vec![id])));
                self.drag = Some(Drag::Draw { id, start });
                Self::audition(cx, lane, Some(pitch), None);
                cx.emit(AppEvent::GestureBegin);
                cx.capture();
            }
            return;
        };

        // On a note.
        if mods.shift() && zone == Zone::Body {
            let mut sel = p.sel.clone();
            if let Some(i) = sel.iter().position(|s| *s == id) {
                sel.remove(i);
            } else {
                sel.push(id);
            }
            self.set_sel(sel);
            return;
        }
        let mut collapse_to = None;
        let mut sel = p.sel.clone();
        if !sel.contains(&id) {
            sel = vec![id];
        } else {
            collapse_to = Some(id);
        }
        let mut anchor = id;
        if zone == Zone::Body && input::duplicate_drag(&mods) {
            // Ctrl-drag (Option-drag on macOS): drag copies; the originals stay.
            let copies = self.edit(cid, |c| {
                let mut next = c.next_note_id;
                let mut new = Vec::new();
                let originals: Vec<Note> = c.notes.iter().filter(|n| sel.contains(&n.id)).copied().collect();
                for n in originals {
                    let nid = next;
                    next += 1;
                    if n.id == id {
                        anchor = nid;
                    }
                    new.push(nid);
                    c.notes.push(Note { id: nid, ..n });
                }
                c.next_note_id = next;
                new
            });
            sel = copies.unwrap_or_default();
            collapse_to = None;
        }
        self.set_sel(sel.clone());
        let origins: Vec<Note> = self
            .s
            .arrangement
            .with_untracked(|a| a.clip(cid).map(|c| c.notes.iter().filter(|n| sel.contains(&n.id)).copied().collect()))
            .unwrap_or_default();
        self.s.arrangement.update(|a| a.editing_notes = Some((cid, sel.clone())));
        if let Some(n) = origins.iter().find(|n| n.id == anchor) {
            Self::audition(cx, lane, Some(n.pitch), n.volume);
        }
        self.drag = Some(match zone {
            Zone::Body => Drag::Move { anchor, origins, press: (x, y), moved: false, collapse_to, row: 0, top0: m.top },
            Zone::Left | Zone::Right => Drag::Resize { left: zone == Zone::Left, anchor, origins, press: (x, y), moved: false },
        });
        cx.emit(AppEvent::GestureBegin);
        cx.capture();
    }

    fn on_drag(&mut self, cx: &mut EventContext) {
        let Some((cid, lane, clip_start, clip_len, p)) = self.open() else { return };
        let (x, y) = Self::local(cx);
        let m = self.map(cx, lane, &p);
        let no_snap = input::bypass_snap(cx.modifiers());
        let snap = |t: f64| if no_snap { t.round() as i64 } else { p.grid.round(t.round() as i64) };
        if let Some(Drag::Bar { press, start, rows_per_px }) = self.drag {
            self.set_top(start + (y - press) * rows_per_px, &m);
            return;
        }
        if let Some(Drag::HBar { press, start, ticks_per_px }) = self.drag {
            self.set_scroll(start + (x - press) as f64 * ticks_per_px, clip_len);
            return;
        }
        let Some(drag) = self.drag.as_mut() else { return };
        match drag {
            Drag::Bar { .. } | Drag::HBar { .. } => {}
            Drag::Ruler { press, anchor, ppt0, moved, scrub } => {
                if *scrub {
                    let t = Self::snap(cx, p.grid, m.tick_at(x)).clamp(0, clip_len as i64);
                    cx.emit(AppEvent::SetPlayhead((clip_start as i64 + t) as f64));
                    return;
                }
                if !*moved && (x - press.0).abs() < CLICK_SLOP && (y - press.1).abs() < CLICK_SLOP {
                    return;
                }
                *moved = true;
                // The grabbed tick stays under the pointer: up and down zoom
                // around it (down: in), sideways scrolls.
                let (anchor, ppt0, dy) = (*anchor, *ppt0, y - press.1);
                let gx = (x - m.geo.grid_x0).max(0.0) as f64;
                self.s.piano.update(|p| {
                    let (lo, hi) = p.ppt_range(clip_len);
                    p.px_per_tick = (ppt0 * (dy as f64 * ZOOM_PER_PX).exp()).clamp(lo, hi);
                    p.scroll_ticks = anchor - gx / p.px_per_tick;
                    p.settle_time(clip_len);
                });
                self.set_cursor(cx, CursorIcon::ZoomIn);
            }
            Drag::Key => {}
            Drag::Draw { id, start } => {
                let (id, start) = (*id, *start);
                let end = snap(m.tick_at(x)).min(clip_len as i64);
                let min = if no_snap { MIN_NOTE_TICKS } else { p.grid.ticks() } as i64;
                let len = (end - start as i64).max(min) as u32;
                self.edit(cid, |c| {
                    if let Some(n) = c.notes.iter_mut().find(|n| n.id == id) {
                        n.len = len;
                    }
                });
            }
            Drag::Marquee { press, cur, base } => {
                *cur = (x, y);
                let (x0, x1) = (press.0.min(x), press.0.max(x));
                let (y0, y1) = (press.1.min(y), press.1.max(y));
                let (t0, t1) = (m.tick_at(x0), m.tick_at(x1));
                let mut sel = base.clone();
                self.s.arrangement.with_untracked(|a| {
                    if let Some(c) = a.clip(cid) {
                        for n in c.notes.iter().filter(|n| n.start < c.len_ticks) {
                            let row = m.kind.row_of(n.pitch);
                            let ry0 = m.y_of_row(row);
                            let overlaps = (n.end() as f64) > t0
                                && (n.start as f64) < t1
                                && ry0 + m.row_h > y0
                                && ry0 < y1;
                            if overlaps && !sel.contains(&n.id) {
                                sel.push(n.id);
                            }
                        }
                    }
                });
                self.set_sel(sel);
            }
            Drag::Volume { targets, paint } => {
                let Some((v0, v1)) = m.geo.vol else { return };
                let v = volume_at(y, v0, v1);
                if *paint {
                    let t = m.tick_at(x);
                    let under = self.s.arrangement.with_untracked(|a| {
                        a.clip(cid).and_then(|c| {
                            c.notes
                                .iter()
                                .filter(|n| n.start < c.len_ticks)
                                .find(|n| t >= n.start as f64 && t < n.end().min(c.len_ticks) as f64)
                                .map(|n| n.id)
                        })
                    });
                    // Painting (BA2, PR-54): each note keeps the value the
                    // pointer had when it crossed it; only the note under the
                    // pointer follows it now (was: every note passed over).
                    if let Some(id) = under {
                        if !targets.contains(&id) {
                            targets.push(id);
                        }
                        self.edit(cid, |c| notes::set_volume(&mut c.notes, &[id], Some(v)));
                    }
                    return;
                }
                let targets = targets.clone();
                self.edit(cid, |c| notes::set_volume(&mut c.notes, &targets, Some(v)));
            }
            Drag::Move { anchor, origins, press, moved, row, top0, .. } => {
                let (dx, dy) = (x - press.0, y - press.1);
                if !*moved && dx.abs() < DRAG_SLOP && dy.abs() < DRAG_SLOP {
                    return;
                }
                *moved = true;
                // Rows scrolled since the press count as pointer travel, so
                // the note follows the row under the pointer (F16).
                let dy = dy + (m.top - *top0) * m.row_h;
                let Some(a) = origins.iter().find(|n| n.id == *anchor).copied() else { return };
                let min_start = origins.iter().map(|n| n.start).min().unwrap_or(0) as i64;
                let max_start = origins.iter().map(|n| n.start).max().unwrap_or(0) as i64;
                // Keep every note starting inside the clip.
                let delta = (snap(a.start as f64 + dx as f64 / m.ppt) - a.start as i64)
                    .clamp(-min_start, clip_len as i64 - 1 - max_start);
                let rows: Vec<u32> = origins.iter().map(|n| m.kind.row_of(n.pitch)).collect();
                let (plo, phi) = m.kind.playable_rows();
                let (lo, hi) = (*rows.iter().min().unwrap_or(&0), *rows.iter().max().unwrap_or(&0));
                // Past the grid's top or bottom the note stays on the edge
                // row; holding it there scrolls the rows (F16).
                let arow = m.kind.row_of(a.pitch) as i32;
                let (vlo, vhi) = m.visible_rows();
                let drow = m.rows_for_dy(dy).clamp(vlo as i32 - arow, vhi as i32 - arow);
                let drow = drow.clamp(plo as i32 - lo as i32, phi as i32 - hi as i32);
                let origins = origins.clone();
                if edge_rate(y, &m.geo) != 0.0 && !cx.timer_is_running(self.edge_timer) {
                    cx.start_timer(self.edge_timer);
                }
                let new_pitch = m.kind.pitch_of((m.kind.row_of(a.pitch) as i32 + drow).max(0) as u32);
                if drow != *row {
                    *row = drow;
                    Self::audition(cx, lane, Some(new_pitch), a.volume);
                }
                self.edit(cid, |c| {
                    for o in &origins {
                        if let Some(n) = c.notes.iter_mut().find(|n| n.id == o.id) {
                            n.start = (o.start as i64 + delta) as u32;
                            n.pitch = m.kind.pitch_of((m.kind.row_of(o.pitch) as i32 + drow).max(0) as u32);
                        }
                    }
                });
            }
            Drag::Resize { left, anchor, origins, press, moved } => {
                let dx = x - press.0;
                if !*moved && dx.abs() < DRAG_SLOP {
                    return;
                }
                *moved = true;
                let Some(a) = origins.iter().find(|n| n.id == *anchor).copied() else { return };
                let min = if no_snap { MIN_NOTE_TICKS } else { p.grid.ticks().min(MIN_NOTE_TICKS.max(1)) } as i64;
                let origins = origins.clone();
                let left = *left;
                let delta = if left {
                    snap(a.start as f64 + dx as f64 / m.ppt) - a.start as i64
                } else {
                    snap(a.end() as f64 + dx as f64 / m.ppt) - a.end() as i64
                };
                self.edit(cid, |c| {
                    for o in &origins {
                        if let Some(n) = c.notes.iter_mut().find(|n| n.id == o.id) {
                            let end = o.end() as i64;
                            if left {
                                let s = (o.start as i64 + delta).clamp(0, end - min);
                                n.start = s as u32;
                                n.len = (end - s) as u32;
                            } else {
                                n.len = (o.len as i64 + delta).max(min) as u32;
                            }
                        }
                    }
                });
            }
        }
    }

    fn on_release(&mut self, cx: &mut EventContext) {
        cx.stop_timer(self.edge_timer);
        let Some(drag) = self.drag.take() else { return };
        cx.release();
        let open = self.open();
        let lane = open.as_ref().map(|o| o.1);
        match drag {
            Drag::Key => {
                if let Some(lane) = lane {
                    Self::audition(cx, lane, None, None);
                }
            }
            Drag::Ruler { press, moved: false, scrub: false, .. } => {
                // A click: the playhead goes there, as in the arrangement.
                if let Some((_, lane, clip_start, clip_len, p)) = open {
                    let m = self.map(cx, lane, &p);
                    let t = Self::snap(cx, p.grid, m.tick_at(press.0)).clamp(0, clip_len as i64);
                    cx.emit(AppEvent::SetPlayhead((clip_start as i64 + t) as f64));
                    // The next paste lands here (PR-47).
                    self.s.piano.update(|p| p.paste_at = Some((t as u32).min(clip_len.saturating_sub(1))));
                }
            }
            Drag::Ruler { moved: true, scrub: false, .. } => self.dev_scroll(-1.0),
            Drag::Ruler { scrub: true, .. } => {
                // The next paste lands where the scrub left the playhead (PR-47).
                if let Some((_, _, clip_start, clip_len, _)) = open {
                    let t = self.s.transport.with_untracked(|t| t.playhead_ticks) - clip_start as f64;
                    self.s.piano.update(|p| p.paste_at = Some((t.max(0.0) as u32).min(clip_len.saturating_sub(1))));
                }
            }
            Drag::Marquee { .. } | Drag::Bar { .. } | Drag::HBar { .. } => {}
            Drag::Volume { .. } => cx.emit(AppEvent::GestureEnd),
            Drag::Draw { id, .. } => {
                self.finish_drag(&[id]);
                if let Some(lane) = lane {
                    Self::audition(cx, lane, None, None);
                }
                cx.emit(AppEvent::GestureEnd);
            }
            Drag::Move { origins, moved, collapse_to, .. } => {
                let ids: Vec<u32> = origins.iter().map(|n| n.id).collect();
                self.finish_drag(&ids);
                if !moved {
                    if let Some(id) = collapse_to {
                        self.set_sel(vec![id]);
                    }
                }
                if let Some(lane) = lane {
                    Self::audition(cx, lane, None, None);
                }
                cx.emit(AppEvent::GestureEnd);
            }
            Drag::Resize { origins, .. } => {
                let ids: Vec<u32> = origins.iter().map(|n| n.id).collect();
                self.finish_drag(&ids);
                if let Some(lane) = lane {
                    Self::audition(cx, lane, None, None);
                }
                cx.emit(AppEvent::GestureEnd);
            }
        }
    }

    /// Drop: the dragged notes win (the track's overlap rule) and the live
    /// preview of that in the engine ends.
    fn finish_drag(&self, winners: &[u32]) {
        self.s.arrangement.update(|a| {
            if let Some((cid, _)) = a.editing_notes.take() {
                if let Some(c) = a.clip_mut(cid) {
                    let mut next = c.next_note_id;
                    notes::resolve(true, &mut c.notes, winners, &mut next);
                    c.next_note_id = next;
                }
            }
        });
        // Notes removed by the rule leave the selection.
        let Some(cid) = self.s.piano.with_untracked(|p| p.clip) else { return };
        let alive: Vec<u32> = self
            .s
            .arrangement
            .with_untracked(|a| a.clip(cid).map(|c| c.notes.iter().map(|n| n.id).collect()))
            .unwrap_or_default();
        self.s.piano.update(|p| p.sel.retain(|id| alive.contains(id)));
    }

    fn update_hover(&mut self, cx: &mut EventContext) {
        let Some((cid, lane, _, _, p)) = self.open() else { return };
        let (x, y) = Self::local(cx);
        let m = self.map(cx, lane, &p);
        let hhot = m.on_hbar(x, y) && !m.on_vbar(x, y);
        if hhot != self.hbar_hot {
            self.hbar_hot = hhot;
            cx.needs_redraw();
        }
        // The horizontal bar's band lies over the bottom row: the row's
        // read-out still shows there (a note under it also wins a press).
        let hot = m.on_vbar(x, y);
        if hot != self.bar_hot {
            self.bar_hot = hot;
            cx.needs_redraw();
        }
        let in_rows = y >= m.geo.grid_y0 && y < m.geo.grid_y1 && !hot;
        let row = if in_rows { m.row_at(y) } else { None };
        if row != self.hover_row {
            self.hover_row = row;
            cx.needs_redraw();
            let text = row.map(|r| hover_text(m.kind, r, self.chan(TrackIx(lane)), self.s)).unwrap_or_default();
            self.s.piano.update(|p| p.hover = text);
        }
        let hit = if in_rows && x >= m.geo.grid_x0 { self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| Self::hit_note(c, &m, x, y))) } else { None };
        let zone = hit.map(|h| h.1);
        self.hover_zone = zone;
        // A note outside the scale says so on hover (MT9, spec §3.2).
        let help = hit.and_then(|(id, _)| self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| outside_words(a, c, id))));
        if help != self.scale_help {
            match (&help, self.scale_help.take()) {
                (Some(h), _) => cx.emit(AppEvent::HoverHelp(h.clone())),
                (None, Some(old)) => cx.emit(AppEvent::HoverHelpEnd(old)),
                (None, None) => {}
            }
            self.scale_help = help;
        }
        // The ruler (BA2): the zoom cursor and its hover help, as the
        // arrangement's ruler.
        // PH1: over the scrub area, its own cursor (CU1: the speaker) and help.
        let on_ruler = y >= 0.0 && y < m.geo.grid_y0 && x >= m.geo.grid_x0;
        let clip_start = self.s.arrangement.with_untracked(|a| a.clip(cid).map_or(0, |c| c.start_ticks));
        let hot = on_ruler.then(|| self.scrub_at(&m, clip_start, x, y));
        if hot != self.ruler_hot {
            self.ruler_hot = hot;
            cx.emit(AppEvent::HoverHelp(match hot {
                Some(true) => SCRUB_HELP.into(),
                Some(false) => RULER_HELP.into(),
                None => String::new(),
            }));
        }
        // PH1, CU1: over the scrub area, its own cursor, Live's speaker.
        if hot == Some(true) {
            return self.show_speaker(cx);
        }
        let icon = match zone {
            _ if on_ruler => CursorIcon::ZoomIn,
            Some(Zone::Left | Zone::Right) => CursorIcon::EwResize,
            Some(Zone::Body) => CursorIcon::Grab,
            None => CursorIcon::Default,
        };
        self.set_cursor(cx, icon);
    }

    /// One step of the edge auto-scroll (F16): while a note drag is held at
    /// the grid's top or bottom, the rows scroll that way and the notes
    /// follow; anything else stops the timer.
    fn edge_scroll(&mut self, cx: &mut EventContext, secs: f32) {
        let Some((_, lane, _, _, p)) = self.open() else { return };
        let (_, y) = Self::local(cx);
        let m = self.map(cx, lane, &p);
        let rate = edge_rate(y, &m.geo);
        if !matches!(self.drag, Some(Drag::Move { moved: true, .. })) || rate == 0.0 {
            cx.stop_timer(self.edge_timer);
            return;
        }
        let top = (m.top + rate * secs).clamp(0.0, m.max_top);
        if top != m.top {
            self.set_top(top, &m);
            self.on_drag(cx);
            cx.needs_redraw();
        }
    }

    /// Scrolls the rows so `top` rows are above the grid, kept within the
    /// rows (no blank space past the highest or lowest note).
    fn set_top(&self, top: f32, m: &Map) {
        let top = top.clamp(0.0, m.max_top);
        self.s.piano.update(|p| {
            p.top = top;
            p.centre_row = None;
        });
        self.dev_scroll(m.max_top);
    }

    /// Scrolls time to `ticks`, inside the limits.
    fn set_scroll(&self, ticks: f64, clip_len: u32) {
        self.s.piano.update(|p| {
            p.scroll_ticks = ticks;
            p.settle_time(clip_len);
        });
        self.dev_scroll(-1.0);
    }

    /// Rows taller or shorter by `steps` 4 px steps, keeping the row under
    /// `y` (the pointer) where it is (BA2, PR-21).
    fn zoom_rows(&self, cx: &EventContext, lane: usize, steps: i32, y: f32) {
        let p = self.s.piano.get_untracked();
        let m = self.map(cx, lane, &p);
        if !matches!(m.kind, RowKind::Piano { .. }) {
            return;
        }
        let gy = (y - m.geo.grid_y0).clamp(0.0, m.geo.grid_y1 - m.geo.grid_y0);
        let under = gy / m.row_h + m.top;
        let row_h = (m.row_h + steps as f32 * PianoState::ROW_H_STEP).clamp(PianoState::ROW_H_MIN, PianoState::ROW_H_MAX);
        self.s.piano.update(|p| {
            p.row_h = row_h;
            p.centre_row = None;
        });
        let p = self.s.piano.get_untracked();
        let m2 = self.map(cx, lane, &p);
        self.set_top(under - gy / m2.row_h, &m2);
    }

    /// Fits the rows to the clip's notes (H; Live's Fit Content to View
    /// Height): the tallest row step at which they all show, centred. With
    /// no notes, the whole range at the smallest step.
    fn fit_rows(&self, cx: &EventContext, lane: usize) {
        let p = self.s.piano.get_untracked();
        let m = self.map(cx, lane, &p);
        let span = p.clip.and_then(|cid| self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| note_rows(c, m.kind))));
        let grid_h = m.geo.grid_y1 - m.geo.grid_y0;
        let (lo, hi) = span.unwrap_or((m.lo, m.hi));
        // One spare row above and below the notes.
        let need = (hi - lo + 3) as f32;
        let fit = ((grid_h / need) / PianoState::ROW_H_STEP).floor() * PianoState::ROW_H_STEP;
        let row_h = if span.is_some() { fit.clamp(PianoState::ROW_H_MIN, PianoState::ROW_H_MAX) } else { PianoState::ROW_H_MIN };
        self.s.piano.update(|p| {
            p.row_h = row_h;
            p.centre_row = Some((lo + hi) / 2);
        });
        // Settle the centring into `top`, so the next scroll starts there.
        let p = self.s.piano.get_untracked();
        let m2 = self.map(cx, lane, &p);
        self.set_top(m2.top, &m2);
    }

    /// Dev: where the view is (the real-input proof reads it).
    fn dev_scroll(&self, max_top: f32) {
        if crate::dev::enabled() {
            let p = self.s.piano.get_untracked();
            eprintln!("dev: piano scroll top {:.2} max {max_top:.2} ticks {:.1} px_per_bar {:.1} row_h {:.0}", p.top, p.scroll_ticks, p.px_per_tick * TICKS_PER_BAR as f64, p.row_h);
        }
    }

    fn show_speaker(&mut self, cx: &mut EventContext) {
        if !self.speaker {
            self.speaker = true;
            crate::scrub_cursor::show(cx);
        }
    }

    fn set_cursor(&mut self, cx: &mut EventContext, icon: CursorIcon) {
        if self.cursor != icon || self.speaker {
            self.cursor = icon;
            self.speaker = false;
            cx.emit(WindowEvent::SetCursor(icon));
        }
    }

    /// P1 / P2 (R1, R2): a double-click on a note deletes it; on empty grid
    /// space it adds a note one grid step long, at the grid line before the
    /// pointer (the length is ours: the manual doesn't say, R3).
    fn double_click(&mut self, cx: &mut EventContext, cid: u32, lane: usize, m: &Map) {
        let (x, y) = Self::local(cx);
        let hit = self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| Self::hit_note(c, m, x, y)));
        // Dev: what a double-click in the grid found (T41: which view got it,
        // where, and the note it hit, if any).
        if crate::dev::enabled() {
            let notes = self.s.arrangement.with_untracked(|a| a.clip(cid).map(|c| c.notes.len()).unwrap_or(0));
            eprintln!("dev: piano double-click {:?} at {x:.1} {y:.1} row {:?} tick {:.0}: hit {hit:?} of {notes} notes", cx.current(), m.row_at(y), m.tick_at(x));
        }
        if let Some((id, _)) = hit {
            self.edit(cid, |c| notes::delete(&mut c.notes, &[id]));
            self.s.piano.update(|p| p.sel.retain(|s| *s != id));
            cx.emit(AppEvent::Commit);
            return;
        }
        let Some((_, _, _, clip_len, p)) = self.open() else { return };
        let Some(row) = m.row_at(y).filter(|r| m.kind.playable_row(*r)) else { return };
        let t = m.tick_at(x).floor() as i64;
        let start = if input::bypass_snap(cx.modifiers()) { t } else { p.grid.floor(t) };
        if start < 0 || start >= clip_len as i64 {
            return;
        }
        let start = start as u32;
        let pitch = m.kind.pitch_of(row);
        let len = p.grid.ticks().min(clip_len - start).max(1);
        let id = self.edit(cid, |c| {
            let mut next = c.next_note_id;
            let id = notes::add(&mut c.notes, &mut next, start, len, pitch);
            c.next_note_id = next;
            id
        });
        if let Some(id) = id {
            self.set_sel(vec![id]);
            Self::audition(cx, lane, Some(pitch), None);
            Self::audition(cx, lane, None, None);
            cx.emit(AppEvent::Commit);
        }
    }

    /// Right-click on a note selects it (if it isn't already). Returns
    /// whether the click was on a note.
    /// Shift+F10 or the Menu key (MN-13, FX3): the notes' menu at the first
    /// selected note (a little inside it), else the grid's at its top-left.
    fn key_menu(&mut self, cx: &mut EventContext) {
        let Some((cid, lane, _, _, p)) = self.open() else { return };
        let b = cx.bounds();
        let s = cx.scale_factor();
        if b.w <= 0.0 || b.h <= 0.0 {
            return;
        }
        let m = self.map(cx, lane, &p);
        let first = self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| c.notes.iter().filter(|n| p.sel.contains(&n.id)).min_by_key(|n| (n.start, n.pitch)).map(|n| (n.start, n.pitch))));
        let (x, y) = match first {
            Some((start, pitch)) => (m.x_of(start as f64) + SP_2, m.y_of_row(m.kind.row_of(pitch)) + m.row_h * 0.5),
            None => (m.geo.grid_x0 + SP_2, m.geo.grid_y0 + SP_2),
        };
        let x = x.clamp(m.geo.grid_x0, m.geo.w.max(m.geo.grid_x0));
        let y = y.clamp(m.geo.grid_y0, m.geo.grid_y1);
        cx.emit(AppEvent::ContextMenu(crate::edit::MenuSite::Piano(first.is_some()), b.x / s + x, b.y / s + y));
    }

    fn select_under(&mut self, cx: &mut EventContext) -> bool {
        let Some((cid, lane, _, _, p)) = self.open() else { return false };
        let (x, y) = Self::local(cx);
        let m = self.map(cx, lane, &p);
        let hit = self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| Self::hit_note(c, &m, x, y)));
        match hit {
            Some((id, _)) => {
                if !p.sel.contains(&id) {
                    self.set_sel(vec![id]);
                }
                true
            }
            None => false,
        }
    }

    /// Z / X / + / − (P11, R75); W (BA2). Z: the selected notes (or the
    /// whole clip); X: back one zoom, then the whole clip; W: all the notes
    /// (Live's Fit Content to View Width), or the whole clip. Every result
    /// stays inside the time limits (`PianoState::settle_time`).
    fn zoom(&mut self, action: Action, clip_len: u32, sel_span: Option<(u32, u32)>, all_span: Option<(u32, u32)>) {
        self.s.piano.update(|p| {
            let w = p.width_px.max(64.0) as f64;
            let fit = |p: &mut PianoState, a: u32, b: u32| {
                let span = (b.max(a + 1) - a) as f64 * 1.08;
                let (lo, hi) = p.ppt_range(clip_len);
                p.px_per_tick = (w / span).clamp(lo, hi);
                p.scroll_ticks = a as f64 - span * 0.04;
            };
            match action {
                Action::ZoomIn | Action::ZoomOut => {
                    let f = if action == Action::ZoomIn { 1.25 } else { 0.8 };
                    let centre = p.scroll_ticks + w * 0.5 / p.px_per_tick;
                    let (lo, hi) = p.ppt_range(clip_len);
                    p.px_per_tick = (p.px_per_tick * f).clamp(lo, hi);
                    p.scroll_ticks = centre - w * 0.5 / p.px_per_tick;
                }
                Action::ZoomToSelection => {
                    p.zoom_back.push((p.px_per_tick, p.scroll_ticks));
                    let (a, b) = sel_span.unwrap_or((0, clip_len));
                    fit(p, a, b);
                }
                Action::FitWidth => {
                    p.zoom_back.push((p.px_per_tick, p.scroll_ticks));
                    let (a, b) = all_span.unwrap_or((0, clip_len));
                    fit(p, a, b);
                }
                _ => match p.zoom_back.pop() {
                    Some((ppt, sc)) => {
                        p.px_per_tick = ppt;
                        p.scroll_ticks = sc;
                    }
                    None => fit(p, 0, clip_len),
                },
            }
            p.settle_time(clip_len);
        });
        if crate::dev::enabled() {
            let p = self.s.piano.get_untracked();
            eprintln!("dev: piano zoom {action:?} px_per_bar {:.1} ticks {:.1}", p.px_per_tick * TICKS_PER_BAR as f64, p.scroll_ticks);
        }
    }

    /// After a key moved the view: the hovered row and the read-out follow
    /// the pointer, if it is over the piano roll.
    fn hover_after_key(&mut self, cx: &mut EventContext) {
        let b = cx.bounds();
        let (mx, my) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
        if mx >= b.x && mx < b.x + b.w && my >= b.y && my < b.y + b.h {
            self.update_hover(cx);
        }
    }

    /// Page Up / Down: an octave; with Shift, one row; with Ctrl / Cmd,
    /// time by a screen (Live's Scroll Editor keys; BA2, PR-14–16).
    fn page(&self, cx: &EventContext, lane: usize, clip_len: u32, action: Action) {
        let p = self.s.piano.get_untracked();
        let m = self.map(cx, lane, &p);
        let rows = match action {
            Action::PageOctaveUp => -(m.kind.octave_rows() as f32),
            Action::PageOctaveDown => m.kind.octave_rows() as f32,
            Action::PageRowUp => -1.0,
            Action::PageRowDown => 1.0,
            _ => 0.0,
        };
        if rows != 0.0 {
            self.set_top(m.top + rows, &m);
            return;
        }
        let dir = if action == Action::PageTimeRight { 1.0 } else { -1.0 };
        self.s.piano.update(|p| {
            p.scroll_ticks += dir * p.visible_ticks() * 0.9;
            p.settle_time(clip_len);
        });
        self.dev_scroll(m.max_top);
    }

    /// A key while the piano roll has focus, through the shortcut table
    /// (F-30). Esc and the app-wide keys bubble up to the app.
    fn on_key(&mut self, cx: &mut EventContext, code: Code, key: Option<&Key>) -> bool {
        // A dialog is open: the root's `Ctx::Modal` rule (MC-D9).
        if self.s.dialog_open() {
            return false;
        }
        let mods = *cx.modifiers();
        // The logical key too: the physical code can be unidentified
        // (remote desktop, injected input).
        let logical_delete = matches!(key, Some(Key::Delete | Key::Backspace)) && !input::command(&mods);
        let action = if logical_delete { Some(Action::Delete) } else { shortcuts::lookup(code, &mods, Ctx::PianoRoll) };
        match action {
            Some(a) => self.run(cx, a),
            None => false,
        }
    }

    /// Runs a piano-roll edit command (a key, or the Edit menu).
    fn run(&mut self, cx: &mut EventContext, action: Action) -> bool {
        let Some((cid, lane, clip_start, clip_len, p)) = self.open() else { return false };
        let kind = RowKind::for_lane(self.chan(TrackIx(lane)).0);
        let _rule = notes::rule_scope(true);
        let _ = self.poly(lane);
        let sel = p.sel.clone();
        match action {
            Action::Delete => {
                self.edit(cid, |c| notes::delete(&mut c.notes, &sel));
                self.set_sel(Vec::new());
            }
            Action::SelectAll => {
                let all = self
                    .s
                    .arrangement
                    .with_untracked(|a| a.clip(cid).map(|c| c.audible_notes().map(|n| n.id).collect()))
                    .unwrap_or_default();
                self.set_sel(all);
                return true;
            }
            Action::Duplicate => {
                let new = self.edit(cid, |c| {
                    let mut next = c.next_note_id;
                    let ids = notes::duplicate_right(&mut c.notes, &mut next, &sel, kind);
                    c.next_note_id = next;
                    ids
                });
                self.set_sel(new.unwrap_or_default());
            }
            Action::Copy => {
                cx.emit(AppEvent::CopyNotes { cut: false });
                return true;
            }
            Action::Cut => cx.emit(AppEvent::CopyNotes { cut: true }),
            Action::Paste => cx.emit(AppEvent::PasteNotes),
            // Cmd+U (UX.md decision 3; Q is retired).
            Action::Quantize => {
                self.edit(cid, |c| {
                    let mut next = c.next_note_id;
                    notes::quantize(&mut c.notes, &sel, p.grid, &mut next);
                    c.next_note_id = next;
                });
            }
            Action::TransposeUp | Action::TransposeDown | Action::OctaveUp | Action::OctaveDown => {
                let dir = if matches!(action, Action::TransposeUp | Action::OctaveUp) { 1 } else { -1 };
                let step = if matches!(action, Action::OctaveUp | Action::OctaveDown) { kind.octave_rows() } else { 1 };
                self.edit(cid, |c| {
                    let mut next = c.next_note_id;
                    notes::transpose(&mut c.notes, &sel, dir * step, kind, &mut next);
                    c.next_note_id = next;
                });
            }
            Action::Shorten | Action::Lengthen => {
                let dt = p.grid.ticks() as i64 * if action == Action::Lengthen { 1 } else { -1 };
                let min = p.grid.ticks().min(MIN_NOTE_TICKS.max(1));
                self.edit(cid, |c| {
                    let mut next = c.next_note_id;
                    notes::resize(&mut c.notes, &sel, dt, min, &mut next);
                    c.next_note_id = next;
                });
            }
            Action::Split => {
                if sel.is_empty() {
                    cx.emit(AppEvent::Status(crate::edit::WHY_NO_NOTES.into()));
                    return true;
                }
                let pieces = self.edit(cid, |c| {
                    let mut next = c.next_note_id;
                    let v = notes::chop(&mut c.notes, &sel, p.grid.ticks(), &mut next);
                    c.next_note_id = next;
                    v
                });
                self.set_sel(pieces.unwrap_or_default());
            }
            Action::Consolidate => {
                let keep = self.edit(cid, |c| notes::join(&mut c.notes, &sel));
                self.set_sel(keep.unwrap_or_default());
            }
            Action::PrevNote | Action::NextNote => {
                let n = self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| notes::neighbour(&c.notes, &sel, action == Action::NextNote, c.len_ticks)));
                if let Some(id) = n {
                    self.set_sel(vec![id]);
                    if let Some(pitch) = self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| c.notes.iter().find(|n| n.id == id).map(|n| n.pitch))) {
                        Self::audition(cx, lane, Some(pitch), None);
                        Self::audition(cx, lane, None, None);
                    }
                }
                return true;
            }
            Action::ZoomIn | Action::ZoomOut | Action::ZoomToSelection | Action::ZoomBack | Action::FitWidth => {
                let (span, all) = self.s.arrangement.with_untracked(|a| {
                    a.clip(cid).map_or((None, None), |c| {
                        let ids: Vec<u32> = c.audible_notes().map(|n| n.id).collect();
                        (notes::span(&c.notes, &sel), notes::span(&c.notes, &ids))
                    })
                });
                self.zoom(action, clip_len, span, all);
                self.hover_after_key(cx);
                return true;
            }
            Action::FitHeight => {
                self.fit_rows(cx, lane);
                self.hover_after_key(cx);
                return true;
            }
            Action::PageOctaveUp | Action::PageOctaveDown | Action::PageRowUp | Action::PageRowDown | Action::PageTimeLeft | Action::PageTimeRight => {
                self.page(cx, lane, clip_len, action);
                self.hover_after_key(cx);
                return true;
            }
            Action::GridNarrow | Action::GridWiden | Action::GridTriplet => {
                self.s.piano.update(|p| p.grid = p.grid.step(action));
                cx.emit(AppEvent::Status(format!("Piano-roll grid: {}", self.s.piano.with_untracked(|p| p.grid.label()))));
                return true;
            }
            Action::GridSnap | Action::GridAdaptive => {
                let alt = if shortcuts::MACOS { "Cmd" } else { "Alt" };
                cx.emit(AppEvent::Status(format!("The piano roll's grid is always on and fixed: hold {alt} while dragging to place freely.")));
                return true;
            }
            Action::NudgeLeft | Action::NudgeRight => {
                let dir: i64 = if action == Action::NudgeRight { 1 } else { -1 };
                self.edit(cid, |c| {
                    let mut next = c.next_note_id;
                    // The selection's end (BA2, PR-50: was its last start, so
                    // → pushed the last note's tail past the clip's end).
                    let max = c.notes.iter().filter(|n| sel.contains(&n.id)).map(|n| n.end()).max().unwrap_or(0) as i64;
                    let dt = dir * p.grid.ticks() as i64;
                    // Don't push notes past the clip end (they'd be cut or vanish).
                    if dir < 0 || max + dt <= clip_len as i64 {
                        notes::nudge(&mut c.notes, &sel, dt, &mut next);
                    }
                    c.next_note_id = next;
                });
            }
            _ => return false,
        }
        let _ = clip_start;
        // Notes removed by the rule leave the selection.
        let alive: Vec<u32> = self
            .s
            .arrangement
            .with_untracked(|a| a.clip(cid).map(|c| c.notes.iter().map(|n| n.id).collect()))
            .unwrap_or_default();
        self.s.piano.update(|p| p.sel.retain(|id| alive.contains(id)));
        cx.emit(AppEvent::Commit);
        true
    }
}

/// Volume (0..=15) for a pointer y in the volume lane.
fn volume_at(y: f32, v0: f32, v1: f32) -> u8 {
    let t = 1.0 - ((y - v0 - 4.0) / (v1 - v0 - 8.0)).clamp(0.0, 1.0);
    (t * notes::MAX_VOLUME as f32).round() as u8
}

/// The hover line for note `id` of clip `c` when it is outside the scale
/// the clip is drawn in (MT9, spec §3.2): "G#4 is outside A Minor."
fn outside_words(a: &crate::state::Arrangement, c: &Clip, id: u32) -> Option<String> {
    let kind = RowKind::for_lane(a.lanes.get(c.lane)?.layout_chan().0);
    let k = a.scale_of(c).filter(|&k| piano_rows(kind) && super::scale_menu::lights(k))?;
    let n = c.notes.iter().find(|n| n.id == id)?;
    (!scales::contains(k, n.pitch)).then(|| format!("{} is outside {}.", notes::note_name(n.pitch), k.name()))
}

/// The hover read-out for a row: note name, period, tuning error.
fn hover_text(kind: RowKind, row: u32, chan: Chan, s: Signals) -> String {
    match kind {
        RowKind::Piano { .. } => {
            let name = notes::note_name(kind.pitch_of(row));
            match kind.tuning(row) {
                Some((cents, t)) => format!("{name}   period {t}   {cents:+.1} cents"),
                None => format!("{name}   not playable on this voice"),
            }
        }
        RowKind::Noise => {
            let fixed = s.dials.with_untracked(|d| d.get(1).copied()).unwrap_or(-1.0);
            let note = if chan == Chan(chip::driver::LANE_NOISE) && fixed >= 0.0 { "   (the Period control overrides the row)" } else { "" };
            let names = s.arrangement.with_untracked(|a| {
                let inst = s.piano.with_untracked(|p| p.clip).and_then(|cid| a.clip(cid)).and_then(|c| a.instruments.get(a.instruments.id_for(c)));
                notes::noise_row_names(inst)
            });
            let name = names.get(row as usize).cloned().unwrap_or_default();
            format!("{name}   noise period index {}{note}", 15 - row)
        }
        RowKind::Dpcm => {
            let names = s.arrangement.with_untracked(|a| notes::dpcm_row_names(&a.samples));
            format!("{} (sample {row})", names[(row as usize).min(names.len() - 1)])
        }
    }
}

impl View for PianoRoll {
    fn element(&self) -> Option<&'static str> {
        Some("pianoroll")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|e: &EdgeScroll, meta| {
            meta.consume();
            self.edge_scroll(cx, e.0);
        });
        event.map(|k: &crate::edit::KeyMenu, _| {
            if k.0 == Ctx::PianoRoll {
                self.key_menu(cx);
            }
        });
        // A clip just opened fits its length to the grid's width (F9), and
        // its rows shrink if its notes would not all show (never below the
        // smallest row step); the centring below then centres them.
        if self.s.piano.with_untracked(|p| p.fit_pending) && cx.bounds().w > 0.0 && cx.bounds().h > 0.0 {
            if let Some((cid, lane, _, clip_len, p)) = self.open() {
                let grid_w = cx.bounds().w / cx.scale_factor() - KEYS_W;
                let m = self.map(cx, lane, &p);
                let span = self.s.arrangement.with_untracked(|a| a.clip(cid).and_then(|c| note_rows(c, m.kind)));
                let grid_h = m.geo.grid_y1 - m.geo.grid_y0;
                self.s.piano.update(|p| {
                    p.fit_clip(clip_len, grid_w);
                    p.fit_pending = false;
                    if let (RowKind::Piano { .. }, Some((lo, hi))) = (m.kind, span) {
                        p.row_h = open_row_h(p.row_h, grid_h, hi - lo + 1);
                    }
                });
            }
        }
        // A pending centring (a clip just opened) becomes the stored scroll
        // as soon as the view has its size, so what is stored is what shows.
        if self.s.piano.with_untracked(|p| p.centre_row.is_some()) && cx.bounds().h > 0.0 {
            if let Some((_, lane, _, _, p)) = self.open() {
                let m = self.map(cx, lane, &p);
                self.s.piano.update(|p| {
                    p.top = m.top;
                    p.centre_row = None;
                });
            }
        }
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                cx.emit(AppEvent::EditorFocus(Ctx::PianoRoll));
                self.on_press(cx);
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                // Double-click on a volume bar: back to the channel default.
                if let Some((cid, lane, _, _, p)) = self.open() {
                    let (x, y) = Self::local(cx);
                    let m = self.map(cx, lane, &p);
                    if m.geo.vol.is_some_and(|(v0, _)| y >= v0) {
                        let t = m.tick_at(x);
                        let hit = self.s.arrangement.with_untracked(|a| {
                            a.clip(cid).and_then(|c| {
                                c.notes.iter().find(|n| t >= n.start as f64 && t < n.end() as f64).map(|n| n.id)
                            })
                        });
                        if let Some(id) = hit {
                            let targets = if p.sel.contains(&id) { p.sel.clone() } else { vec![id] };
                            self.edit(cid, |c| notes::set_volume(&mut c.notes, &targets, None));
                            cx.emit(AppEvent::Commit);
                        }
                    } else if y < m.geo.grid_y0 && x >= m.geo.grid_x0 && !cx.modifiers().shift() && !super::ruler::in_scrub_band(y, m.geo.grid_y0) {
                        // BA2, PR-24: a double-click on the ruler zooms to the
                        // selected notes, or the whole clip (X goes back).
                        self.drag = None;
                        self.run(cx, Action::ZoomToSelection);
                    } else if p.draw || y < m.geo.grid_y0 || x < m.geo.grid_x0 || m.on_vbar(x, y) || m.on_hbar(x, y) {
                        // Draw Mode, the ruler, the keys and the scroll bar: a
                        // double-click acts as a press.
                        self.on_press(cx);
                    } else {
                        self.double_click(cx, cid, lane, &m);
                    }
                }
                meta.consume();
            }
            WindowEvent::MouseDown(MouseButton::Right) => {
                cx.emit(AppEvent::EditorFocus(Ctx::PianoRoll));
                cx.focus();
                let on_note = self.select_under(cx);
                let s = cx.scale_factor();
                cx.emit(AppEvent::ContextMenu(crate::edit::MenuSite::Piano(on_note), cx.mouse().cursor_x / s, cx.mouse().cursor_y / s));
                meta.consume();
            }
            WindowEvent::MouseMove(..) => {
                if self.drag.is_some() {
                    self.on_drag(cx);
                    cx.needs_redraw();
                } else {
                    self.update_hover(cx);
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) => {
                self.on_release(cx);
                self.update_hover(cx);
                cx.needs_redraw();
            }
            WindowEvent::MouseLeave if self.drag.is_none() => {
                self.hover_row = None;
                self.bar_hot = false;
                self.hbar_hot = false;
                if self.ruler_hot.is_some() {
                    self.ruler_hot = None;
                    cx.emit(AppEvent::HoverHelp(String::new()));
                }
                if let Some(old) = self.scale_help.take() {
                    cx.emit(AppEvent::HoverHelpEnd(old));
                }
                self.s.piano.update(|p| p.hover.clear());
                self.set_cursor(cx, CursorIcon::Default);
                cx.needs_redraw();
            }
            WindowEvent::GeometryChanged(_) => {
                let b = cx.bounds();
                let w = b.w / cx.scale_factor() - KEYS_W;
                self.s.piano.update(|p| p.width_px = w);
                // The scenario harness finds the piano roll by this line.
                if crate::dev::enabled() {
                    eprintln!("dev: piano roll bounds {:.0} {:.0} {:.0} {:.0} scale {:.2}", b.x, b.y, b.w, b.h, cx.scale_factor());
                }
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) => {
                let (x, y) = Self::local(cx);
                let d = input::Scroll::of(we, cx.scale_factor());
                if let (Some((_, lane, _, clip_len, p)), Some(d)) = (self.open(), d) {
                    let m = self.map(cx, lane, &p);
                    match wheel(d, m.row_h, cx.modifiers()) {
                        Wheel::Zoom(notches) => self.s.piano.update(|p| {
                            // Zoom around the pointer.
                            let gx = (x - KEYS_W).max(0.0) as f64;
                            let anchor = p.scroll_ticks + gx / p.px_per_tick;
                            let (lo, hi) = p.ppt_range(clip_len);
                            p.px_per_tick = (p.px_per_tick * 1.15f64.powf(notches as f64)).clamp(lo, hi);
                            p.scroll_ticks = anchor - gx / p.px_per_tick;
                            p.settle_time(clip_len);
                        }),
                        Wheel::RowZoom(notches) => {
                            let steps = self.row_steps.steps(notches);
                            if steps != 0 {
                                self.zoom_rows(cx, lane, steps, y);
                            }
                        }
                        Wheel::Scroll { rows, px } => self.s.piano.update(|p| {
                            // Start from the rows shown (a centred or taller view).
                            p.top = (m.top + rows).clamp(0.0, m.max_top);
                            p.centre_row = None;
                            p.scroll_ticks += px / p.px_per_tick;
                            p.settle_time(clip_len);
                        }),
                    }
                    let max_top = self.map(cx, lane, &self.s.piano.get_untracked()).max_top;
                    self.dev_scroll(max_top);
                }
                self.update_hover(cx);
                meta.consume();
            }
            WindowEvent::KeyDown(code, key)
                if !self.s.menu_open() && self.on_key(cx, *code, key.as_ref()) => {
                    meta.consume();
                }
            _ => {}
        });
        // The Edit menu, while the piano roll is the active editor.
        event.map(|c: &crate::PianoCmd, _| {
            self.run(cx, c.0);
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::PianoRoll);
        let p = self.s.piano.get_untracked();
        let Some(cid) = p.clip else { return };
        let b = cx.bounds();
        let s = cx.scale_factor();
        let rect: vg::Rect = b.into();
        let (playhead, playing) = self.s.transport.with_untracked(|t| (t.playhead_ticks, t.playing));

        canvas.save();
        canvas.clip_rect(rect, None, None);
        self.s.arrangement.with_untracked(|a| {
            let Some(c) = a.clip(cid) else { return };
            let lane = c.lane;
            let color = a.lanes[lane].color;
            let chan = a.lanes[lane].layout_chan();
            let kind = RowKind::for_lane(chan.0);
            let m = Map::new(&p, Geo::new(b.w / s, b.h / s, chan), kind, note_rows(c, kind), c.len_ticks);
            let px = |v: f32| v * s;
            // The scale the rows and notes show (MT9; spec §3.2): the clip's
            // own, else the song's; never on drum and sample rows (§3.6).
            // Chromatic draws as no scale (d-2026-12-10-58).
            let scale_key = if matches!(kind, RowKind::Piano { .. }) { a.scale_of(c).filter(|&k| super::scale_menu::lights(k)) } else { None };

            let checked = self.s.checked.get_untracked();
            // The Studio side shows no marks (spec §2, SN4 job 2).
            let marked = if super::chrome::marks_shown(&self.s) { checked.marked_notes(cid) } else { &[] };
            let dragged: &[u32] = a.editing_notes.as_ref().filter(|(id, _)| *id == c.id).map_or(&[], |(_, ids)| ids.as_slice());
            // Named rows: the DPCM samples, the noise part's drums (MS3, F4).
            let row_names: Vec<String> = match kind {
                RowKind::Dpcm => notes::dpcm_row_names(&a.samples).to_vec(),
                RowKind::Noise => notes::noise_row_names(a.instruments.get(a.instruments.id_for(c))),
                RowKind::Piano { .. } => Vec::new(),
            };
            // Retained layer: everything but the playhead, hover, marquee and dragged notes.
            let key = {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for v in [rect.left, rect.top, rect.width(), rect.height(), s, m.row_h, m.top] {
                    v.to_bits().hash(&mut h);
                }
                (m.ppt.to_bits(), m.scroll.to_bits(), c.id, &p.sel, p.grid.ticks(), p.lane_volume).hash(&mut h);
                if dragged.is_empty() {
                    c.rev.0.hash(&mut h);
                } else {
                    // During a note drag only the dragged notes move: key on the
                    // others, so the layer is reused while they are drawn live.
                    dragged.hash(&mut h);
                    c.len_ticks.hash(&mut h);
                    for n in c.notes.iter().filter(|n| !dragged.contains(&n.id)) {
                        (n.id, n.start, n.len, n.pitch, n.volume).hash(&mut h);
                    }
                }
                // Sample and drum names label the DPCM and noise rows.
                row_names.hash(&mut h);
                marked.hash(&mut h);
                // The ruler's bars and the bar lines are the meter map's (MT2).
                (c.start_ticks, crate::snap::meter_key(&a.meter)).hash(&mut h);
                // The scale lights rows and outlines notes (MT9).
                scale_key.map(|k| (k.root, k.scale.key)).hash(&mut h);
                h.finish()
            };
            let mut layer = self.layer.borrow_mut();
            if layer.image.is_none() || layer.key != key {
                layer.image = None;
                let (w, hgt) = (rect.width().ceil() as i32, rect.height().ceil() as i32);
                if !layer.surface.as_ref().is_some_and(|sf| sf.width() == w && sf.height() == hgt) {
                    layer.surface = canvas.new_surface(&vg::ImageInfo::new_n32_premul((w, hgt), None), None);
                }
                if let Some(surface) = layer.surface.as_mut() {
                    let lc = surface.canvas();
                    lc.clear(vg::Color::TRANSPARENT);
                    draw_static(lc, s, &m, (c, &a.meter, scale_key), color, &p, &row_names, dragged, marked);
                    layer.image = Some(surface.image_snapshot());
                    layer.key = key;
                }
            }
            if let Some(img) = layer.image.as_ref() {
                canvas.draw_image(img, (rect.left, rect.top), None);
            }
            drop(layer);
            if !dragged.is_empty() {
                canvas.save();
                canvas.translate((rect.left, rect.top));
                draw_notes(canvas, s, &m, (c, scale_key), color, &p, marked, &|id| dragged.contains(&id));
                canvas.restore();
            }

            // Hovered row (keys + a faint band across the grid).
            if let Some(row) = self.hover_row {
                let y = m.y_of_row(row);
                if y + m.row_h > m.geo.grid_y0 && y < m.geo.grid_y1 {
                    let y0 = y.max(m.geo.grid_y0);
                    let y1 = (y + m.row_h).min(m.geo.grid_y1);
                    canvas.draw_rect(
                        vg::Rect::from_ltrb(rect.left, rect.top + px(y0), rect.right, rect.top + px(y1)),
                        &gfx::fill(Rgba::white(0.04)),
                    );
                    canvas.draw_rect(
                        vg::Rect::from_ltrb(rect.left, rect.top + px(y0), rect.left + px(KEYS_W), rect.top + px(y1)),
                        &gfx::fill(NEUTRAL_HI.with_alpha(0.35)),
                    );
                }
            }

            // Marquee.
            if let Some(Drag::Marquee { press, cur, .. }) = &self.drag {
                let r = vg::Rect::from_ltrb(
                    rect.left + px(press.0.min(cur.0)),
                    rect.top + px(press.1.min(cur.1)),
                    rect.left + px(press.0.max(cur.0)),
                    rect.top + px(press.1.max(cur.1)),
                );
                canvas.draw_rect(r, &gfx::fill(NEUTRAL_HI.with_alpha(0.12)));
                canvas.draw_rect(r, &gfx::stroke(NEUTRAL_HI.with_alpha(0.8), s));
            }

            // PH1: the playhead and the start marker as the arrangement draws
            // them: the ruler's marker, a 1 px #E6E6E6 line at 85 % down the
            // notes and the volume lane, and while playing the insert marker
            // (where Space starts) as a 70 % line across the notes.
            let gx0 = rect.left + px(m.geo.grid_x0);
            let x_at = |t: f64| (rect.left + px(m.x_of(t - c.start_ticks as f64))).round();
            let in_clip = |t: f64| t >= c.start_ticks as f64 && t <= c.end_ticks() as f64;
            if playing {
                let ins = a.insert.0 as f64;
                let ix = x_at(ins);
                if in_clip(ins) && ix >= gx0 && ix <= rect.right {
                    canvas.draw_rect(
                        vg::Rect::from_ltrb(ix, rect.top + px(m.geo.grid_y0), ix + s, rect.top + px(m.geo.grid_y1)),
                        &gfx::fill(TEXT_HI.with_alpha(0.7)),
                    );
                }
            }
            let x = x_at(playhead);
            if in_clip(playhead) && x >= gx0 && x <= rect.right {
                canvas.draw_rect(
                    vg::Rect::from_ltrb(x, rect.top + px(m.geo.grid_y0), x + gfx::hairline(s), rect.bottom),
                    &gfx::fill(NEUTRAL_HI.with_alpha(0.85)),
                );
                let mut handle = self.handle.borrow_mut();
                if handle.as_ref().is_none_or(|(hs, _)| *hs != s) {
                    *handle = super::ruler::render_handle(s).map(|img| (s, img));
                }
                if let Some((_, img)) = handle.as_ref() {
                    canvas.save();
                    canvas.clip_rect(vg::Rect::from_ltrb(gx0, rect.top, rect.right, rect.top + px(m.geo.grid_y0)), None, None);
                    super::ruler::draw_handle(canvas, img, x, rect.top, m.geo.grid_y0, s);
                    canvas.restore();
                }
            }

            // The vertical scroll bar, over the grid's right edge.
            if let Some(bar) = m.vbar() {
                let to_px = |x: f32, y: f32, w: f32, h: f32| gfx::snap(vg::Rect::from_xywh(rect.left + px(x), rect.top + px(y), px(w), px(h)));
                let track = to_px(bar.x, bar.track_start, BAR_THICK, bar.track_len);
                let thumb = to_px(bar.x, bar.thumb_start, BAR_THICK, bar.thumb_len);
                let active = matches!(self.drag, Some(Drag::Bar { .. }));
                draw_scroll_bar(canvas, track, thumb, s, active, self.bar_hot);
            }
            if let Some(bar) = m.hbar() {
                let to_px = |x: f32, y: f32, w: f32, h: f32| gfx::snap(vg::Rect::from_xywh(rect.left + px(x), rect.top + px(y), px(w), px(h)));
                let track = to_px(bar.track_start, bar.x, bar.track_len, BAR_THICK);
                let thumb = to_px(bar.thumb_start, bar.x, bar.thumb_len, BAR_THICK);
                let active = matches!(self.drag, Some(Drag::HBar { .. }));
                draw_scroll_bar(canvas, track, thumb, s, active, self.hbar_hot);
            }
        });
        canvas.restore();
    }
}

/// Rows, grid, keys, ruler, notes and volume bars (into the layer; origin =
/// the view's top-left, physical px).
/// `skip`: notes left out (being dragged: drawn live on top, so the layer
/// isn't re-rendered for every pointer move).
#[allow(clippy::too_many_arguments)]
fn draw_static(canvas: &vg::Canvas, s: f32, m: &Map, (c, meter, key): (&Clip, &MeterMap, Option<ScaleKey>), color: Rgba, p: &PianoState, row_names: &[String], skip: &[u32], marked: &[u32]) {
    let g = m.geo;
    let px = |v: f32| v * s;
    let w = px(g.w);
    let (gx0, gy0, gy1) = (px(g.grid_x0), px(g.grid_y0), px(g.grid_y1));
    let kind = m.kind;
    let label_font = gfx::font(Face::Mono, LABEL_PX * s);

    // Background.
    canvas.draw_rect(vg::Rect::from_ltrb(0.0, 0.0, w, px(g.h)), &gfx::fill(BG_INSET.lighten(0.02)));

    // Rows.
    canvas.save();
    canvas.clip_rect(vg::Rect::from_ltrb(0.0, gy0, w, gy1), None, None);
    let first = m.row_at(g.grid_y0).unwrap_or(m.hi);
    let last = m.row_at(g.grid_y1 - 0.01).unwrap_or(m.lo);
    for row in last..=first {
        let y = px(m.y_of_row(row));
        let rh = px(m.row_h);
        let black = matches!(kind, RowKind::Piano { .. }) && is_black_key(kind.pitch_of(row));
        let playable = kind.playable_row(row);
        // With a scale (MT9, spec §3.2): in the scale lighter, the root
        // warm, outside dimmed; the black/white shading is the keys' alone.
        let in_key = key.filter(|_| piano_rows(kind) && playable).map(|k| (scales::contains(k, kind.pitch_of(row)), kind.pitch_of(row) % 12 == k.root));
        let base = match (playable, black, in_key) {
            (false, _, _) => Rgba::hex(0x0C0C0C),
            (true, _, Some((_, true))) => ROW_ROOT,
            (true, _, Some((true, false))) => ROW_IN_SCALE,
            (true, _, Some((false, false))) => ROW_OUT_OF_SCALE,
            (true, true, None) => Rgba::hex(0x171717),
            (true, false, None) => Rgba::hex(0x1E1E1E),
        };
        canvas.draw_rect(vg::Rect::from_xywh(gx0, y, w - gx0, rh), &gfx::fill(base));
        // Row separators; stronger between octaves (B|C) on piano rows.
        // Between two drums on noise rows too (F4).
        let octave = match kind {
            RowKind::Piano { .. } => kind.pitch_of(row).is_multiple_of(12),
            RowKind::Noise => row > 0 && row_names.get(row as usize) != row_names.get(row as usize - 1),
            RowKind::Dpcm => false,
        };
        let line = if octave { Rgba::white(0.08) } else { Rgba::black(0.35) };
        canvas.draw_rect(vg::Rect::from_xywh(gx0, (y + rh - s).round(), w - gx0, s), &gfx::fill(line));
        // Keys / labels.
        let piano = matches!(kind, RowKind::Piano { .. });
        let key_col = match (playable, black) {
            (false, _) => Rgba::hex(0x0F0F0F),
            (true, true) => Rgba::hex(0x242424),
            // Noise / DPCM rows are labels, not keys: dark, light text.
            (true, false) if !piano => Rgba::hex(0x252525),
            (true, false) => Rgba::hex(0xCCCCCC),
        };
        // A key outside the scale at 30 % (spec §3.2), over the column's
        // background.
        let key_col = if matches!(in_key, Some((false, _))) { BG_INSET.lighten(0.02).mix(key_col, KEY_OUT_OF_SCALE) } else { key_col };
        let kx1 = if black { gx0 * 0.62 } else { gx0 - s };
        canvas.draw_rect(vg::Rect::from_ltrb(0.0, y, kx1, y + rh - s), &gfx::fill(key_col));
        // The keys name their Cs; with a scale, the root's keys too (A3,
        // A4; d-2026-12-10-58: the Cs stay).
        let named = match key.filter(|_| piano) {
            Some(k) => kind.pitch_of(row) % 12 == k.root || kind.pitch_of(row).is_multiple_of(12),
            None => kind.pitch_of(row).is_multiple_of(12),
        };
        let label = match kind {
            RowKind::Piano { .. } if named => Some(kind.row_label(row)),
            RowKind::Piano { .. } => None,
            RowKind::Dpcm => row_names.get(row as usize).cloned(),
            // A drum's name, shortened to the column (F4).
            RowKind::Noise => row_names.get(row as usize).map(|n| {
                let room = gx0 - px(6.0) - px(4.0);
                notes::fit_row_name(n, |t| gfx::text_width(&label_font, t) <= room)
            }),
        };
        if let (Some(l), true) = (label, rh >= 8.0 * s) {
            let ink = match (playable, black) {
                // BA2: 4.5:1 or more on the dark key (was half-alpha, about 2:1).
                (false, _) => TEXT_LO,
                (true, false) if piano => Rgba::hex(0x333333),
                _ => TEXT_HI,
            };
            let lx = if piano { gx0 - px(30.0) } else { px(6.0) };
            gfx::draw_text(canvas, &l, lx, gfx::baseline_for_center(&label_font, y + rh * 0.5), &label_font, ink);
        }
    }
    canvas.restore();

    // Vertical grid: bars, beats, grid lines; everything right of the clip end shaded.
    let clip_end_x = px(m.x_of(c.len_ticks as f64));
    let vlines = |top: f32, bottom: f32| {
        let t0 = m.tick_at(g.grid_x0).max(0.0);
        let t1 = m.tick_at(g.w).min(c.len_ticks as f64);
        let step = p.grid.ticks() as f64;
        let grid_px = (step * m.ppt) as f32;
        let beat_px = (PPQ as f64 * m.ppt) as f32;
        let mut t = (t0 / step).floor() * step;
        while t <= t1 {
            let x = px(m.x_of(t)).round();
            // Bars and beats are the song's (F12), as the ruler's numbers:
            // the meter map's bars and its beats (MT2).
            let ti = t.round() as i64 + c.start_ticks as i64;
            let bar = meter.bar_at(ti);
            let (alpha, show) = if ti == bar.start {
                (0.16, true)
            } else if (ti - bar.start) % bar.sig.beat_ticks() as i64 == 0 {
                (0.08, beat_px >= MIN_LINE_GAP)
            } else {
                (0.035, grid_px >= MIN_LINE_GAP)
            };
            if show && x >= gx0 {
                canvas.draw_rect(vg::Rect::from_ltrb(x, top, x + s, bottom), &gfx::fill(Rgba::white(alpha)));
            }
            t += step;
        }
        // Bars even when the grid is too dense to draw.
        if grid_px < MIN_LINE_GAP {
            for (bt, _) in ruler_bars_in(meter, c.start_ticks, t0, t1) {
                let x = px(m.x_of(bt)).round();
                if x >= gx0 {
                    canvas.draw_rect(vg::Rect::from_ltrb(x, top, x + s, bottom), &gfx::fill(Rgba::white(0.16)));
                }
            }
        }
    };
    vlines(gy0, gy1);
    if let Some((v0, v1)) = g.vol {
        canvas.draw_rect(vg::Rect::from_ltrb(gx0, px(v0), w, px(v1)), &gfx::fill(BG_INSET));
        vlines(px(v0), px(v1));
    }
    if clip_end_x < w {
        canvas.draw_rect(vg::Rect::from_ltrb(clip_end_x.max(gx0), gy0, w, px(g.h)), &gfx::fill(Rgba::black(0.45)));
        canvas.draw_rect(vg::Rect::from_ltrb(clip_end_x, 0.0, clip_end_x + s, px(g.h)), &gfx::fill(color.with_alpha(0.7)));
    }

    // Ruler: song bar numbers.
    canvas.draw_rect(vg::Rect::from_ltrb(0.0, 0.0, w, gy0), &gfx::fill(BG_1));
    canvas.draw_rect(vg::Rect::from_ltrb(0.0, gy0 - s, w, gy0), &gfx::fill(LINE));
    {
        let f = gfx::font(Face::MonoMedium, LABEL_PX * s);
        let bar_px = (TICKS_PER_BAR as f64 * m.ppt) as f32;
        let every = if bar_px >= 40.0 { 1 } else if bar_px >= 16.0 { 4 } else { 16 };
        let t0 = m.tick_at(g.grid_x0).max(0.0);
        let first = first_song_bar(meter, c.start_ticks);
        for (bt, bar) in ruler_bars_in(meter, c.start_ticks, t0, m.tick_at(g.w).min(c.len_ticks as f64)) {
            let x = px(m.x_of(bt)).round();
            if (bar - first) % every == 0 && x >= gx0 {
                canvas.draw_rect(vg::Rect::from_ltrb(x, gy0 * 0.45, x + s, gy0), &gfx::fill(TEXT_LO));
                gfx::draw_text(canvas, &bar.to_string(), x + px(3.0), gy0 - px(5.0), &f, TEXT_LO);
            }
        }
    }

    draw_notes(canvas, s, m, (c, key), color, p, marked, &|id| !skip.contains(&id));

    // Keys column divider.
    canvas.draw_rect(vg::Rect::from_ltrb(gx0 - s, 0.0, gx0, px(g.h)), &gfx::fill(LINE));
}

/// The first whole song bar (1-based) at or after a clip's start.
fn first_song_bar(meter: &MeterMap, clip_start: u32) -> i64 {
    let b = meter.bar_at(clip_start as i64);
    if b.start == clip_start as i64 {
        b.number
    } else {
        b.number + 1
    }
}

/// The song's bar lines from clip tick `t0` to `t1` (F12): each one's place
/// in the clip (ticks from its start) and its bar number in the song, so a
/// clip that starts off the bar reads 2, 3, 4 as the arrangement does, not
/// "1.19", "2.19". A 4/4 song's bars ([`ruler_bars_in`]).
#[cfg(test)]
pub(crate) fn ruler_bars(clip_start: u32, t0: f64, t1: f64) -> Vec<(f64, i64)> {
    ruler_bars_in(&MeterMap::default(), clip_start, t0, t1)
}

/// [`ruler_bars`] in a song counted by `meter` (MT2: the arrangement's bars,
/// numbered on through changes).
pub(crate) fn ruler_bars_in(meter: &MeterMap, clip_start: u32, t0: f64, t1: f64) -> Vec<(f64, i64)> {
    let start = clip_start as f64;
    let from = (start + t0.max(0.0)).ceil() as i64;
    let to = (start + t1).floor() as i64;
    meter.bars(from, to + 1).map(|b| (b.start as f64 - start, b.number)).collect()
}

/// The notes and their volume-lane bars, for the notes `keep` accepts
/// (layer-local coordinates).
#[allow(clippy::too_many_arguments)]
fn draw_notes(canvas: &vg::Canvas, s: f32, m: &Map, (c, key): (&Clip, Option<ScaleKey>), color: Rgba, p: &PianoState, marked: &[u32], keep: &dyn Fn(u32) -> bool) {
    let g = m.geo;
    let px = |v: f32| v * s;
    let w = px(g.w);
    let (gx0, gy0, gy1) = (px(g.grid_x0), px(g.grid_y0), px(g.grid_y1));
    let kind = m.kind;
    // Notes (only the ones inside the clip are shown).
    canvas.save();
    canvas.clip_rect(vg::Rect::from_ltrb(gx0, gy0, w, gy1), None, None);
    let lane_vol = p.lane_volume;
    for n in c.audible_notes().filter(|n| keep(n.id)) {
        let row = kind.row_of(n.pitch);
        let y = px(m.y_of_row(row));
        if y > gy1 || y + px(m.row_h) < gy0 {
            continue;
        }
        let x0 = px(m.x_of(n.start as f64));
        let x1 = px(m.x_of(n.end().min(c.len_ticks) as f64));
        if x1 < gx0 || x0 > w {
            continue;
        }
        let selected = p.sel.contains(&n.id);
        let vol = n.volume.unwrap_or(lane_vol) as f32 / notes::MAX_VOLUME as f32;
        // Selection is neutral (G12): the note keeps its colour; a white
        // outline and a faint glow mark it.
        let body = color.mix(Rgba::hex(0x1E1E1E), 0.45 * (1.0 - vol));
        let r = vg::Rect::from_ltrb(x0.round(), (y + s).round(), (x1.round() - s).max(x0.round() + s), (y + px(m.row_h) - s).round());
        // Lit from the top with a gradient stroke, like the clips.
        let rr = gfx::rrect(r, (2.0 * s).min(r.height() * 0.5));
        if selected {
            use crate::theme::palette::{SELECT_GLOW_A, SELECT_GLOW_R};
            gfx::drop_shadow(canvas, &rr, 0.0, 0.0, SELECT_GLOW_R * s, 0.0, Rgba::white(SELECT_GLOW_A));
        }
        canvas.draw_rrect(rr, &gfx::vgrad(r, body.lighten(0.08), body.darken(0.12)));
        let hl = gfx::hairline(s);
        let outside = key.is_some_and(|k| piano_rows(kind) && !scales::contains(k, n.pitch));
        if selected {
            gfx::ring(canvas, &rr, hl, &gfx::fill(crate::theme::palette::SELECT_OUTLINE));
        } else if outside {
            // A note outside the scale keeps its colour and gets a 1 px
            // dashed white outline (MT9; spec §3.2): flagged, never moved.
            // Quieter than a selection's solid white ring and glow
            // (d-2026-12-10-58): half-strength white, short dashes with
            // equal gaps, no glow.
            let mut st = gfx::stroke(Rgba::white(OUTLINE_ALPHA), hl);
            st.set_path_effect(vg::PathEffect::dash(&[3.0 * s, 3.0 * s], 0.0));
            canvas.draw_rrect(rr.with_inset((hl * 0.5, hl * 0.5)), &st);
        } else {
            gfx::ring_vgrad(canvas, &rr, hl, body.lighten(0.35), Rgba::black(0.45));
        }
        // T58: a checker mark is an amber underline (never a dimming); the
        // note keeps its colour and its selection.
        if marked.binary_search(&n.id).is_ok() {
            let h = (2.0 * s).min(r.height() * 0.4);
            canvas.draw_rect(vg::Rect::from_ltrb(r.left + s, r.bottom - h, (r.right - s).max(r.left + 2.0 * s), r.bottom), &gfx::fill(super::chrome::WARN_INK));
        }
    }
    canvas.restore();

    // Volume lane bars.
    if let Some((v0, v1)) = g.vol {
        let (v0, v1) = (px(v0), px(v1));
        canvas.save();
        canvas.clip_rect(vg::Rect::from_ltrb(gx0, v0, w, v1), None, None);
        let inner = |v: f32| v1 - px(4.0) - v * (v1 - v0 - px(8.0));
        for lvl in [0.0, 0.5, 1.0] {
            canvas.draw_rect(vg::Rect::from_ltrb(gx0, inner(lvl).round(), w, inner(lvl).round() + s), &gfx::fill(Rgba::white(0.05)));
        }
        for n in c.audible_notes().filter(|n| keep(n.id)) {
            let x0 = px(m.x_of(n.start as f64)).round();
            let x1 = px(m.x_of(n.end().min(c.len_ticks) as f64));
            if x1 < gx0 || x0 > w {
                continue;
            }
            let bw = (x1 - x0 - s).clamp(2.0 * s, 8.0 * s);
            let v = n.volume.unwrap_or(lane_vol) as f32 / notes::MAX_VOLUME as f32;
            let top = inner(v);
            let selected = p.sel.contains(&n.id);
            let col = if n.volume.is_none() { color.with_alpha(0.35) } else { color };
            canvas.draw_rect(vg::Rect::from_ltrb(x0, top, x0 + bw, v1 - px(4.0)), &gfx::fill(col));
            // A selected note's bar: a neutral white cap (G12).
            let cap = if selected { crate::theme::palette::SELECT_OUTLINE } else { col.lighten(0.3) };
            canvas.draw_rect(vg::Rect::from_ltrb(x0, top, x0 + bw.max(px(6.0)), top + px(2.0)), &gfx::fill(cap));
        }
        canvas.restore();
        let f = gfx::font(Face::Medium, LABEL_PX * s);
        gfx::draw_text(canvas, "VOLUME", px(8.0), gfx::baseline_for_center(&f, (v0 + v1) * 0.5), &f, TEXT_LO);
    }

}

/// Rows in a scale (MT9, spec §3.2): `#1D1D1D` in the scale, the root's
/// `#34302A` (the display's warm white at low strength), `#0B0B0B` outside.
/// No lime, amber or purple (VISION principle 1).
const ROW_IN_SCALE: Rgba = Rgba::hex(0x1D1D1D);
/// The root's row: warmer and brighter than at first (d-2026-12-10-58: more
/// contrast against the in-scale rows at 100 %).
const ROW_ROOT: Rgba = Rgba::hex(0x34302A);
/// The out-of-scale note's dashed outline: white at half strength.
const OUTLINE_ALPHA: f32 = 0.5;
const ROW_OUT_OF_SCALE: Rgba = Rgba::hex(0x0B0B0B);
/// A key outside the scale: 30 % of its colour (spec §3.2).
const KEY_OUT_OF_SCALE: f32 = 0.3;

/// Whether rows are notes a scale applies to (not drums or samples, §3.6).
fn piano_rows(kind: RowKind) -> bool {
    matches!(kind, RowKind::Piano { .. })
}

fn is_black_key(pitch: u8) -> bool {
    matches!(pitch % 12, 1 | 3 | 6 | 8 | 10)
}

#[cfg(test)]
mod mark_tests {
    use super::*;
    use crate::ids::Chan;

    fn paint(marked: &[u32], sel: &[u32]) -> Vec<u8> {
        let (w, h) = (640, 360);
        let mut surface = vg::surfaces::raster_n32_premul((w, h)).unwrap();
        let c = surface.canvas();
        c.clear(vg::Color::from_rgb(14, 14, 14));
        let mut a = crate::state::Arrangement::empty();
        let id = a.add_clip(0, 0, 3840);
        let clip = a.clip_mut(id).unwrap();
        let note = |id, start, pitch| notes::Note { id, start, len: 480, pitch, volume: None, fx: Default::default() };
        clip.notes = vec![note(1, 0, 60), note(2, 960, 64)];
        clip.next_note_id = 3;
        let clip = a.clip(id).unwrap();
        let kind = RowKind::for_lane(0);
        let p = PianoState { top: (kind.row_of(64) as f32 - 8.0).max(0.0), sel: sel.to_vec(), ..Default::default() };
        let m = Map::new(&p, Geo::new(w as f32, h as f32, Chan(0)), kind, note_rows(clip, kind), clip.len_ticks);
        draw_notes(c, 1.0, &m, (clip, None), Rgba::hex(0x4FB8C9), &p, marked, &|_| true);
        let info = vg::ImageInfo::new((w, h), vg::ColorType::RGBA8888, vg::AlphaType::Premul, None);
        let mut px = vec![0u8; (w * h * 4) as usize];
        assert!(c.read_pixels(&info, &mut px, (w * 4) as usize, (0, 0)));
        px
    }

    fn amber(px: &[u8]) -> usize {
        px.chunks(4).filter(|p| p[0] > 200 && (130..190).contains(&p[1]) && p[2] < 100).count()
    }

    /// T58: a marked note has the amber underline; the unmarked one next to
    /// it, and the note's own body, are unchanged (never dimmed), and a
    /// selected marked note keeps its selection outline.
    #[test]
    fn a_marked_note_has_an_amber_underline_and_keeps_its_colour() {
        let plain = paint(&[], &[]);
        let marked = paint(&[2], &[]);
        assert_eq!(amber(&plain), 0);
        assert!(amber(&marked) >= 10, "{}", amber(&marked));
        let changed = plain.iter().zip(&marked).filter(|(a, b)| a != b).count() / 4;
        assert!(changed <= amber(&marked) + 40, "only the underline's pixels change: {changed}");
        // Selected: the outline is still drawn (a pixel differs from the unselected one).
        assert_ne!(paint(&[2], &[2]), marked);
        assert!(amber(&paint(&[2], &[2])) >= 10);
    }
}

#[cfg(test)]
mod range_tests {
    use super::*;

    /// BA2: the rows are what the channel plays, widened to its notes.
    #[test]
    fn the_rows_shown_are_the_playable_ones_and_the_notes() {
        let pulse = RowKind::for_lane(0);
        let (lo, hi) = pulse.playable_rows();
        assert_eq!(row_window(pulse, None), (lo, hi));
        assert_eq!(row_window(pulse, Some((lo + 3, hi - 3))), (lo, hi), "notes inside: unchanged");
        assert_eq!(row_window(pulse, Some((0, hi))), (0, hi), "a note below the range widens it");
        assert_eq!(row_window(RowKind::Noise, None), (0, 15));
    }

    /// Rows fill the grid in 4 px steps: never shorter than that.
    #[test]
    fn rows_fill_the_grid_on_the_4_px_grid() {
        assert_eq!(fill_row_h(600.0, 76), 8.0);
        assert_eq!(fill_row_h(700.0, 76), 12.0);
        assert_eq!(fill_row_h(300.0, 16), 20.0);
        for (h, n) in [(123.0, 7), (999.0, 88), (40.0, 4)] {
            let r = fill_row_h(h, n);
            assert_eq!(r % 4.0, 0.0);
            assert!(r * n as f32 >= h, "{h} {n}: {r}");
        }
    }
}

#[cfg(test)]
mod visible_tests {
    use super::*;

    #[test]
    fn visible_pitches_follow_the_scroll_and_clamp_at_the_ends() {
        // BA2's rows: the channel's playable range (Pulse A1..C8), filled on the 4 px grid.
        let p = PianoState::default();
        let (lo, hi) = RowKind::for_lane(0).playable_rows();
        let (lo_pitch, hi_pitch) = (RowKind::for_lane(0).pitch_of(lo), RowKind::for_lane(0).pitch_of(hi));
        let (top, bottom) = visible_pitches(&p, 800.0, 400.0, Chan(0), None);
        assert_eq!(top, hi_pitch, "at the top: the highest playable note");
        assert!(bottom < top && bottom >= lo_pitch);
        // Scrolled 10 rows down: both ends move down by 10.
        let (t2, b2) = visible_pitches(&PianoState { top: 10.0, ..p.clone() }, 800.0, 400.0, Chan(0), None);
        assert_eq!((t2, b2), (top - 10, bottom - 10));
        // Past the bottom: clamps so the lowest playable row shows last.
        let (_, b3) = visible_pitches(&PianoState { top: 500.0, ..p }, 800.0, 400.0, Chan(0), None);
        assert_eq!(b3, lo_pitch);
    }
}

#[cfg(test)]
#[path = "piano_roll_scale_tests.rs"]
mod scale_tests;
