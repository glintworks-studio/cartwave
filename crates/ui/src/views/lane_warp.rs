//! Stretch and skew handles round a lane's time selection (Live 12 manual
//! 26.7.2, <https://www.ableton.com/en/live-manual/12/automation/>).
//!
//! - Top / bottom centre stretch vertically (Shift: a tenth), left / right
//!   centre horizontally (snapped; Alt, Cmd on macOS, bypasses), corners skew.
//! - Alt (Option) mirrors the drag in the opposite handle. On Windows it is
//!   also the bypass key: a horizontal drag then does both, as documented.
//! - Breakpoints outside that a handle passes are removed, at the drop: every
//!   move starts from the envelope at the press.
//! - The outline shows the amount, and again when a handle is hovered later.
//!
//! Ours, where the manual says nothing: a handle takes the press before a
//! breakpoint or line under it (it is drawn on top); Shift is finer on a
//! corner too, as on every vertical drag (26.7.1); the box is the lane's whole value
//! range; a corner moves its own end of the selection vertically and the
//! middle follows in proportion; a corner's opposite is the diagonal one; a
//! handle stops at the one it faces (no flipping) and, horizontally, one grid
//! step from it; values stop at the parameter's range; the selection follows a
//! horizontal stretch; until another edit, a later drag continues from the
//! same box, so a stretch can be taken back.

use vizia::vg;

use super::autolanes::LaneGeo;
use super::gfx;
use crate::automation::{self as au, AutoKey, Envelope, Pt};
use crate::state::Arrangement;
use crate::theme::tokens::*;

/// A handle's side, and how far from the selection's and the lane's edges its
/// centre is (logical px, the 4 px grid).
pub const SIZE: f32 = 8.0;
const OFF: f32 = 8.0;
/// Handles one above the other are at least this far apart (with the side
/// handle between them).
const APART: f32 = 24.0;
/// The mouse shows the handles this near the selection.
const REACH: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    Top,
    Bottom,
    Left,
    Right,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
use Handle::*;

/// The status bar's help on a handle.
pub fn help(h: Handle) -> String {
    let what = match h {
        Top | Bottom => "stretch vertically (Shift: fine",
        Left | Right if crate::shortcuts::MACOS => "stretch horizontally (Cmd: the grid off or on",
        Left | Right => "stretch horizontally (Alt: the grid off or on",
        _ => "skew (Shift: fine",
    };
    let mirror = if crate::shortcuts::MACOS { "Option" } else { "Alt" };
    format!("Selected automation: drag to {what}, {mirror}: both sides)")
}

/// The box after a transform: its ticks, and its corners' heights (0 the
/// parameter's lowest value, 1 its highest), each as [left, right].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub l: u32,
    pub r: u32,
    pub top: [f32; 2],
    pub bot: [f32; 2],
}

impl Quad {
    pub fn new(l: u32, r: u32) -> Self {
        Self { l, r, top: [1.0; 2], bot: [0.0; 2] }
    }

    fn level(&self) -> bool {
        self.top == [1.0; 2] && self.bot == [0.0; 2]
    }
}

/// What was selected: each point with its place in the selection (0 … 1).
type Block = Vec<(f64, Pt)>;

/// A transform of a selection.
#[derive(Clone, Debug)]
pub struct Warp {
    key: AutoKey,
    /// The selection before any transform.
    from: (u32, u32),
    block: Block,
    pub quad: Quad,
    result: Envelope,
}

impl Warp {
    /// Still what the lane's selection holds (nothing else edited it).
    fn holds(&self, g: &LaneGeo, sel: (u32, u32), env: &Envelope) -> bool {
        self.key == g.key && (self.quad.l, self.quad.r) == sel && self.result == *env
    }
}

/// The box to show for `sel`: the last transform's, or the selection itself.
pub fn quad_of(g: &LaneGeo, sel: (u32, u32), env: &Envelope, last: Option<&Warp>) -> Quad {
    last.filter(|w| w.holds(g, sel, env)).map_or(Quad::new(sel.0, sel.1), |w| w.quad)
}

/// The envelope between the edges of `l .. r`: it starts at the last point on
/// `l` and ends at the first on `r` (a jump's far sides are outside).
fn block_of(env: &Envelope, l: u32, r: u32) -> Block {
    let mut p = env.copy_range(l, r);
    let end = p.iter().position(|p| p.t == r - l).map_or(p.len(), |i| i + 1);
    p.truncate(end);
    let first = p.iter().rposition(|p| p.t == 0).unwrap_or(0);
    p.drain(..first);
    p.into_iter().map(|p| (p.t as f64 / (r - l) as f64, p)).collect()
}

/// The shown handles and their centres (lane space).
pub fn spots(a: &Arrangement, g: &LaneGeo, q: &Quad) -> Vec<(Handle, (f32, f32))> {
    let (l, r) = (a.view.tick_to_x(q.l as f64) as f32, a.view.tick_to_x(q.r as f64) as f32);
    // Outside the selection, so its edges' breakpoints stay free; on screen
    // at the song's start.
    let xs = [if q.l == 0 { (l - OFF).max(OFF) } else { l - OFF }, r + OFF];
    // Main's lane is a pixel short of the 4 px grid.
    let four = |d: f32| (d / 4.0).round() * 4.0;
    let (hi, lo) = (g.top + OFF, g.top + four(g.h) - OFF);
    // A column's handles: its top and bottom corner and the side between.
    let column = |top: f32, bot: f32| {
        let t = height(g, top).clamp(hi, (lo - APART).max(hi));
        let b = height(g, bot).clamp((t + APART).min(lo), lo);
        [t, g.top + four((t + b) * 0.5 - g.top), b]
    };
    let (cl, cr) = (column(q.top[0], q.bot[0]), column(q.top[1], q.bot[1]));
    let mut out = vec![
        (TopLeft, (xs[0], cl[0])),
        (Left, (xs[0], cl[1])),
        (BottomLeft, (xs[0], cl[2])),
        (TopRight, (xs[1], cr[0])),
        (Right, (xs[1], cr[1])),
        (BottomRight, (xs[1], cr[2])),
    ];
    // The middle of what is on screen, when there is room between the sides'.
    let (vl, vr) = (l.max(0.0), if a.view_w > 0.0 { r.min(a.view_w) } else { r });
    if vr - vl >= 2.0 * SIZE {
        let x = (vl + vr) * 0.5;
        let f = ((x - l) / (r - l)).clamp(0.0, 1.0);
        let c = column(mix(q.top, f), mix(q.bot, f));
        // At the song's start the left handles are inside: keep clear.
        let x = if x < xs[0] + SIZE { xs[0] + SIZE } else { x };
        out.extend([(Top, (x, c[0])), (Bottom, (x, c[2]))]);
    }
    out
}

/// A corner pair's height at `f` of the way from left to right.
fn mix(v: [f32; 2], f: f32) -> f32 {
    v[0] + (v[1] - v[0]) * f
}

/// The y (lane space) of height `n`, beyond the lane's too.
fn height(g: &LaneGeo, n: f32) -> f32 {
    g.top + g.h - AUTO_INSET - 1.0 - n * range_h(g)
}

/// The value area's height (px).
fn range_h(g: &LaneGeo) -> f32 {
    (g.h - 2.0 * AUTO_INSET - 1.0).max(1.0)
}

/// `base`, its selection `l0 .. r0` replaced by `block` in the box `q`. The
/// envelope outside both stays and meets it at their outer edges.
fn apply(g: &LaneGeo, base: &Envelope, (l0, r0): (u32, u32), block: &Block, q: &Quad) -> Envelope {
    let (lo, hi) = (q.l.min(l0), q.r.max(r0));
    let pts = &base.points;
    let (i, j) = (pts.partition_point(|p| p.t < lo), pts.partition_point(|p| p.t <= hi));
    let at = |t: u32| Pt::new(t, base.value_at(t as f64).unwrap_or(g.param.default));
    // A jump on an edge: its outer side.
    let left = pts.get(i).filter(|p| p.t == lo).map_or_else(|| at(lo), |p| Pt { c: 0.0, ..*p });
    let right = pts[..j].last().filter(|p| p.t == hi).copied().unwrap_or_else(|| at(hi));
    let mut out = pts[..i].to_vec();
    out.push(left);
    let first = out.len();
    let w = (q.r - q.l) as f64;
    for &(u, p) in block {
        let t = q.l + (u * w).round() as u32;
        let (top, bot) = (mix(q.top, u as f32), mix(q.bot, u as f32));
        let v = if q.level() { p.v } else { au::denorm(&g.param, bot + au::norm(&g.param, p.v) * (top - bot)) };
        // Squeezed onto one tick: only a jump's two sides stay.
        if out.len() >= first + 2 && out[out.len() - 2].t == t {
            out.pop();
        }
        out.push(Pt { t, v, c: p.c });
    }
    if let Some(p) = out[first..].last_mut() {
        p.c = 0.0;
    }
    out.push(right);
    out.extend_from_slice(&pts[j..]);
    // A point repeated at an edge: the later one leads on.
    let mut points: Vec<Pt> = Vec::with_capacity(out.len());
    for p in out {
        if points.last().is_some_and(|b| b.t == p.t && b.v == p.v) {
            points.pop();
        }
        // Never three on a tick.
        if points.len() >= 2 && points[points.len() - 2].t == p.t {
            points.pop();
        }
        points.push(p);
    }
    Envelope { points }
}

/// Whether the mouse is near enough the box to show its handles.
pub fn near(a: &Arrangement, g: &LaneGeo, q: &Quad, x: f32, y: f32) -> bool {
    let (l, r) = (a.view.tick_to_x(q.l as f64) as f32, a.view.tick_to_x(q.r as f64) as f32);
    g.contains(y) && x >= l - REACH && x < r + REACH
}

/// The handle at lane-space (`x`, `y`).
pub fn hit(a: &Arrangement, g: &LaneGeo, q: &Quad, x: f32, y: f32) -> Option<Handle> {
    let half = SIZE * 0.5;
    spots(a, g, q).into_iter().find(|(_, c)| (x - c.0).abs() < half && (y - c.1).abs() < half).map(|s| s.0)
}

/// What the editor keeps: the last transform, and what the mouse shows.
#[derive(Default)]
pub struct Handles {
    pub last: Option<Warp>,
    /// The mouse is near the selection: the handles show; on this one.
    shown: bool,
    pub hot: Option<Handle>,
}

impl Handles {
    /// The mouse is at lane-space (`x`, `y`) (`None`: not where handles work).
    /// Returns whether what is drawn changed.
    pub fn hover(&mut self, a: &Arrangement, g: Option<&LaneGeo>, sel: Option<(u32, u32)>, x: f32, y: f32) -> bool {
        let q = g.zip(sel).and_then(|(g, sel)| Some((g, self.quad(a, g, sel)?)));
        let shown = q.is_some_and(|(g, q)| near(a, g, &q, x, y));
        let hot = q.filter(|_| shown).and_then(|(g, q)| hit(a, g, &q, x, y));
        let changed = (shown, hot) != (self.shown, self.hot);
        (self.shown, self.hot) = (shown, hot);
        changed
    }

    /// The box round `sel` (`None`: the lane has no envelope to transform).
    pub fn quad(&self, a: &Arrangement, g: &LaneGeo, sel: (u32, u32)) -> Option<Quad> {
        a.automation.get(&g.key).map(|e| quad_of(g, sel, e, self.last.as_ref()))
    }

    /// Whether `sel` holds an earlier transform (in either direction, and not
    /// taken back since).
    pub fn transformed(&self, a: &Arrangement, g: &LaneGeo, sel: (u32, u32)) -> bool {
        let env = a.automation.get(&g.key);
        let held = self.last.as_ref().filter(|w| env.is_some_and(|e| w.holds(g, sel, e)));
        held.is_some_and(|w| w.quad != Quad::new(w.from.0, w.from.1))
    }

    /// The handles of lane `g`'s selection (`at`: as `draw`), when shown or in
    /// a drag.
    pub fn draw(&self, canvas: &vg::Canvas, a: &Arrangement, g: &LaneGeo, sel: (u32, u32), (at, s): ((f32, f32), f32), drag: Option<&WarpDrag>) {
        match drag {
            Some(d) => draw(canvas, a, g, &d.warp.quad, at, s, Some(d.handle), true),
            None if self.shown => {
                if let Some(q) = self.quad(a, g, sel) {
                    // Manual 26.7.2: on a handle, the outline shows what
                    // earlier drags did.
                    let outline = self.hot.is_some() && self.transformed(a, g, sel);
                    draw(canvas, a, g, &q, at, s, self.hot, outline);
                }
            }
            None => {}
        }
    }
}

/// A drag of one handle.
#[derive(Clone, Debug)]
pub struct WarpDrag {
    pub handle: Handle,
    base: Envelope,
    start: Quad,
    press: (f32, f32),
    moved: bool,
    pub warp: Warp,
}

impl WarpDrag {
    /// A press on `handle` of the selection `sel` (`last`: the transform
    /// before this one).
    pub fn new(g: &LaneGeo, env: &Envelope, sel: (u32, u32), last: Option<&Warp>, handle: Handle, press: (f32, f32)) -> Self {
        let warp = match last.filter(|w| w.holds(g, sel, env)) {
            Some(w) => w.clone(),
            None => Warp { key: g.key.clone(), from: sel, block: block_of(env, sel.0, sel.1), quad: Quad::new(sel.0, sel.1), result: env.clone() },
        };
        Self { handle, base: env.clone(), start: warp.quad, press, moved: false, warp }
    }

    /// The mouse is at lane-space (`x`, `y`) with the button down. `shift`:
    /// finer; `mirror`: the opposite handle too; `key`: the grid bypass.
    pub fn drag(&mut self, a: &mut Arrangement, g: &LaneGeo, (x, y): (f32, f32), shift: bool, mirror: bool, key: bool) {
        let (dx, dy) = (x - self.press.0, y - self.press.1);
        if !self.moved && dx.abs() < 3.0 && dy.abs() < 3.0 {
            return;
        }
        self.moved = true;
        let q = self.target(a, g, dx, dy, (shift, mirror, key));
        self.warp.quad = q;
        self.warp.result = if q == self.start {
            self.base.clone()
        } else {
            // The outside is the press's, the selection the first drag's.
            apply(g, &self.base, (self.start.l, self.start.r), &self.warp.block, &q)
        };
        *a.automation.edit(&g.key) = self.warp.result.clone();
    }

    /// The box for a mouse moved by (`dx`, `dy`) since the press.
    fn target(&self, a: &Arrangement, g: &LaneGeo, dx: f32, dy: f32, (shift, mirror, key): (bool, bool, bool)) -> Quad {
        let mut q = self.start;
        let up = -dy * if shift { 0.1 } else { 1.0 } / range_h(g);
        // How far a column's handles are apart: what a drag inwards has left.
        let gap = |i: usize| q.top[i] - q.bot[i];
        match self.handle {
            Left | Right => {
                let step = a.step_held(key);
                let snap = |t: u32| step.round((t as f64 + a.view.px_to_ticks(dx as f64)).max(0.0).round() as i64).max(0);
                let w = (q.r - q.l) as i64;
                let least = if step.on { step.ticks as i64 } else { 1 }.min(w);
                // Outwards; mirrored, both edges come in, each by half.
                let d = if self.handle == Right { snap(q.r) - q.r as i64 } else { q.l as i64 - snap(q.l) };
                let d = d.max(-((w - least) / if mirror { 2 } else { 1 }));
                if self.handle == Right || mirror {
                    q.r = (q.r as i64 + d) as u32;
                }
                if self.handle == Left || mirror {
                    q.l = (q.l as i64 - d).max(0) as u32;
                }
            }
            Top | Bottom => {
                let d = if self.handle == Top { up } else { -up };
                let d = d.max(-gap(0).min(gap(1)) / if mirror { 2.0 } else { 1.0 });
                for i in 0..2 {
                    if self.handle == Top || mirror {
                        q.top[i] += d;
                    }
                    if self.handle == Bottom || mirror {
                        q.bot[i] -= d;
                    }
                }
            }
            TopLeft | TopRight | BottomLeft | BottomRight => {
                let i = matches!(self.handle, TopRight | BottomRight) as usize;
                let top = matches!(self.handle, TopLeft | TopRight);
                let d = if top { up } else { -up };
                let d = d.max(-if mirror { gap(i).min(gap(1 - i)) } else { gap(i) });
                // The diagonal corner: the other column's other end.
                let (t, b) = if top { (i, 1 - i) } else { (1 - i, i) };
                if top || mirror {
                    q.top[t] += d;
                }
                if !top || mirror {
                    q.bot[b] -= d;
                }
            }
        }
        q
    }
}

/// The handles and the outline over a lane (`left`, `y0`: the screen px of
/// tick 0's column and of lane space 0; the caller clips to the band).
#[allow(clippy::too_many_arguments)]
pub fn draw(canvas: &vg::Canvas, a: &Arrangement, g: &LaneGeo, q: &Quad, (left, y0): (f32, f32), s: f32, hot: Option<Handle>, outline: bool) {
    let hl = gfx::hairline(s);
    if outline {
        // On whole pixels, so a level edge is one full line; the right edge
        // is on the selection's own.
        let line = |v: f32| v.round() + hl * 0.5;
        let edge = |t: u32| line(left + a.view.tick_to_x(t as f64) as f32 * s);
        let x = |t: u32| edge(t) - if t == q.r { hl } else { 0.0 };
        let y = |n: f32| line(y0 + height(g, n) * s);
        let mut p = vg::PathBuilder::new();
        p.move_to((x(q.l), y(q.top[0])));
        p.line_to((x(q.r), y(q.top[1])));
        p.line_to((x(q.r), y(q.bot[1])));
        p.line_to((x(q.l), y(q.bot[0])));
        p.close();
        let mut paint = gfx::stroke(NEUTRAL_HI.with_alpha(0.6), hl);
        paint.set_anti_alias(true);
        canvas.draw_path(&p.detach(), &paint);
    }
    for (h, (x, y)) in spots(a, g, q) {
        let half = SIZE * 0.5;
        let r = vg::Rect::from_xywh((left + (x - half) * s).round(), (y0 + (y - half) * s).round(), SIZE * s, SIZE * s);
        canvas.draw_rect(r, &gfx::fill(NEUTRAL_HI));
        if hot != Some(h) {
            canvas.draw_rect(vg::Rect::from_ltrb(r.left + hl, r.top + hl, r.right - hl, r.bottom - hl), &gfx::fill(AUTO_LANE_BG));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::AutoOwner;
    use crate::history::{Doc, History};
    use crate::views::autolanes;

    const BAR: u32 = 3840;

    /// A studio track's gain lane (−70 … +6 dB), snap on.
    fn lane(pts: &[(u32, f32)]) -> (Arrangement, LaneGeo) {
        let mut a = Arrangement::new_project();
        let owner = AutoOwner::Track(a.lanes[0].id);
        a.automation.shown.insert(owner, vec!["track.gain".into()]);
        a.set_auto_mode(true);
        a.grid_opts.snap = true;
        let g = autolanes::lanes(&a).into_iter().find(|g| g.track == 0).expect("the lane");
        let pts = pts.iter().map(|&(t, n)| Pt::new(t, au::denorm(&g.param, n))).collect();
        *a.automation.edit(&g.key) = Envelope::new(pts);
        (a, g)
    }

    /// Bars 2 to 4 hold 0.5, 0.25 (bar 3), 0.5; outside 0.5 at 0 and 6, 0.75
    /// at bar 5.
    fn song() -> (Arrangement, LaneGeo) {
        lane(&[(0, 0.5), (2 * BAR, 0.5), (3 * BAR, 0.25), (4 * BAR, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)])
    }

    const SEL: (u32, u32) = (2 * BAR, 4 * BAR);

    fn env(a: &Arrangement, g: &LaneGeo) -> Envelope {
        a.automation.get(&g.key).unwrap().clone()
    }

    fn start(a: &Arrangement, g: &LaneGeo, h: Handle) -> WarpDrag {
        WarpDrag::new(g, &env(a, g), SEL, None, h, (100.0, 100.0))
    }

    /// px for `n` of the value range.
    fn tall(g: &LaneGeo, n: f32) -> f32 {
        n * (g.h - 2.0 * AUTO_INSET - 1.0)
    }

    fn wide(a: &Arrangement, t: f32) -> f32 {
        (t as f64 * a.view.px_per_tick) as f32
    }

    /// Drags by (dx, up) px with (shift, mirror, bypass).
    fn pull(d: &mut WarpDrag, a: &mut Arrangement, g: &LaneGeo, dx: f32, up: f32, (shift, mirror, key): (bool, bool, bool)) {
        d.drag(a, g, (100.0 + dx, 100.0 - up), shift, mirror, key);
    }

    const PLAIN: (bool, bool, bool) = (false, false, false);
    const MIRROR: (bool, bool, bool) = (false, true, false);

    /// (tick, height) of every point.
    fn got(a: &Arrangement, g: &LaneGeo) -> Vec<(u32, f32)> {
        env(a, g).points.iter().map(|p| (p.t, au::norm(&g.param, p.v))).collect()
    }

    #[track_caller]
    fn same(got: &[(u32, f32)], want: &[(u32, f32)]) {
        let ok = got.len() == want.len() && got.iter().zip(want).all(|(g, w)| g.0 == w.0 && (g.1 - w.1).abs() < 2e-3);
        assert!(ok, "\n got {got:?}\nwant {want:?}");
    }

    // ── Vertical ──

    #[test]
    fn the_top_handle_scales_from_the_bottom_and_leaves_the_outside() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 0.5), PLAIN);
        same(&got(&a, &g), &[(0, 0.5), (SEL.0, 0.5), (SEL.0, 0.75), (3 * BAR, 0.375), (SEL.1, 0.75), (SEL.1, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
    }

    #[test]
    fn the_bottom_handle_scales_from_the_top() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Bottom);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 0.5), PLAIN);
        same(&got(&a, &g), &[(0, 0.5), (SEL.0, 0.5), (SEL.0, 0.75), (3 * BAR, 0.625), (SEL.1, 0.75), (SEL.1, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
    }

    #[test]
    fn shift_is_a_tenth() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 0.5), (true, false, false));
        assert!((d.warp.quad.top[0] - 1.05).abs() < 1e-3, "{:?}", d.warp.quad);
    }

    #[test]
    fn mirrored_vertically_the_middle_stays() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, -0.25), MIRROR);
        same(&got(&a, &g), &[(0, 0.5), (SEL.0, 0.5), (3 * BAR, 0.375), (SEL.1, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
    }

    /// Values stop at the range; nothing is lost while the drag goes on.
    #[test]
    fn values_stop_at_the_range_and_come_back() {
        let (mut a, g) = song();
        let before = env(&a, &g);
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 9.0), PLAIN);
        same(&got(&a, &g)[2..5], &[(SEL.0, 1.0), (3 * BAR, 1.0), (SEL.1, 1.0)]);
        pull(&mut d, &mut a, &g, 0.0, 0.0, PLAIN);
        assert_eq!(env(&a, &g), before, "dragged back: exactly as it was");
    }

    #[test]
    fn a_handle_stops_at_the_one_it_faces() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, -5.0), PLAIN);
        assert_eq!(d.warp.quad.top, d.warp.quad.bot, "flat, not flipped");
        let (mut a, g) = song();
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, -5.0), MIRROR);
        assert_eq!((d.warp.quad.top, d.warp.quad.bot), ([0.5; 2], [0.5; 2]));
    }

    // ── Horizontal ──

    #[test]
    fn the_right_handle_stretches_on_the_grid_and_removes_the_points_it_passes() {
        let (mut a, g) = song();
        let before = env(&a, &g);
        let mut d = start(&a, &g, Right);
        let dx = wide(&a, BAR as f32 * 2.0 + a.grid().ticks as f32 * 0.3);
        pull(&mut d, &mut a, &g, dx, 0.0, PLAIN);
        same(&got(&a, &g), &[(0, 0.5), (SEL.0, 0.5), (4 * BAR, 0.25), (6 * BAR, 0.5)]);
        assert_eq!((d.warp.quad.l, d.warp.quad.r), (SEL.0, 6 * BAR));
        pull(&mut d, &mut a, &g, 0.0, 0.0, PLAIN);
        assert_eq!(env(&a, &g), before, "the passed points come back until the drop");
    }

    /// Inwards: the outside is as it was from the old edge on.
    #[test]
    fn the_right_handle_squeezes() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Right);
        let dx = wide(&a, -(BAR as f32));
        pull(&mut d, &mut a, &g, dx, 0.0, PLAIN);
        same(&got(&a, &g), &[(0, 0.5), (SEL.0, 0.5), (SEL.0 + BAR / 2, 0.25), (3 * BAR, 0.5), (SEL.1, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
    }

    #[test]
    fn the_left_handle_never_goes_before_the_start() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Left);
        let dx = wide(&a, -9.0 * BAR as f32);
        pull(&mut d, &mut a, &g, dx, 0.0, PLAIN);
        same(&got(&a, &g), &[(0, 0.5), (2 * BAR, 0.25), (4 * BAR, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
    }

    #[test]
    fn mirrored_horizontally_both_edges_move_apart() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Right);
        let dx = wide(&a, BAR as f32);
        pull(&mut d, &mut a, &g, dx, 0.0, MIRROR);
        assert_eq!((d.warp.quad.l, d.warp.quad.r), (BAR, 5 * BAR));
        same(&got(&a, &g), &[(0, 0.5), (BAR, 0.5), (3 * BAR, 0.25), (5 * BAR, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
    }

    #[test]
    fn the_bypass_key_leaves_the_grid() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Right);
        pull(&mut d, &mut a, &g, 7.0, 0.0, (false, false, true));
        let want = SEL.1 as f64 + a.view.px_to_ticks(7.0);
        assert!((d.warp.quad.r as f64 - want).abs() <= 1.0, "{:?} {want}", d.warp.quad);
    }

    /// Dragged past the other edge, one grid step is left; off the grid, one
    /// tick, and no tick holds more than a jump.
    #[test]
    fn a_squeeze_stops_at_the_other_edge() {
        let (mut a, g) = song();
        let dx = wide(&a, -9.0 * BAR as f32);
        let mut d = start(&a, &g, Right);
        pull(&mut d, &mut a, &g, dx, 0.0, PLAIN);
        assert_eq!(d.warp.quad.r - d.warp.quad.l, a.grid().ticks);
        pull(&mut d, &mut a, &g, dx, 0.0, (false, false, true));
        assert_eq!(d.warp.quad.r, d.warp.quad.l + 1, "free: a tick");
        let t: Vec<u32> = got(&a, &g).iter().map(|p| p.0).collect();
        assert!(t.windows(3).all(|w| w[0] < w[2]) && t.is_sorted(), "{t:?}");
        pull(&mut d, &mut a, &g, dx, 0.0, (false, true, false));
        assert!(d.warp.quad.r > d.warp.quad.l, "mirrored: {:?}", d.warp.quad);
    }

    // ── Corners ──

    #[test]
    fn a_corner_skews_its_own_end() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, TopRight);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 0.4), PLAIN);
        same(&got(&a, &g), &[(0, 0.5), (SEL.0, 0.5), (3 * BAR, 0.3), (SEL.1, 0.7), (SEL.1, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
        let (mut a, g) = song();
        let mut d = start(&a, &g, BottomLeft);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 0.4), PLAIN);
        same(&got(&a, &g), &[(0, 0.5), (SEL.0, 0.5), (SEL.0, 0.7), (3 * BAR, 0.4), (SEL.1, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
    }

    /// Mirrored: the diagonal corner goes the other way.
    #[test]
    fn a_mirrored_corner_moves_the_diagonal_one() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, TopRight);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 0.2), MIRROR);
        let q = d.warp.quad;
        assert!((q.top[1] - 1.2).abs() < 1e-3 && (q.bot[0] + 0.2).abs() < 1e-3, "{q:?}");
        assert_eq!((q.top[0], q.bot[1]), (1.0, 0.0));
    }

    #[test]
    fn each_handle_keeps_to_its_axis() {
        for h in [Top, Bottom, TopLeft, TopRight, BottomLeft, BottomRight] {
            let (mut a, g) = song();
            let mut d = start(&a, &g, h);
            let (dx, up) = (wide(&a, BAR as f32), tall(&g, 0.2));
            pull(&mut d, &mut a, &g, dx, up, PLAIN);
            assert!((d.warp.quad.l, d.warp.quad.r) == SEL && !d.warp.quad.level(), "{h:?}");
        }
        for h in [Left, Right] {
            let (mut a, g) = song();
            let mut d = start(&a, &g, h);
            let (dx, up) = (wide(&a, BAR as f32), tall(&g, 0.2));
            pull(&mut d, &mut a, &g, dx, up, PLAIN);
            assert!(d.warp.quad.level() && (d.warp.quad.l, d.warp.quad.r) != SEL, "{h:?}");
        }
    }

    // ── The envelope ──

    /// The selection's edges needn't be breakpoints: they become ones.
    #[test]
    fn edges_between_breakpoints_are_pinned() {
        let (mut a, g) = lane(&[(0, 0.2), (8 * BAR, 1.0)]);
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, -0.5), PLAIN);
        same(&got(&a, &g), &[(0, 0.2), (SEL.0, 0.4), (SEL.0, 0.2), (SEL.1, 0.3), (SEL.1, 0.6), (8 * BAR, 1.0)]);
    }

    /// Jumps on both edges: their outer sides stay.
    #[test]
    fn jumps_on_the_edges_keep_their_outer_sides() {
        let (mut a, g) = lane(&[(0, 0.9), (SEL.0, 0.9), (SEL.0, 0.4), (SEL.1, 0.4), (SEL.1, 0.9), (6 * BAR, 0.9)]);
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, -0.5), PLAIN);
        same(&got(&a, &g), &[(0, 0.9), (SEL.0, 0.9), (SEL.0, 0.2), (SEL.1, 0.2), (SEL.1, 0.9), (6 * BAR, 0.9)]);
    }

    #[test]
    fn curves_are_kept() {
        let (mut a, g) = song();
        a.automation.edit(&g.key).set_curve(2, 0.6);
        a.automation.edit(&g.key).set_curve(3, 0.4);
        let mut d = start(&a, &g, Right);
        let dx = wide(&a, -(BAR as f32));
        pull(&mut d, &mut a, &g, dx, 0.0, PLAIN);
        let e = env(&a, &g);
        let c = |t: u32| e.points.iter().find(|p| p.t == t).unwrap().c;
        assert_eq!((c(SEL.0 + BAR / 2), c(SEL.1)), (0.6, 0.4), "inside, and after the selection");
        assert_eq!(c(3 * BAR), 0.0, "the line across what was vacated is straight");
    }

    #[test]
    fn a_stepped_parameter_stays_on_its_steps() {
        let (mut a, mut g) = song();
        g.param.stepped = true;
        let mut d = start(&a, &g, TopLeft);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 0.33), PLAIN);
        let e = env(&a, &g);
        let mid = e.points.iter().find(|p| p.t == 3 * BAR).unwrap();
        assert!(mid.v.fract() == 0.0 && !d.warp.quad.level(), "{mid:?}");
    }

    // ── Gestures ──

    #[test]
    fn a_small_move_is_a_click() {
        let (mut a, g) = song();
        let before = env(&a, &g);
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 2.0, 2.0, PLAIN);
        assert_eq!(env(&a, &g), before);
    }

    /// A second drag goes on from the first one's box (a flattened selection
    /// can be pulled open again); after another edit it starts anew.
    #[test]
    fn a_second_drag_continues_the_first() {
        let (mut a, g) = song();
        let before = got(&a, &g);
        let mut d = start(&a, &g, Top);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, -1.0), PLAIN);
        same(&got(&a, &g)[2..5], &[(SEL.0, 0.0), (3 * BAR, 0.0), (SEL.1, 0.0)]);
        let last = d.warp;
        assert_eq!(quad_of(&g, SEL, &env(&a, &g), Some(&last)), last.quad);
        let mut d = WarpDrag::new(&g, &env(&a, &g), SEL, Some(&last), Top, (100.0, 100.0));
        pull(&mut d, &mut a, &g, 0.0, tall(&g, 1.0), PLAIN);
        same(&got(&a, &g), &before);
        a.automation.edit(&g.key).points[2].v = 0.0;
        assert_eq!(quad_of(&g, SEL, &env(&a, &g), Some(&d.warp)), Quad::new(SEL.0, SEL.1));
    }

    /// The same after a horizontal stretch (the selection has followed).
    #[test]
    fn a_horizontal_stretch_can_be_taken_back() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Right);
        let dx = wide(&a, -(BAR as f32));
        pull(&mut d, &mut a, &g, dx, 0.0, PLAIN);
        let last = d.warp;
        let sel = (last.quad.l, last.quad.r);
        assert_eq!(sel, (2 * BAR, 3 * BAR));
        let mut d = WarpDrag::new(&g, &env(&a, &g), sel, Some(&last), Right, (100.0, 100.0));
        pull(&mut d, &mut a, &g, -dx, 0.0, PLAIN);
        same(&got(&a, &g), &[(0, 0.5), (2 * BAR, 0.5), (3 * BAR, 0.25), (4 * BAR, 0.5), (5 * BAR, 0.75), (6 * BAR, 0.5)]);
    }

    /// One drag of many moves is one undo step, and undo restores it all.
    #[test]
    fn a_drag_is_one_undo_step() {
        let (mut a, g) = song();
        let p = crate::instruments::default_params();
        let before = env(&a, &g);
        let mut h = History::new(Doc::of(&a, 120.0, p));
        let mut d = start(&a, &g, Right);
        for i in 1..=20 {
            let dx = wide(&a, BAR as f32 * i as f32 * 0.1);
            pull(&mut d, &mut a, &g, dx, 0.0, PLAIN);
        }
        assert!(h.commit(Doc::of(&a, 120.0, p)));
        assert_eq!(h.steps().0, 1);
        h.undo(Doc::of(&a, 120.0, p)).unwrap().apply_to(&mut a);
        assert_eq!(env(&a, &g), before);
        assert!(!h.can_undo());
    }

    // ── Geometry ──

    #[test]
    fn eight_handles_on_the_four_px_grid_round_the_selection() {
        let (a, g) = song();
        let q = Quad::new(SEL.0, SEL.1);
        let s = spots(&a, &g, &q);
        assert_eq!(s.len(), 8);
        let x = |t: u32| a.view.tick_to_x(t as f64) as f32;
        let at = |h: Handle| s.iter().find(|s| s.0 == h).unwrap().1;
        let near = |p: (f32, f32), q: (f32, f32)| assert!((p.0 - q.0).abs() < 0.01 && (p.1 - q.1).abs() < 0.01, "{p:?} {q:?}");
        let (t, b) = (g.top + 8.0, g.top + g.h - 8.0);
        near(at(TopLeft), (x(SEL.0) - 8.0, t));
        near(at(BottomLeft), (x(SEL.0) - 8.0, b));
        near(at(Left), (x(SEL.0) - 8.0, (t + b) / 2.0));
        near(at(TopRight), (x(SEL.1) + 8.0, t));
        near(at(BottomRight), (x(SEL.1) + 8.0, b));
        near(at(Right), (x(SEL.1) + 8.0, (t + b) / 2.0));
        assert_eq!((at(Top).1, at(Bottom).1), (t, b));
        for (h, (x, y)) in s {
            assert_eq!(hit(&a, &g, &q, x + 3.0, y - 3.0), Some(h));
        }
    }

    /// A breakpoint on the selection's edge stays pressable: no handle's box
    /// is on it.
    #[test]
    fn handles_leave_the_edges_free() {
        let (a, g) = song();
        let q = Quad::new(SEL.0, SEL.1);
        assert_eq!(spots(&a, &g, &q).len(), 8);
        for t in [SEL.0, SEL.1] {
            let x = a.view.tick_to_x(t as f64) as f32;
            for y in 0..g.h as i32 {
                assert_eq!(hit(&a, &g, &q, x, g.top + y as f32), None);
            }
        }
    }

    /// Flat, skewed, taller than the lane, or one tick long: no two handles
    /// overlap, and all are in the lane.
    #[test]
    fn handles_never_overlap() {
        let (a, g) = song();
        for (r, top, bot) in [(SEL.1, [0.5, 0.5], [0.5, 0.5]), (SEL.1, [3.0, 0.1], [-2.0, 0.1]), (SEL.0 + 1, [1.0, 1.0], [0.0, 0.0]), (SEL.1, [0.0, 1.0], [0.0, 1.0])] {
            let s = spots(&a, &g, &Quad { l: SEL.0, r, top, bot });
            assert!(s.len() >= 6);
            for (i, p) in s.iter().enumerate() {
                assert!(p.1 .1 - 4.0 >= g.top && p.1 .1 + 4.0 <= g.top + g.h, "{p:?}");
                for o in &s[i + 1..] {
                    assert!((p.1 .0 - o.1 .0).abs() >= 8.0 || (p.1 .1 - o.1 .1).abs() >= 8.0, "{p:?} {o:?}");
                }
            }
        }
    }

    /// Every row height: each handle's box is on the lane's 4 px grid,
    /// vertically, with the same 4 px above the top row and below the bottom.
    #[test]
    fn every_row_heights_handles_are_on_the_grid() {
        let (a, mut g) = song();
        // Main's lane is 71 px (a pixel of its row is the divider's).
        for h in (72..=300).step_by(4).chain([71]) {
            g.h = h as f32;
            for (hd, (_, y)) in spots(&a, &g, &Quad::new(SEL.0, SEL.1)) {
                let top = y - g.top - SIZE * 0.5;
                assert!((top / 4.0).fract().abs() < 1e-3, "{hd:?} in {h}: {top}");
                assert!((4.0..=(h as f32 / 4.0).round() * 4.0 - 12.0).contains(&top), "{hd:?} in {h}: {top}");
            }
        }
    }

    /// An earlier transform's outline shows on a handle, a horizontal one's
    /// too, and not merely near the selection.
    #[test]
    fn a_hovered_handle_shows_the_earlier_transform() {
        let (mut a, g) = song();
        let mut d = start(&a, &g, Right);
        let dx = wide(&a, -(BAR as f32));
        pull(&mut d, &mut a, &g, dx, 0.0, PLAIN);
        let (l, r) = (d.warp.quad.l, d.warp.quad.r);
        let lanes = [g.clone()];
        let mut ed = autolanes::Editor::default();
        ed.sel = Some(autolanes::LaneSel { key: g.key.clone(), t0: l, t1: r });
        let at = spots(&a, &g, &d.warp.quad).into_iter().find(|s| s.0 == Left).unwrap().1;
        let x = |t: u32| a.view.tick_to_x(t as f64) as f32;
        // On the box's top edge, between the handles.
        let probe = ((x(l) + (x(r) - x(l)) * 0.25).round() as usize, (height(&g, 1.0) - g.top) as usize);
        let lit = |ed: &autolanes::Editor| (probe.1 - 1..=probe.1 + 1).map(|y| shot(&a, &g, ed)[y][probe.0]).max().unwrap();
        ed.hover_handles(&a, &lanes, false, at.0, at.1);
        assert_eq!(ed.handles.hot, Some(Left));
        let bare = lit(&ed);
        ed.handles.last = Some(d.warp);
        assert!(lit(&ed) > bare + 60, "on a handle: {} over {bare}", lit(&ed));
        ed.hover_handles(&a, &lanes, false, x(l) + 2.0 * OFF, g.top + 30.0);
        assert_eq!((ed.handles.hot, lit(&ed)), (None, bare), "near, on no handle");
    }

    /// At the song's start the left handles stay on screen.
    #[test]
    fn handles_at_the_start_are_on_screen() {
        let (a, g) = song();
        let s = spots(&a, &g, &Quad::new(0, 2 * BAR));
        assert!(s.len() == 8 && s.iter().all(|s| s.1 .0 >= 8.0), "{s:?}");
    }

    /// The editor's lanes as drawn, 800 px wide at 100 %, as grey levels.
    fn shot(a: &Arrangement, g: &LaneGeo, ed: &autolanes::Editor) -> Vec<Vec<u8>> {
        let (w, h) = (800, g.h as i32);
        let mut surface = vg::surfaces::raster_n32_premul((w, h)).unwrap();
        surface.canvas().clear(vg::Color::BLACK);
        let rect = vg::Rect::from_wh(w as f32, h as f32);
        autolanes::draw(surface.canvas(), a, (0.0, 120.0), std::slice::from_ref(g), rect, -g.top, 1.0, ed);
        let img = surface.image_snapshot();
        let px = img.peek_pixels().unwrap();
        (0..h).map(|y| (0..w).map(|x| px.get_color((x, y)).r()).collect()).collect()
    }

    /// Through the editor: the handles show only near the selection, never in
    /// Draw Mode, without a selection or without an envelope; the picture
    /// changes only then, and only inside their boxes.
    #[test]
    fn the_editor_shows_the_handles_on_hover_only() {
        let (mut a, g) = song();
        let q = Quad::new(SEL.0, SEL.1);
        let lanes = [g.clone()];
        let mut ed = autolanes::Editor::default();
        ed.sel = Some(autolanes::LaneSel { key: g.key.clone(), t0: SEL.0, t1: SEL.1 });
        let x = |a: &Arrangement, t: u32| a.view.tick_to_x(t as f64) as f32;
        let (mid, y) = (x(&a, 3 * BAR), g.top + 30.0);
        let bare = shot(&a, &g, &ed);

        assert!(!ed.hover_handles(&a, &lanes, false, x(&a, SEL.1) + 40.0, y), "far from it");
        assert!(!ed.hover_handles(&a, &lanes, true, mid, y), "Draw Mode");
        assert!(shot(&a, &g, &ed) == bare);

        assert!(ed.hover_handles(&a, &lanes, false, mid, y));
        let shown = shot(&a, &g, &ed);
        let boxes = spots(&a, &g, &q);
        let mut changed = 0;
        for (yy, (b, s)) in bare.iter().zip(&shown).enumerate() {
            for (xx, (b, s)) in b.iter().zip(s).enumerate() {
                if b != s {
                    changed += 1;
                    let inside = boxes.iter().any(|(_, (cx, cy))| (xx as f32 + 0.5 - cx).abs() <= 5.0 && (yy as f32 + 0.5 - (cy - g.top)).abs() <= 5.0);
                    assert!(inside, "a pixel outside every handle: {xx},{yy}");
                }
            }
        }
        assert!(changed >= 8 * 28, "eight 8 px borders: {changed}");

        for (h, (hx, hy)) in boxes {
            ed.hover_handles(&a, &lanes, false, hx, hy);
            assert_eq!(ed.handles.hot, Some(h));
        }
        assert!(ed.leave(&a) && ed.handles.hot.is_none());
        assert!(shot(&a, &g, &ed) == bare, "left: as it was");

        a.automation.envs.clear();
        assert!(!ed.hover_handles(&a, &lanes, false, mid, y), "no envelope");
        let (a, _) = song();
        ed.sel = None;
        assert!(!ed.hover_handles(&a, &lanes, false, mid, y), "no selection");
    }

    /// The side handles' centres are beyond the reach of a breakpoint on the
    /// selection's edge.
    #[test]
    fn a_handles_centre_is_beyond_an_edge_breakpoints_reach() {
        let (a, g) = song();
        let l = a.view.tick_to_x(SEL.0 as f64) as f32;
        let s = spots(&a, &g, &Quad::new(SEL.0, SEL.1));
        for (_, (x, _)) in s.iter().filter(|s| matches!(s.0, Left | TopLeft | BottomLeft)) {
            assert!(l - x > AUTO_HIT_POINT, "{x}");
        }
    }

    /// Undone, the transform no longer holds: the next drag starts anew.
    #[test]
    fn after_undo_the_box_starts_anew() {
        let (mut a, g) = song();
        let before = env(&a, &g);
        let mut d = start(&a, &g, TopRight);
        pull(&mut d, &mut a, &g, 0.0, tall(&g, -0.4), PLAIN);
        *a.automation.edit(&g.key) = before;
        assert_eq!(quad_of(&g, SEL, &env(&a, &g), Some(&d.warp)), Quad::new(SEL.0, SEL.1));
    }

    /// Drawn, measured in px at 100 % and 200 %: the handles' boxes, the
    /// hovered one filled, and in a drag the outline on the box.
    #[test]
    fn the_picture_has_the_handles_and_the_outline() {
        let (a, g) = song();
        for s in [1.0f32, 2.0] {
            let w = (wide(&a, 6.0 * BAR as f32) * s).ceil() as i32;
            let mut surface = vg::surfaces::raster_n32_premul((w, (g.h * s) as i32)).unwrap();
            surface.canvas().clear(vg::Color::BLACK);
            let q = Quad { top: [1.0, 0.5], ..Quad::new(SEL.0, SEL.1) };
            draw(surface.canvas(), &a, &g, &q, (0.0, -g.top * s), s, Some(Right), true);
            let img = surface.image_snapshot();
            let px = img.peek_pixels().unwrap();
            let lit = |x: f32, y: f32| px.get_color((x as i32, y as i32)).r();
            let spots = spots(&a, &g, &q);
            assert_eq!(spots.len(), 8);
            for (hd, (x, y)) in spots {
                let (l, t) = (((x - 4.0) * s).round(), ((y - g.top - 4.0) * s).round());
                let (m, e) = (4.0 * s, 8.0 * s - 1.0);
                for (dx, dy) in [(m, 0.0), (m, e), (0.0, m), (e, m)] {
                    assert!(lit(l + dx, t + dy) > 150, "{hd:?} edge at {s}x: {}", lit(l + dx, t + dy));
                }
                assert_eq!(lit(l + m, t + m) > 150, hd == Right, "only the hovered one is filled: {hd:?}");
            }
            // At 40 % of the way the skewed top edge is at 0.8.
            let x = a.view.tick_to_x(2.8 * BAR as f64) as f32 * s;
            let y = (g.y_of(au::denorm(&g.param, 0.8)) - g.top) * s;
            assert!((-2..=2).any(|d| lit(x, y + d as f32) > 60), "the outline at {s}x");
        }
    }
}
