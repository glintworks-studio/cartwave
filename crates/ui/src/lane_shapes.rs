//! Automation shapes (Live 12 manual 26.6.3): a lane's context menu inserts
//! one, into the lane's time selection, or at the insert marker one grid step
//! wide. Horizontally it fills that, vertically the parameter's range; a
//! discrete parameter takes only the square. One undo step.
//!
//! The waveforms go in as they are. The second row follows the parameter
//! values on either side (the same section): both ends of every ramp, and of
//! the ADSR, join them without a jump. The manual doesn't draw the ramps'
//! course in words. Ours: each goes through the top or the bottom of the
//! range; one set takes three quarters to get there and one to come back,
//! the other the reverse, so a ramp also does something where the values
//! beside it are equal.
//!
//! Also ours, where the manual says nothing: a waveform is one cycle (sine
//! from the middle upward, triangle from the bottom, square high first); the
//! ADSR's stages are a quarter each, with the sustain at the range's middle;
//! "discrete" is the registry's `stepped`; the menu's words and order within
//! the manual's two rows; a lane without automation counts as flat at the
//! parameter's own value; the last cell of the song doesn't run past its end;
//! the selection and the insert marker stay as they are. Outside the shape
//! the envelope keeps its values, also in the middle of a curved segment.

use vizia::prelude::*;

use crate::automation::{self as au, AutoKey, AutoOwner, Envelope, Pt};
use crate::edit::{MenuSite, Under};
use crate::params::Param;
use crate::state::{Arrangement, MenuAction, MenuItem, SubMenu, TimeSel, MAX_SONG_TICKS};
use crate::views::autolanes::{self, LaneGeo, LaneSel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Sine,
    Triangle,
    Sawtooth,
    InverseSawtooth,
    Square,
    RampToTop,
    RampToBottom,
    RampFromBottom,
    RampFromTop,
    Adsr,
}

impl Shape {
    /// In menu order: the manual's two rows, five each.
    pub const ALL: [Shape; 10] = [
        Shape::Sine,
        Shape::Triangle,
        Shape::Sawtooth,
        Shape::InverseSawtooth,
        Shape::Square,
        Shape::RampToTop,
        Shape::RampToBottom,
        Shape::RampFromBottom,
        Shape::RampFromTop,
        Shape::Adsr,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Shape::Sine => "Sine",
            Shape::Triangle => "Triangle",
            Shape::Sawtooth => "Sawtooth",
            Shape::InverseSawtooth => "Inverse Sawtooth",
            Shape::Square => "Square",
            Shape::RampToTop => "Ramp to Top",
            Shape::RampToBottom => "Ramp to Bottom",
            Shape::RampFromBottom => "Ramp from Bottom",
            Shape::RampFromTop => "Ramp from Top",
            Shape::Adsr => "ADSR",
        }
    }
}

/// Where a shape goes: the lane's owner and parameter (its place in the
/// owner's registry) and the ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeAt {
    pub owner: AutoOwner,
    pub param: usize,
    pub t0: u32,
    pub t1: u32,
}

impl ShapeAt {
    /// The lane's parameter and key (`None`: gone since the menu opened).
    fn lane(&self, a: &Arrangement) -> Option<(Param, AutoKey)> {
        let p = au::registry_for(&a.lanes, self.owner)?.into_iter().nth(self.param)?;
        let k = (self.owner, p.id.to_string());
        Some((p, k))
    }
}

/// Why a discrete parameter doesn't take the other shapes.
pub const WHY_DISCRETE: &str = "Discrete steps: only the square fits.";

/// Where a right-click at lane-space `y` inserts (`None`: not in a lane): the
/// lane's time selection, else the clips' where it covers the track, else one
/// grid step at the insert marker.
pub fn site_at(a: &Arrangement, lanes: &[LaneGeo], sel: Option<&LaneSel>, time: Option<TimeSel>, y: f32) -> Option<ShapeAt> {
    let g = lanes.iter().find(|g| g.contains(y))?;
    let param = au::registry_for(&a.lanes, g.key.0)?.iter().position(|p| p.id == g.param.id)?;
    let own = sel.filter(|s| s.key == g.key).map(|s| (s.t0, s.t1));
    let clips = time.filter(|t| (t.lane0..=t.lane1).contains(&g.track)).map(|t| (t.start, t.end));
    let (t0, t1) = own.or(clips).unwrap_or_else(|| {
        let step = a.grid().ticks;
        let t = if a.insert.0 < MAX_SONG_TICKS { a.insert.0 } else { MAX_SONG_TICKS - step };
        (t, (t + step).min(MAX_SONG_TICKS))
    });
    (t1 > t0).then_some(ShapeAt { owner: g.key.0, param, t0, t1 })
}

/// The shapes as menu items; a discrete parameter's others are off (26.6.3).
pub fn menu(a: &Arrangement, at: ShapeAt) -> Vec<MenuItem> {
    let discrete = at.lane(a).is_some_and(|(p, _)| p.stepped);
    let mut v: Vec<MenuItem> = Shape::ALL
        .into_iter()
        .map(|s| MenuItem::new(MenuAction::InsertShape(at, s), s.name()).off_if(discrete && s != Shape::Square, WHY_DISCRETE))
        .collect();
    v.insert(5, MenuItem::sep());
    v
}

/// The menu site of a right-click in a lane at (tick, lane-space y) over
/// `under` (`None`: not in a lane): in the lane's time selection, or anywhere
/// else in it.
pub fn menu_site(a: &Arrangement, lanes: &[LaneGeo], sel: Option<&LaneSel>, time: Option<TimeSel>, (t, y): (f64, f32), under: Under) -> Option<MenuSite> {
    crate::simplify::selection_at(a, lanes, sel, t, y)
        .map(|at| MenuSite::AutoTime(at, under))
        .or_else(|| site_at(a, lanes, sel, time, y).map(|at| MenuSite::AutoLane(at, under)))
}

/// What a lane adds to the context menu of its place (`edit.rs`).
pub fn item(at: ShapeAt) -> MenuItem {
    MenuItem::new(MenuAction::Sub(SubMenu::Shapes(at)), "Insert Shape")
}

/// The curve a segment needs to go through `r` of its way halfway along.
fn through(r: f64) -> f32 {
    (2.0 * r - 1.0) as f32
}

/// The shape's points over `len` ticks, from 0. `before`, `after`: the
/// envelope's values beside it.
fn points(shape: Shape, p: &Param, len: u32, before: f32, after: f32) -> Vec<Pt> {
    let at = |n: u32, of: u32| (len as u64 * n as u64 / of as u64) as u32;
    let v = |x: f32| au::denorm(p, x);
    let (lo, hi) = (v(0.0), v(1.0));
    let pt = |n: u32, of: u32, v: f32| Pt::new(at(n, of), v);
    let line = |a: f32, b: f32| vec![Pt::new(0, a), Pt::new(len, b)];
    // A ramp: from the value before to the value after, through `x` at `n` / 4.
    let via = |n: u32, x: f32| vec![pt(0, 4, before), pt(n, 4, x), pt(4, 4, after)];
    match shape {
        Shape::Sine => {
            // Curved pieces, each through the sine halfway along.
            const N: u32 = 16;
            let s = |i: f64| (i / N as f64 * std::f64::consts::TAU).sin();
            (0..=N)
                .map(|i| {
                    let x = i as f64;
                    let c = if i == N { 0.0 } else { through((s(x + 0.5) - s(x)) / (s(x + 1.0) - s(x))) };
                    Pt { c, ..pt(i, N,v((0.5 + 0.5 * s(x)) as f32)) }
                })
                .collect()
        }
        Shape::Triangle => vec![pt(0, 2, lo), pt(1, 2, hi), pt(2, 2, lo)],
        Shape::Sawtooth => line(lo, hi),
        Shape::InverseSawtooth => line(hi, lo),
        Shape::Square => vec![pt(0, 2, hi), pt(1, 2, hi), pt(1, 2, lo), pt(2, 2, lo)],
        Shape::RampToTop => via(3, hi),
        Shape::RampToBottom => via(3, lo),
        Shape::RampFromBottom => via(1, lo),
        Shape::RampFromTop => via(1, hi),
        Shape::Adsr => vec![pt(0, 4, before), pt(1, 4, hi), pt(2, 4, v(0.5)), pt(3, 4, v(0.5)), pt(4, 4, after)],
    }
}

/// A point at `t` inside a segment, which keeps its course: the two pieces of
/// a curve `x / (x + (1 − x) k)` are such curves too, their k the ratios of
/// the denominator at the split and at its ends.
fn split(e: &mut Envelope, t: u32) {
    // (`segment_at` is only for ticks from the first point on.)
    if e.points.first().is_none_or(|p| p.t >= t) {
        return;
    }
    let Some(i) = e.segment_at(t as f64).filter(|i| e.points[*i].t < t) else { return };
    let (a, b) = (e.points[i], e.points[i + 1]);
    let Some(v) = e.value_at(t as f64) else { return };
    let c = (a.c as f64).clamp(-0.98, 0.98);
    let k = (1.0 - c) / (1.0 + c);
    let x = (t - a.t) as f64 / (b.t - a.t) as f64;
    let d = x + (1.0 - x) * k;
    let curve = |k: f64| ((1.0 - k) / (1.0 + k)) as f32;
    e.points[i].c = curve(k / d);
    e.points.insert(i + 1, Pt { t, v, c: curve(d) });
}

/// Inserts `shape`. Returns whether it did (a discrete parameter takes only
/// the square; the lane may be gone).
pub fn apply(a: &mut Arrangement, (master_db, bpm): (f32, f32), at: ShapeAt, shape: Shape) -> bool {
    let Some((p, key)) = at.lane(a) else { return false };
    if (p.stepped && shape != Shape::Square) || at.t1 <= at.t0 {
        return false;
    }
    let (t0, t1) = (at.t0, at.t1);
    let flat = match a.automation.get(&key) {
        Some(_) => None,
        None => {
            let track = a.lanes.iter().position(|l| AutoOwner::Track(l.id) == at.owner).unwrap_or(usize::MAX);
            let g = LaneGeo { track, k: 0, key: key.clone(), param: p.clone(), top: 0.0, h: 0.0, stepped: false, overridden: false };
            Some(autolanes::static_value(a, (master_db, bpm), &g))
        }
    };
    let e = a.automation.edit(&key);
    if let Some(v) = flat {
        *e = Envelope::new(vec![Pt::new(t0, v), Pt::new(t1, v)]);
    }
    split(e, t0);
    split(e, t1);
    // The values just outside, and the curve that leaves the far edge.
    let first = e.points.partition_point(|q| q.t < t0);
    let last = e.points.partition_point(|q| q.t <= t1);
    let before = e.points.get(first).filter(|q| q.t == t0).map(|q| q.v).or_else(|| e.value_at(t0 as f64));
    let end = last.checked_sub(1).map(|i| e.points[i]).filter(|q| q.t == t1);
    let after = end.map(|q| q.v).or_else(|| e.value_at(t1 as f64));
    let (Some(before), Some(after)) = (before, after) else { return false };
    let clip = points(shape, &p, t1 - t0, before, after);
    e.paste(t0, t1 - t0, &clip);
    if let Some(i) = e.points.iter().rposition(|q| q.t == t1) {
        e.points[i].c = end.map_or(0.0, |q| q.c);
    }
    true
}

impl crate::AppState {
    /// The menu item was chosen: one undo step.
    pub(crate) fn insert_shape(&mut self, at: ShapeAt, shape: Shape) {
        let master = (self.s.master_db.get_untracked(), self.s.transport.with_untracked(|t| t.bpm));
        let mut done = false;
        self.s.arrangement.update(|a| done = apply(a, master, at, shape));
        if crate::dev::enabled() {
            eprintln!("dev: insert shape {shape:?} {at:?} {done}");
        }
        if done {
            self.commit();
            self.set_status(format!("Inserted an automation shape: {}.", shape.name()));
        }
    }
}

#[cfg(test)]
#[path = "lane_shapes_tests.rs"]
mod tests;
