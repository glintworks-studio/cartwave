//! Draw Mode in an automation lane (Live 12 manual 26.6.2): flat steps as
//! wide as the grid while Snap to Grid is on, freehand while it is off. The
//! bypass key inverts that for as long as it is held (manual 6.10), also in
//! the middle of a stroke.
//!
//! Ours, where the manual says nothing: a freehand click draws one pixel
//! column; a discrete parameter holds each value until the next (26.6.1: no
//! diagonals); the release drops the points that move the line less than half
//! a pixel.

use super::autolanes::LaneGeo;
use crate::automation::{self as au, AutoKey, Envelope, Pt};
use crate::state::Arrangement;
use crate::theme::tokens::AUTO_INSET;

/// One press-drag-release in Draw Mode.
#[derive(Clone, Debug, Default)]
pub struct Stroke {
    /// Where the last step was drawn (tick, y); `None` while freehand.
    stepped: Option<(f64, f32)>,
    /// Where the freehand line is (tick, value); `None` while drawing steps.
    last: Option<(u32, f32)>,
    /// The pixel column ahead of `last` a click or a vertical move drew, and
    /// whether the mouse last moved left.
    col: (u32, u32),
    left: bool,
    /// The ticks drawn freehand so far, and half a pixel in values.
    drawn: Option<(u32, u32)>,
    half_px: f32,
}

impl Stroke {
    /// The mouse is at lane-space (`x`, `y`) with the button down.
    pub fn draw(&mut self, a: &mut Arrangement, g: &LaneGeo, x: f32, y: f32, key: bool) {
        let v = g.v_of(y);
        let step = a.step_held(key);
        if step.on {
            (self.last, self.col) = (None, (u32::MAX, 0));
            let t = a.view.x_to_tick(x as f64).max(0.0);
            let (t0, y0) = self.stepped.replace((t, y)).unwrap_or((t, y));
            let cell = t as u32 / step.ticks * step.ticks;
            // The cells between two moves get what the straight line between
            // them leaves each with, as a slow drag does (ours: 26.6.2 says
            // nothing of it).
            let value = |c: u32| {
                if c == cell {
                    return v;
                }
                let leave = if t > t0 { c + step.ticks } else { c } as f64;
                g.v_of(y0 + (y - y0) * ((leave - t0) / (t - t0)) as f32)
            };
            a.automation.edit(&g.key).draw_steps(t.min(t0) as u32, t.max(t0) as u32 + 1, step.ticks, value);
            return;
        }
        self.stepped = None;
        let range = au::denorm(&g.param, 1.0) - au::denorm(&g.param, 0.0);
        self.half_px = 0.5 * range / (g.h - 2.0 * AUTO_INSET - 1.0).max(1.0);
        let t = a.view.x_to_tick(x as f64).max(0.0).round() as u32;
        let px = (a.view.px_to_ticks(1.0).round() as u32).max(1);
        let hold = g.param.stepped;
        // The stroke's new piece: its points (absolute ticks), in time order.
        // It also covers a column it only got part of the way through.
        let pts = match self.last {
            Some((lt, lv)) if t > lt => {
                self.left = false;
                let end = if hold { t.saturating_add(px) } else { t }.max(self.col.1);
                vec![Pt::new(lt, lv), Pt::new(t, if hold { lv } else { v }), Pt::new(t, v), Pt::new(end, v)]
            }
            Some((lt, lv)) if t < lt => {
                self.left = true;
                let start = t.min(self.col.0);
                vec![Pt::new(start, v), Pt::new(t, v), Pt::new(lt, if hold { v } else { lv })]
            }
            _ => {
                self.col = if self.left { (t.saturating_sub(px), t) } else { (t, t.saturating_add(px)) };
                vec![Pt::new(self.col.0, v), Pt::new(self.col.1, v)]
            }
        };
        self.last = Some((t, v));
        let (lo, hi) = (pts[0].t, pts[pts.len() - 1].t);
        if t < self.col.0 || t > self.col.1 {
            self.col = (u32::MAX, 0);
        }
        let clip: Vec<Pt> = pts.into_iter().map(|p| Pt { t: p.t - lo, ..p }).collect();
        a.automation.edit(&g.key).paste(lo, hi - lo, &clip);
        let (a0, a1) = self.drawn.unwrap_or((lo, hi));
        self.drawn = Some((a0.min(lo), a1.max(hi)));
    }

    /// The button came up.
    pub fn finish(self, a: &mut Arrangement, key: &AutoKey) {
        if let Some((t0, t1)) = self.drawn {
            thin(a.automation.edit(key), t0, t1, self.half_px);
        }
    }
}

/// Drops the points of `t0 ..= t1` the straight lines between the others stay
/// within `tol` of (Ramer-Douglas-Peucker on the value, in each run between
/// two jumps), and the points inside a jump (three on one tick).
fn thin(env: &mut Envelope, t0: u32, t1: u32, tol: f32) {
    let lo = env.points.partition_point(|p| p.t < t0);
    let hi = env.points.partition_point(|p| p.t <= t1);
    let pts = &env.points[lo..hi];
    let mut keep = vec![false; pts.len()];
    let mut i = 0;
    while i < pts.len() {
        let mut j = i;
        while j + 1 < pts.len() && pts[j + 1].t > pts[j].t && pts[j].c == 0.0 {
            j += 1;
        }
        // A point alone on a tick between two others of it plays nothing.
        let inside = i == j && i > 0 && j + 1 < pts.len() && pts[i - 1].t == pts[i].t && pts[j + 1].t == pts[i].t;
        keep[i] = !inside;
        keep[j] = !inside;
        let mut todo = vec![(i, j)];
        while let Some((i, j)) = todo.pop() {
            let (p, q) = (pts[i], pts[j]);
            let off = |k: usize| (p.v + (q.v - p.v) * ((pts[k].t - p.t) as f32 / (q.t - p.t) as f32) - pts[k].v).abs();
            if let Some(k) = (i + 1..j).max_by(|a, b| off(*a).total_cmp(&off(*b))).filter(|k| off(*k) > tol) {
                keep[k] = true;
                todo.push((i, k));
                todo.push((k, j));
            }
        }
        i = j + 1;
    }
    let mut k = 0usize;
    env.points.retain(|_| {
        k += 1;
        (k - 1).checked_sub(lo).and_then(|m| keep.get(m)).copied().unwrap_or(true)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{AutoOwner, Pt};
    use crate::views::autolanes;

    /// A studio track with its lane of parameter `id`, Snap to Grid as given.
    fn lane(id: &str, snap: bool) -> (Arrangement, LaneGeo) {
        let mut a = Arrangement::new_project();
        let owner = AutoOwner::Track(a.lanes[0].id);
        a.automation.shown.insert(owner, vec![id.into()]);
        a.set_auto_mode(true);
        a.grid_opts.snap = snap;
        let g = autolanes::lanes(&a).into_iter().find(|g| g.track == 0 && g.param.id == id).expect("the lane");
        (a, g)
    }

    /// A stroke along y = f(x), one move per `step` px, then the release.
    fn stroke(a: &mut Arrangement, g: &LaneGeo, xs: impl Iterator<Item = f32>, f: impl Fn(f32) -> f32, key: bool) {
        let mut s = Stroke::default();
        for x in xs {
            s.draw(a, g, x, f(x), key);
        }
        s.finish(a, &g.key);
    }

    fn pts<'a>(a: &'a Arrangement, g: &LaneGeo) -> &'a [Pt] {
        &a.automation.get(&g.key).expect("an envelope").points
    }

    /// Every segment's ticks lie on grid lines (what steps look like).
    fn on_grid(a: &Arrangement, g: &LaneGeo) -> bool {
        pts(a, g).iter().all(|p| p.t % a.grid().ticks == 0)
    }

    fn mid(g: &LaneGeo) -> f32 {
        g.top + g.h * 0.5
    }

    #[test]
    fn with_the_grid_on_it_draws_steps() {
        let (mut a, g) = lane("track.gain", true);
        stroke(&mut a, &g, (10..60).map(|x| x as f32), |x| mid(&g) + (x - 35.0) * 0.5, false);
        assert!(on_grid(&a, &g), "{:?}", pts(&a, &g));
    }

    /// Manual 26.6.2: a click's step is one cell of the grid in effect, at every
    /// size and zoom, straight and triplet.
    #[test]
    fn a_step_is_as_wide_as_the_grid() {
        use crate::state::{Snap, TICKS_PER_BAR};
        for ppb in [24.0, 48.0, 92.0, 160.0, 320.0, 640.0] {
            for adaptive in [false, true] {
                for triplet in [false, true] {
                    for snap in Snap::ALL {
                        let (mut a, g) = lane("track.gain", true);
                        a.view.px_per_tick = ppb / TICKS_PER_BAR as f64;
                        a.snap = snap;
                        a.grid_opts.adaptive = adaptive;
                        a.grid_opts.triplet = triplet;
                        a.automation.edit(&g.key).add(0, -30.0);
                        let grid = a.grid().ticks;
                        stroke(&mut a, &g, std::iter::once(333.0), |_| g.top + 12.0, false);
                        let cell = a.view.x_to_tick(333.0) as u32 / grid * grid;
                        let v = g.v_of(g.top + 12.0);
                        let drawn: Vec<u32> = pts(&a, &g).iter().filter(|p| p.v == v).map(|p| p.t).collect();
                        assert_eq!(drawn, [cell, cell + grid], "{ppb} px per bar, {snap:?}, adaptive {adaptive}, triplet {triplet}");
                    }
                }
            }
        }
    }

    /// A fast drag (four cells between moves) draws every cell it crosses, and
    /// what a slow drag along the same line draws.
    #[test]
    fn a_fast_drag_skips_no_cell() {
        for id in ["track.gain", "voice.unison"] {
            for dir in [1, -1] {
                let run = |dx: f32| {
                    let (mut a, g) = lane(id, true);
                    let n = (300.0 / dx) as i32;
                    let xs = (0..=n).map(|i| if dir > 0 { 50.0 + dx * i as f32 } else { 350.0 - dx * i as f32 });
                    stroke(&mut a, &g, xs, |x| mid(&g) + (x - 200.0) * 0.1, false);
                    (a, g)
                };
                let ((fast, g), (slow, _)) = (run(25.0), run(0.25));
                let (f, s) = (fast.automation.get(&g.key).unwrap(), slow.automation.get(&g.key).unwrap());
                let grid = fast.grid().ticks;
                let cells = (fast.view.x_to_tick(50.0) as u32 / grid)..=(fast.view.x_to_tick(350.0) as u32 / grid);
                for c in cells {
                    let t = (c * grid) as f64 + grid as f64 / 2.0;
                    let (vf, vs) = (f.value_at(t).unwrap(), s.value_at(t).unwrap());
                    let d = (g.y_of(vf) - g.y_of(vs)).abs();
                    if g.param.stepped {
                        assert_eq!(vf, vf.round(), "{id}: a whole step");
                    }
                    let step = (g.y_of(1.0) - g.y_of(2.0)).abs();
                    let tol = if g.param.stepped { step + 0.01 } else { 0.2 };
                    assert!(d <= tol, "{id}, direction {dir}, cell {c}: {d} px off");
                }
                assert!(on_grid(&fast, &g) && pts(&fast, &g).windows(2).all(|w| w[0].t == w[1].t || w[1].t - w[0].t == grid), "{id}: each cell its own step");
            }
        }
    }

    /// Alt held for part of a stroke: the freehand piece isn't overdrawn, and
    /// the steps start again at the mouse (no line across the gap).
    #[test]
    fn steps_after_a_bypass_start_at_the_mouse() {
        let (mut a, g) = lane("track.gain", true);
        a.automation.edit(&g.key).add(0, -30.0);
        let mut s = Stroke::default();
        let (hi, lo) = (g.top + 12.0, g.top + g.h - 12.0);
        s.draw(&mut a, &g, 50.0, hi, false);
        s.draw(&mut a, &g, 60.0, lo, true);
        s.draw(&mut a, &g, 200.0, lo, true);
        s.draw(&mut a, &g, 300.0, hi, false);
        s.finish(&mut a, &g.key);
        let at = |x: f32| a.automation.get(&g.key).unwrap().value_at(a.view.x_to_tick(x as f64)).unwrap();
        assert!((g.y_of(at(130.0)) - lo).abs() < 1.0, "the freehand piece stays");
        assert!((g.y_of(at(250.0)) - hi).abs() > 10.0, "nothing drawn in between");
    }

    /// Off: the envelope follows the mouse within a pixel, at every column,
    /// with no step edges on grid lines.
    #[test]
    fn with_the_grid_off_it_draws_freehand() {
        for dir in [1, -1] {
            let (mut a, g) = lane("track.gain", false);
            let f = |x: f32| mid(&g) + ((x - 200.0) / 30.0).sin() * 20.0;
            let mut xs: Vec<f32> = (100..=300).map(|x| x as f32).collect();
            if dir < 0 {
                xs.reverse();
            }
            stroke(&mut a, &g, xs.into_iter(), f, false);
            let e = a.automation.get(&g.key).unwrap();
            for x in 101..300 {
                let v = e.value_at(a.view.x_to_tick(x as f64)).unwrap();
                let d = (g.y_of(v) - f(x as f32)).abs();
                assert!(d <= 1.0, "direction {dir}, x {x}: {d} px off");
            }
        }
    }

    /// A fast drag (40 px between moves) leaves no gap: straight between.
    #[test]
    fn freehand_joins_the_moves() {
        let (mut a, g) = lane("track.gain", false);
        let f = |x: f32| mid(&g) - 20.0 + (x - 100.0) * 0.2;
        stroke(&mut a, &g, (0..6).map(|i| 100.0 + 40.0 * i as f32), f, false);
        let e = a.automation.get(&g.key).unwrap();
        for x in 100..=300 {
            let v = e.value_at(a.view.x_to_tick(x as f64)).unwrap();
            assert!((g.y_of(v) - f(x as f32)).abs() <= 1.0, "x {x}");
        }
        // Straight: the release leaves no more points than it needs.
        assert!(pts(&a, &g).len() <= 6, "{:?}", pts(&a, &g));
    }

    /// The bypass key inverts it, both ways (6.10, 26.6.2).
    #[test]
    fn the_key_inverts_draw_mode() {
        let line = |g: &LaneGeo, x: f32| mid(g) + (x - 35.0) * 0.5;
        let (mut a, g) = lane("track.gain", true);
        stroke(&mut a, &g, (10..60).map(|x| x as f32), |x| line(&g, x), true);
        assert!(!on_grid(&a, &g), "grid on, key held: freehand");
        let (mut a, g) = lane("track.gain", false);
        stroke(&mut a, &g, (10..60).map(|x| x as f32), |x| line(&g, x), true);
        assert!(on_grid(&a, &g), "grid off, key held: steps");
    }

    /// Outside the stroke the envelope is what it was.
    #[test]
    fn freehand_keeps_the_outside() {
        for rev in [false, true] {
            let (mut a, g) = lane("track.gain", false);
            let (t0, t1) = (a.snap_x(100.0, false), a.snap_x(300.0, false));
            let before = {
                let e = a.automation.edit(&g.key);
                e.add(0, -10.0);
                e.add(9600, -2.0);
                e.clone()
            };
            let mut xs: Vec<f32> = (100..=300).map(|x| x as f32).collect();
            if rev {
                xs.reverse();
            }
            stroke(&mut a, &g, xs.into_iter(), |_| g.top + g.h - 12.0, false);
            let e = a.automation.get(&g.key).unwrap();
            let px = a.view.px_to_ticks(1.0).ceil() as u32 + 1;
            for t in (0..9600).step_by(60).filter(|t| *t < t0 || *t > t1 + px) {
                assert!((e.value_at(t as f64).unwrap() - before.value_at(t as f64).unwrap()).abs() < 0.01, "reverse {rev}, tick {t}");
            }
            assert!((e.value_at((t0 + t1) as f64 / 2.0).unwrap() - before.value_at((t0 + t1) as f64 / 2.0).unwrap()).abs() > 1.0, "drawn");
        }
    }

    /// A discrete parameter has no diagonals (26.6.1): freehand holds.
    #[test]
    fn freehand_on_a_discrete_parameter_is_stepped() {
        let (mut a, g) = lane("voice.unison", false);
        assert!(g.param.stepped);
        stroke(&mut a, &g, (100..=300).map(|x| x as f32), |x| g.top + g.h - 12.0 - (x - 100.0) * 0.2, false);
        let p = pts(&a, &g);
        assert!(p.iter().any(|q| q.v != p[0].v), "it moved: {p:?}");
        for w in p.windows(2) {
            assert!(w[0].t == w[1].t || w[0].v == w[1].v, "a diagonal: {w:?}");
        }
        assert!(p.windows(3).all(|w| !(w[0].t == w[1].t && w[1].t == w[2].t)), "three points on one tick: {p:?}");
    }

    /// A click draws one pixel column (something happens), not a grid step.
    #[test]
    fn a_freehand_click_draws_a_pixel_column() {
        let (mut a, g) = lane("track.gain", false);
        a.automation.edit(&g.key).add(0, -10.0);
        stroke(&mut a, &g, std::iter::once(150.0), |_| g.top + 12.0, false);
        let e = a.automation.get(&g.key).unwrap();
        let t = a.snap_x(150.0, false);
        let v = e.value_at(t as f64 + 1.0).unwrap();
        assert!((v - g.v_of(g.top + 12.0)).abs() < 0.01, "drawn at the mouse: {v}");
        let off = a.view.px_to_ticks(2.0) as u32 + 1;
        for u in [t - off, t + off] {
            assert!((e.value_at(u as f64).unwrap() + 10.0).abs() < 0.01, "a column wide, not a step");
        }
    }

    /// A long, smooth stroke is stored with few points, and stays within half
    /// a pixel of what was drawn.
    #[test]
    fn the_release_thins_the_stroke() {
        let (mut a, g) = lane("track.gain", false);
        let f = |x: f32| mid(&g) + ((x - 100.0) / 60.0).sin() * 20.0;
        let mut s = Stroke::default();
        for x in 100..=700 {
            s.draw(&mut a, &g, x as f32, f(x as f32), false);
        }
        let drawn = a.automation.get(&g.key).unwrap().clone();
        s.finish(&mut a, &g.key);
        let thin = a.automation.get(&g.key).unwrap();
        assert!(drawn.len() > 500 && thin.len() * 5 < drawn.len(), "{} of {} points", thin.len(), drawn.len());
        for t in (a.snap_x(100.0, false)..a.snap_x(700.0, false)).step_by(7) {
            let d = (g.y_of(thin.value_at(t as f64).unwrap()) - g.y_of(drawn.value_at(t as f64).unwrap())).abs();
            assert!(d <= 0.51, "tick {t}: {d} px off");
        }
    }
}
