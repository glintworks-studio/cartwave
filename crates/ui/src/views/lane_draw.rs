//! Draw Mode in an automation lane (Live 12 manual 26.6.2): flat steps as
//! wide as the grid while Snap to Grid is on, freehand while it is off. The
//! bypass key inverts that for as long as it is held (manual 6.10), also in
//! the middle of a stroke.

use super::autolanes::LaneGeo;
use crate::state::Arrangement;

/// One press-drag-release in Draw Mode.
#[derive(Clone, Debug, Default)]
pub struct Stroke {}

impl Stroke {
    /// The mouse is at lane-space (`x`, `y`) with the button down.
    pub fn draw(&mut self, a: &mut Arrangement, g: &LaneGeo, x: f32, y: f32, key: bool) {
        let _ = key;
        let v = g.v_of(y);
        let t = a.view.x_to_tick(x as f64).max(0.0) as u32;
        let grid = a.grid().ticks.max(1);
        a.automation.edit(&g.key).draw_steps(t, t + 1, grid, |_| v);
    }

    /// The button came up.
    pub fn finish(self, a: &mut Arrangement, key: &crate::automation::AutoKey) {
        let _ = (a, key);
    }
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
