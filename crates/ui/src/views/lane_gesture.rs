//! Breakpoint and segment gestures in an automation lane (Live 12 manual
//! 26.7.1): what a press grabs, and how a drag moves it.
//!
//! - A drag near a segment moves it, and so does a drag that began with Shift
//!   on the line. Shift keeps a drag on one axis (verticals are finer). Points
//!   dragged over come back until the drop: every move starts from the
//!   envelope at the press.
//! - **Alt** on Windows is both the grid bypass (6.10, 26.7.1) and the curve
//!   key (26.7.1). What is grabbed decides: pressed on a breakpoint, or away
//!   from the line, it bypasses the grid; pressed on or near a sloped segment
//!   it bends it (double-click: straightens). Pressed after a segment was
//!   grabbed, it bypasses.
//!
//! Ours, where the manual says nothing: "near" is within 12 px; only between
//! two breakpoints; inside a time selection the press is the selection's;
//! Shift picks the axis the mouse has moved furthest on; a drop on another
//! breakpoint's tick makes a jump.

use super::autolanes::LaneGeo;
use crate::automation::{self as au, Envelope};
use crate::state::Arrangement;
use crate::theme::tokens::{AUTO_HIT_LINE, AUTO_INSET};

/// How far from the line (logical px, vertically) a press still grabs the
/// segment.
pub const NEAR: f32 = 12.0;

/// What a press that isn't on a breakpoint grabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    /// Alt on a sloped segment: bend the one that starts at this point.
    Curve(usize),
    /// Move the segment that starts at this point.
    Segment(usize),
    /// The line itself: a click adds a breakpoint.
    Line,
    Elsewhere,
}

/// The line's distance from (`x`, `y`), vertically.
fn off_line(a: &Arrangement, g: &LaneGeo, env: &Envelope, x: f32, y: f32) -> f32 {
    let t = a.view.x_to_tick(x as f64).max(0.0);
    let v = env.value_at(t).unwrap_or(g.param.default);
    let v = if g.stepped { au::quantised(&g.param, v) } else { v };
    (g.y_of(v) - y).abs()
}

/// The sloped segment at `x`, if there is one.
fn sloped(a: &Arrangement, env: &Envelope, x: f32) -> Option<usize> {
    let i = env.segment_at(a.view.x_to_tick(x as f64))?;
    (env.points[i].v != env.points[i + 1].v).then_some(i)
}

/// What a press at lane-space (`x`, `y`) grabs. `in_sel`: it is inside the
/// lane's time selection.
pub fn grab(a: &Arrangement, g: &LaneGeo, env: Option<&Envelope>, (x, y): (f32, f32), (shift, alt): (bool, bool), in_sel: bool) -> Grab {
    let Some(e) = env else { return Grab::Line };
    let off = off_line(a, g, e, x, y);
    if off > NEAR {
        return Grab::Elsewhere;
    }
    if alt && !g.stepped {
        if let Some(i) = sloped(a, e, x) {
            return Grab::Curve(i);
        }
    }
    let on_line = off <= AUTO_HIT_LINE;
    match e.segment_at(a.view.x_to_tick(x as f64)) {
        Some(i) if if on_line { shift } else { !in_sel } => Grab::Segment(i),
        _ if on_line => Grab::Line,
        _ => Grab::Elsewhere,
    }
}

/// Alt double-click: straightens the curved segment at (`x`, `y`). Returns
/// whether one was there.
pub fn straighten(a: &mut Arrangement, g: &LaneGeo, x: f32, y: f32) -> bool {
    let curved = |e: &Envelope| match grab(a, g, Some(e), (x, y), (false, true), false) {
        Grab::Curve(i) if e.points[i].c != 0.0 => Some(i),
        _ => None,
    };
    let Some(i) = a.automation.get(&g.key).and_then(curved) else { return false };
    a.automation.edit(&g.key).set_curve(i, 0.0);
    true
}

/// `base` with its points `first ..= last` moved by `dt` ticks and given the
/// values `v`. The points they pass over are gone; a tick never keeps more
/// than two (a jump). Also returns where `first` is now.
fn moved(base: &Envelope, first: usize, last: usize, dt: i64, v: &[f32]) -> (Envelope, usize) {
    let dt = dt.max(-(base.points[first].t as i64));
    let mut block = base.points[first..=last].to_vec();
    for (p, v) in block.iter_mut().zip(v) {
        (p.t, p.v) = ((p.t as i64 + dt) as u32, *v);
    }
    let (lo, hi) = (block[0].t, block[block.len() - 1].t);
    let (mut left, mut right) = (&base.points[..first], &base.points[last + 1..]);
    if dt != 0 {
        left = &left[..left.partition_point(|p| p.t <= lo)];
        right = &right[right.partition_point(|p| p.t < hi)..];
        // On an existing jump's tick only its far side stays.
        let at_lo = left.partition_point(|p| p.t < lo);
        left = &left[..left.len().min(at_lo + 1)];
        let at_hi = right.partition_point(|p| p.t <= hi);
        right = &right[at_hi.saturating_sub(1)..];
    }
    let at = left.len();
    (Envelope { points: [left, block.as_slice(), right].concat() }, at)
}

/// A drag of the breakpoints `first ..= last` (one, or a segment's two).
#[derive(Clone, Debug)]
pub struct Drag {
    base: Envelope,
    first: usize,
    last: usize,
    press: (f32, f32),
    moved: bool,
    /// Shift held: whether the drag's one axis is time.
    sideways: Option<bool>,
}

impl Drag {
    pub fn new(base: Envelope, first: usize, last: usize, press: (f32, f32)) -> Self {
        Self { base, first, last, press, moved: false, sideways: None }
    }

    pub fn moved(&self) -> bool {
        self.moved
    }

    /// The mouse is at lane-space (`x`, `y`) with the button down. Returns
    /// where the first dragged breakpoint is now (`None`: still a click).
    pub fn drag(&mut self, a: &mut Arrangement, g: &LaneGeo, (x, y): (f32, f32), shift: bool, key: bool) -> Option<usize> {
        let (dx, dy) = (x - self.press.0, y - self.press.1);
        if !self.moved && dx.abs() < 3.0 && dy.abs() < 3.0 {
            return None;
        }
        self.moved = true;
        // Shift: one axis, chosen when it is first seen held; verticals at a
        // tenth of the mouse's travel.
        self.sideways = shift.then(|| self.sideways.unwrap_or(dx.abs() >= dy.abs()));
        let (dx, dy) = match self.sideways {
            Some(true) => (dx, 0.0),
            Some(false) => (0.0, dy * 0.1),
            None => (dx, dy),
        };
        let pts = &self.base.points[self.first..=self.last];
        // A breakpoint lands on grid lines; a segment moves by whole steps.
        let t0 = pts[0].t as i64;
        let dt = if dx == 0.0 {
            0
        } else if self.first == self.last {
            let t = (t0 as f64 + a.view.px_to_ticks(dx as f64)).max(0.0).round() as i64;
            a.grid_held(key).round(t).max(0) - t0
        } else {
            a.snap_delta(dx, key)
        };
        // The lane's edges stop all of them together.
        let ys = pts.iter().map(|p| g.y_of(p.v));
        let up = g.top + AUTO_INSET - ys.clone().fold(f32::INFINITY, f32::min);
        let down = g.top + g.h - AUTO_INSET - 1.0 - ys.fold(f32::NEG_INFINITY, f32::max);
        let dy = dy.clamp(up.min(0.0), down.max(0.0));
        let v: Vec<f32> = pts.iter().map(|p| if dy == 0.0 { p.v } else { g.v_of(g.y_of(p.v) + dy) }).collect();
        let (env, at) = moved(&self.base, self.first, self.last, dt, &v);
        *a.automation.edit(&g.key) = env;
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{AutoOwner, Pt};
    use crate::views::autolanes;

    /// A studio track's gain lane, zoomed so `pts` are at round px, snap on.
    fn lane(pts: &[(u32, f32, f32)]) -> (Arrangement, LaneGeo) {
        let mut a = Arrangement::new_project();
        let owner = AutoOwner::Track(a.lanes[0].id);
        a.automation.shown.insert(owner, vec!["track.gain".into()]);
        a.set_auto_mode(true);
        a.grid_opts.snap = true;
        let g = autolanes::lanes(&a).into_iter().find(|g| g.track == 0).expect("the lane");
        *a.automation.edit(&g.key) = Envelope::new(pts.iter().map(|&(t, v, c)| Pt { t, v, c }).collect());
        (a, g)
    }

    fn x(a: &Arrangement, t: u32) -> f32 {
        a.view.tick_to_x(t as f64) as f32
    }

    fn y(g: &LaneGeo, v: f32) -> f32 {
        g.y_of(v)
    }

    fn ticks(a: &Arrangement, g: &LaneGeo) -> Vec<u32> {
        a.automation.get(&g.key).unwrap().points.iter().map(|p| p.t).collect()
    }

    fn vals(a: &Arrangement, g: &LaneGeo) -> Vec<f32> {
        a.automation.get(&g.key).unwrap().points.iter().map(|p| p.v).collect()
    }

    fn drag(a: &mut Arrangement, g: &LaneGeo, d: &mut Drag, dx: f32, dy: f32, shift: bool, key: bool) -> Option<usize> {
        let p = (d.press.0 + dx, d.press.1 + dy);
        d.drag(a, g, p, shift, key)
    }

    fn grid(a: &Arrangement) -> f32 {
        a.grid().ticks as f32
    }

    fn one(a: &Arrangement, g: &LaneGeo, i: usize) -> Drag {
        let e = a.automation.get(&g.key).unwrap().clone();
        let p = e.points[i];
        Drag::new(e, i, i, (x(a, p.t), y(g, p.v)))
    }

    fn seg(a: &Arrangement, g: &LaneGeo, i: usize) -> Drag {
        let e = a.automation.get(&g.key).unwrap().clone();
        let p = e.points[i];
        Drag::new(e, i, i + 1, (x(a, p.t) + 20.0, y(g, p.v)))
    }

    const BAR: u32 = 3840;
    const SNAP: bool = false;
    const FREE: bool = true;

    fn three() -> Vec<(u32, f32, f32)> {
        vec![(0, -10.0, 0.0), (2 * BAR, -20.0, 0.0), (4 * BAR, -10.0, 0.0), (6 * BAR, -30.0, 0.0)]
    }

    // ── Shift: one axis, fine verticals ──

    /// Shift with a mostly horizontal drag: the value stays, the time moves
    /// on the grid (Shift doesn't touch the snapping).
    #[test]
    fn shift_horizontal_keeps_the_value_and_snaps() {
        let (mut a, g) = lane(&three());
        let mut d = one(&a, &g, 1);
        let w = grid(&a) * 1.3 / a.view.px_to_ticks(1.0) as f32;
        assert!(w > 4.0, "mostly horizontal: {w} px");
        drag(&mut a, &g, &mut d, w, 4.0, true, SNAP);
        assert_eq!(vals(&a, &g)[1], -20.0);
        let t = ticks(&a, &g)[1];
        assert_eq!(t, 2 * BAR + a.grid().ticks, "snapped");
    }

    /// Shift with a mostly vertical drag: the time stays, the value moves a
    /// tenth as far.
    #[test]
    fn shift_vertical_keeps_the_time_and_is_fine() {
        let (mut a, g) = lane(&three());
        let mut d = one(&a, &g, 1);
        drag(&mut a, &g, &mut d, 6.0, -30.0, true, SNAP);
        assert_eq!(ticks(&a, &g)[1], 2 * BAR);
        let v = vals(&a, &g)[1];
        assert!((y(&g, v) - (y(&g, -20.0) - 3.0)).abs() < 0.2, "{v}");
    }

    /// The axis is chosen once, and kept while Shift is held.
    #[test]
    fn the_axis_is_kept_until_shift_is_released() {
        let (mut a, g) = lane(&three());
        let mut d = one(&a, &g, 1);
        drag(&mut a, &g, &mut d, 40.0, 2.0, true, FREE);
        let t = ticks(&a, &g)[1];
        assert!(t > 2 * BAR);
        // A wild vertical move while Shift is still held: still horizontal.
        drag(&mut a, &g, &mut d, 40.0, -60.0, true, FREE);
        assert_eq!(vals(&a, &g)[1], -20.0);
        assert_eq!(ticks(&a, &g)[1], t);
        drag(&mut a, &g, &mut d, 40.0, -60.0, false, FREE);
        assert!(vals(&a, &g)[1] > -20.0, "released: free");
    }

    // ── Over other points: only at the drop ──

    #[test]
    fn a_drag_over_points_hides_them_and_dragging_back_restores_them() {
        let (mut a, g) = lane(&three());
        let start = a.automation.get(&g.key).unwrap().clone();
        let mut d = one(&a, &g, 1);
        let over = x(&a, 5 * BAR) - x(&a, 2 * BAR);
        let i = drag(&mut a, &g, &mut d, over, 0.0, false, SNAP);
        assert_eq!(ticks(&a, &g), vec![0, 5 * BAR, 6 * BAR], "bar 4's is replaced");
        assert_eq!(i, Some(1));
        drag(&mut a, &g, &mut d, 0.0, 0.0, false, SNAP);
        assert_eq!(*a.automation.get(&g.key).unwrap(), start, "dragged back: all there");
    }

    #[test]
    fn a_drag_to_the_left_over_points_replaces_them_too() {
        let (mut a, g) = lane(&three());
        let mut d = one(&a, &g, 2);
        let dx = x(&a, BAR) - x(&a, 4 * BAR);
        let i = drag(&mut a, &g, &mut d, dx, 0.0, false, SNAP);
        assert_eq!(ticks(&a, &g), vec![0, BAR, 6 * BAR]);
        assert_eq!(i, Some(1), "its new index");
    }

    /// A point dropped on another's tick makes a jump, never three on one.
    #[test]
    fn a_drop_on_a_points_tick_makes_a_jump() {
        let (mut a, g) = lane(&three());
        let mut d = one(&a, &g, 1);
        let dx = x(&a, 4 * BAR) - x(&a, 2 * BAR);
        drag(&mut a, &g, &mut d, dx, 0.0, false, SNAP);
        assert_eq!(ticks(&a, &g), vec![0, 4 * BAR, 4 * BAR, 6 * BAR]);
        assert_eq!(vals(&a, &g), vec![-10.0, -20.0, -10.0, -30.0]);
    }

    // ── Segments ──

    #[test]
    fn a_segment_moves_both_its_points_by_the_same_amount() {
        let (mut a, g) = lane(&three());
        let mut d = seg(&a, &g, 1);
        let step = a.grid().ticks;
        let px = x(&a, step) - x(&a, 0);
        drag(&mut a, &g, &mut d, px * 1.2, -6.0, false, SNAP);
        let t = ticks(&a, &g);
        assert_eq!((t[1], t[2]), (2 * BAR + step, 4 * BAR + step));
        for (i, v) in [(1usize, -20.0f32), (2, -10.0)] {
            let dy = y(&g, vals(&a, &g)[i]) - y(&g, v);
            assert!((dy + 6.0).abs() < 0.3, "point {i}: {dy}");
        }
        assert_eq!((t[0], t[3]), (0, 6 * BAR), "the rest stays");
    }

    /// The range is the limit for the whole segment: its shape is kept.
    #[test]
    fn a_segment_stops_at_the_lanes_edge_with_its_shape() {
        let (mut a, g) = lane(&three());
        let mut d = seg(&a, &g, 1);
        let before = y(&g, -20.0) - y(&g, -10.0);
        drag(&mut a, &g, &mut d, 0.0, -500.0, false, SNAP);
        let v = vals(&a, &g);
        assert!((y(&g, v[1]) - y(&g, v[2]) - before).abs() < 0.3, "{v:?}");
        assert!((y(&g, v[2]) - (g.top + AUTO_INSET)).abs() < 0.3, "{v:?}");
    }

    #[test]
    fn a_segment_dragged_over_points_replaces_them() {
        let (mut a, g) = lane(&three());
        let mut d = seg(&a, &g, 0);
        let dx = x(&a, 3 * BAR) - x(&a, 0);
        drag(&mut a, &g, &mut d, dx, 0.0, false, SNAP);
        assert_eq!(ticks(&a, &g), vec![3 * BAR, 5 * BAR, 6 * BAR]);
    }

    #[test]
    fn a_segment_never_goes_before_the_start() {
        let (mut a, g) = lane(&three());
        let mut d = seg(&a, &g, 1);
        drag(&mut a, &g, &mut d, -5000.0, 0.0, false, SNAP);
        let t = ticks(&a, &g);
        assert_eq!(t, vec![0, 0, 2 * BAR, 6 * BAR], "its length is kept, beside the point at the start");
    }

    /// A click (under 3 px) moves nothing.
    #[test]
    fn a_small_move_is_a_click() {
        let (mut a, g) = lane(&three());
        let mut d = one(&a, &g, 1);
        assert_eq!(drag(&mut a, &g, &mut d, 2.0, 2.0, false, SNAP), None);
        assert!(!d.moved());
    }

    /// Shift applies to a segment as to a point.
    #[test]
    fn shift_drags_a_segment_on_one_axis() {
        let (mut a, g) = lane(&three());
        let mut d = seg(&a, &g, 1);
        drag(&mut a, &g, &mut d, 4.0, -20.0, true, SNAP);
        let t = ticks(&a, &g);
        assert_eq!((t[1], t[2]), (2 * BAR, 4 * BAR));
        let dy = y(&g, vals(&a, &g)[1]) - y(&g, -20.0);
        assert!((dy + 2.0).abs() < 0.2, "{dy}");
    }

    /// The bypass key drags a segment off the grid.
    #[test]
    fn the_bypass_key_moves_a_segment_freely() {
        let (mut a, g) = lane(&three());
        let mut d = seg(&a, &g, 1);
        drag(&mut a, &g, &mut d, 7.0, 0.0, false, FREE);
        let want = 2 * BAR + a.view.px_to_ticks(7.0).round() as u32;
        assert!((ticks(&a, &g)[1] as i64 - want as i64).abs() <= 1);
    }

    // ── What a press grabs ──

    /// Where a press on the second segment's middle (bar 3), `d` px below the
    /// line, lands.
    fn press(a: &Arrangement, g: &LaneGeo, d: f32, shift: bool, alt: bool, in_sel: bool) -> Grab {
        let e = a.automation.get(&g.key).unwrap();
        let px = x(a, 3 * BAR);
        let py = g.y_of(e.value_at(3.0 * BAR as f64).unwrap()) + d;
        grab(a, g, Some(e), (px, py), (shift, alt), in_sel)
    }

    #[test]
    fn near_the_line_grabs_the_segment_and_on_it_adds() {
        let (a, g) = lane(&three());
        assert_eq!(press(&a, &g, 0.0, false, false, false), Grab::Line, "on it: a click adds");
        assert_eq!(press(&a, &g, 8.0, false, false, false), Grab::Segment(1));
        assert_eq!(press(&a, &g, -8.0, false, false, false), Grab::Segment(1));
        assert_eq!(press(&a, &g, 14.0, false, false, false), Grab::Elsewhere);
    }

    /// Near the line before the first breakpoint or after the last there is
    /// no segment.
    #[test]
    fn no_segment_outside_the_points() {
        let (a, g) = lane(&three());
        let e = a.automation.get(&g.key).unwrap();
        let py = g.y_of(-30.0) + 8.0;
        assert_eq!(grab(&a, &g, Some(e), (x(&a, 7 * BAR), py), (false, false), false), Grab::Elsewhere);
    }

    #[test]
    fn shift_on_the_line_grabs_the_segment() {
        let (a, g) = lane(&three());
        assert_eq!(press(&a, &g, 0.0, true, false, false), Grab::Segment(1));
        // No segment there: Shift does nothing special.
        let e = a.automation.get(&g.key).unwrap();
        assert_eq!(grab(&a, &g, Some(e), (x(&a, 7 * BAR), g.y_of(-30.0)), (true, false), false), Grab::Line);
    }

    /// In a time selection a press near the line is the selection's.
    #[test]
    fn in_a_selection_near_the_line_is_the_selections() {
        let (a, g) = lane(&three());
        assert_eq!(press(&a, &g, 8.0, false, false, true), Grab::Elsewhere);
    }

    /// Alt on (or near) a segment bends it; far from the line Alt is only
    /// the bypass key.
    #[test]
    fn alt_bends_a_segment_and_bypasses_elsewhere() {
        let (a, g) = lane(&three());
        assert_eq!(press(&a, &g, 0.0, false, true, false), Grab::Curve(1));
        assert_eq!(press(&a, &g, 8.0, false, true, false), Grab::Curve(1));
        assert_eq!(press(&a, &g, 20.0, false, true, false), Grab::Elsewhere);
    }

    /// Alt double-click straightens the segment at the mouse.
    #[test]
    fn alt_double_click_straightens_a_curve() {
        let (mut a, g) = lane(&[(0, -10.0, 0.0), (2 * BAR, -20.0, 0.6), (4 * BAR, -10.0, 0.0)]);
        let e = a.automation.get(&g.key).unwrap().clone();
        let (px, py) = (x(&a, 3 * BAR), g.y_of(e.value_at(3.0 * BAR as f64).unwrap()));
        assert!(!straighten(&mut a, &g, px, py + 20.0), "away from the line: nothing");
        assert_eq!(a.automation.get(&g.key).unwrap().points[1].c, 0.6);
        assert!(straighten(&mut a, &g, px, py));
        assert_eq!(a.automation.get(&g.key).unwrap().points[1].c, 0.0);
        assert_eq!(ticks(&a, &g), vec![0, 2 * BAR, 4 * BAR]);
    }
}
