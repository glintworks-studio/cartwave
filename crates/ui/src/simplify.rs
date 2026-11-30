//! Simplify Envelope (manual-refs R115; Live 12 manual 26.7.3): on a lane's
//! time selection, the fewest of its breakpoints that represent the curve,
//! joined by straight or curved segments.
//!
//! **Continuous parameters** (volume, pan, Main's gain) stay within
//! [`TOLERANCE`] of the parameter's range, measured against the envelope as
//! it was, over the whole curve and not only at its points. Silence stays
//! silence: a point at the fader's −inf is joined over only where the new
//! segment is −inf too, and nothing audible becomes silent.
//!
//! **Discrete parameters** have no tolerance: what they play is the value
//! rounded to a step, and every step stays, where it was. Only points within
//! a run of one step go.
//!
//! **The selection** takes the points on and between its edges. The first
//! and last of them stay bit for bit (the first one's curve may change: a
//! new segment starts there), with the last one's curve, so nothing outside
//! them changes; no point is added.
//!
//! **How.** A shortest path over the points: from each one, the points up to
//! [`WINDOW`] ahead that one segment can reach within the tolerance; fewest
//! segments win, then fewest curved ones. Repeated over what is left until
//! nothing more goes, always measured against the envelope as it was when the
//! command ran (a second command may move the curve by as much again), so a hold longer
//! than the window ends as two points too. All of it is off the audio thread
//! and only when asked for.

use crate::automation::{quantised, AutoKey, AutoOwner, Envelope, Pt, DB_FLOOR};
use crate::params::Param;
use crate::state::{Arrangement, MenuItem};
use crate::views::autolanes::{LaneGeo, LaneSel};

/// The most a continuous parameter's simplified curve may differ from the
/// original: this share of the parameter's range (0.38 dB of the fader's
/// 76 dB, half a step of pan).
pub const TOLERANCE: f64 = 0.005;

/// How many points ahead one segment is looked for in one pass.
const WINDOW: usize = 128;

/// The curves the editor can make (`Envelope::set_curve`).
const CURVE_MAX: f64 = 0.95;

/// A lane's time selection, as a context menu carries it: the owner, the
/// parameter (its place in the owner's registry) and the ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaneTime {
    pub owner: AutoOwner,
    pub param: usize,
    pub t0: u32,
    pub t1: u32,
}

impl LaneTime {
    /// The lane's parameter and key (`None`: gone since).
    fn lane(&self, a: &Arrangement) -> Option<(Param, AutoKey)> {
        let p = crate::automation::registry_for(&a.lanes, self.owner)?.into_iter().nth(self.param)?;
        let k = (self.owner, p.id.to_string());
        Some((p, k))
    }
}

/// One segment, as `chip::auto::eval_by` plays it: `v0 + dv · x / (x + (1 − x) k)`
/// with x from 0 to 1 over `t0 .. t0 + span`.
#[derive(Clone, Copy)]
struct Seg {
    t0: f64,
    span: f64,
    v0: f64,
    dv: f64,
    k: f64,
}

impl Seg {
    fn new(a: &Pt, b: &Pt, c: f32) -> Self {
        let c = (c as f64).clamp(-0.98, 0.98);
        Self { t0: a.t as f64, span: b.t as f64 - a.t as f64, v0: a.v as f64, dv: b.v as f64 - a.v as f64, k: (1.0 - c) / (1.0 + c) }
    }

    /// The denominator at `t`, linear in t: its value at 0 and its slope.
    fn den(&self) -> (f64, f64) {
        let m = (1.0 - self.k) / self.span;
        (self.k - m * self.t0, m)
    }

    fn at(&self, t: f64) -> f64 {
        let x = ((t - self.t0) / self.span).clamp(0.0, 1.0);
        self.v0 + self.dv * x / (x + (1.0 - x) * self.k)
    }
}

/// How far `new` is above and below one original segment `old` (a … b): the
/// extremes are at its ends or where the slopes are equal. Both slopes are
/// a constant over the square of a linear function, so there is at most one
/// such place inside and it has a closed form.
fn over_under(new: &Seg, a: &Pt, b: &Pt) -> (f64, f64) {
    let (da, db) = (new.at(a.t as f64) - a.v as f64, new.at(b.t as f64) - b.v as f64);
    let (mut hi, mut lo) = (da.max(db), da.min(db));
    if b.t > a.t {
        let old = Seg::new(a, b, a.c);
        let (p, q) = (new.dv * new.k / new.span, old.dv * old.k / old.span);
        if p * q > 0.0 {
            let (rp, rq) = (p.abs().sqrt(), q.abs().sqrt());
            let ((n0, n1), (o0, o1)) = (new.den(), old.den());
            let t = (rq * n0 - rp * o0) / (rp * o1 - rq * n1);
            if t > a.t as f64 && t < b.t as f64 {
                let d = new.at(t) - old.at(t);
                hi = hi.max(d);
                lo = lo.min(d);
            }
        }
    }
    (hi, lo)
}

/// The curve of a segment from the first to the last of `pts` that stays
/// within `tol` of them (0, straight, if that will do); `None`: none does.
fn fit(pts: &[Pt], tol: f64) -> Option<f32> {
    let (a, b) = (&pts[0], &pts[pts.len() - 1]);
    if a.t == b.t {
        // A jump: what lies between its two ends is never played.
        return Some(0.0);
    }
    // A segment never leaves its ends' values: neither may the points by more
    // than the tolerance.
    let (lo, hi) = (a.v.min(b.v) as f64 - tol, a.v.max(b.v) as f64 + tol);
    if pts.iter().any(|p| (p.v as f64) < lo || p.v as f64 > hi) {
        return None;
    }
    // Every value of the segment moves the same way with its curve, so the
    // curves that do form one interval, and a curve that fails says on which
    // side of it they lie.
    let rising = b.v > a.v;
    let (mut lo, mut hi) = (-CURVE_MAX, CURVE_MAX);
    let mut c = 0.0f64;
    for _ in 0..16 {
        let s = Seg::new(a, b, c as f32);
        let (mut up, mut down) = (false, false);
        for w in pts.windows(2) {
            let (h, l) = over_under(&s, &w[0], &w[1]);
            up |= h > tol;
            down |= -l > tol;
            if up && down {
                return None;
            }
        }
        if !up && !down {
            return Some(c as f32);
        }
        if a.v == b.v {
            return None;
        }
        // Too high on a rising segment, too low on a falling one: less curve.
        if up == rising {
            hi = c;
        } else {
            lo = c;
        }
        c = (lo + hi) / 2.0;
    }
    None
}

/// What one segment over several points must keep.
enum Rule {
    /// The step every point of a discrete parameter plays.
    Steps,
    /// A continuous parameter, within this much; `true`: −inf is silence.
    Within(f64, bool),
}

/// The curve of one segment in place of `pts`, or `None`.
fn segment(pts: &[Pt], p: &Param, rule: &Rule) -> Option<f32> {
    let (a, b) = (&pts[0], &pts[pts.len() - 1]);
    match *rule {
        Rule::Steps => {
            let step = quantised(p, a.v);
            (a.t == b.t || pts.iter().all(|x| quantised(p, x.v) == step)).then_some(0.0)
        }
        Rule::Within(tol, silence) => {
            let floor = |x: &Pt| x.v <= DB_FLOOR;
            let silent = floor(a) && floor(b);
            // (At the first tick the last point there is what plays: a jump
            // out of silence, or into it, is kept.)
            let lost = |x: &Pt| floor(x) != silent || (x.t == a.t && floor(x) != floor(a));
            if silence && a.t != b.t && pts[1..pts.len() - 1].iter().any(lost) {
                return None;
            }
            fit(pts, tol)
        }
    }
}

/// The fewest of `pts` (both ends among them), with their curves.
fn fewest(pts: &[Pt], p: &Param, rule: &Rule) -> Vec<Pt> {
    // The points left: an index into `pts` and the curve of the segment that
    // starts there.
    let mut left: Vec<(usize, f32)> = pts.iter().enumerate().map(|(i, p)| (i, p.c)).collect();
    loop {
        let n = left.len();
        // For each point left: (segments, curved ones) up to it, the point
        // before it, the curve between.
        let mut best = vec![((0u32, 0u32), 0usize, 0.0f32); n];
        for j in 1..n {
            let mut b = ((u32::MAX, u32::MAX), j - 1, 0.0);
            for i in (j.saturating_sub(WINDOW)..j).rev() {
                let (segs, curved) = best[i].0;
                // It can't win, whatever its curve.
                if (segs + 1, curved) >= b.0 {
                    continue;
                }
                let c = if i + 1 == j { Some(left[i].1) } else { segment(&pts[left[i].0..=left[j].0], p, rule) };
                if let Some(c) = c {
                    let cost = (segs + 1, curved + (c != 0.0) as u32);
                    if cost < b.0 {
                        b = (cost, i, c);
                    }
                }
            }
            best[j] = b;
        }
        let mut path = vec![(left[n - 1].0, left[n - 1].1)];
        let mut j = n - 1;
        while j > 0 {
            let (_, i, c) = best[j];
            path.push((left[i].0, c));
            j = i;
        }
        path.reverse();
        let done = path.len() == n;
        left = path;
        if done {
            return left.into_iter().map(|(i, c)| Pt { c, ..pts[i] }).collect();
        }
    }
}

/// The points of `e` on and between `t0` and `t1`.
fn within(e: &Envelope, t0: u32, t1: u32) -> std::ops::Range<usize> {
    let (i, j) = (e.points.partition_point(|p| p.t < t0), e.points.partition_point(|p| p.t <= t1));
    i..j.max(i)
}

/// The envelope with `t0 ..= t1` simplified; `None`: no point can go.
#[cold]
pub fn simplify(e: &Envelope, p: &Param, t0: u32, t1: u32) -> Option<Envelope> {
    let r = within(e, t0, t1);
    if r.len() < 3 {
        return None;
    }
    let rule = if p.stepped {
        Rule::Steps
    } else {
        let lo = if p.min.is_finite() { p.min } else { DB_FLOOR };
        // A thousandth is left for `value_at`'s rounding (f32).
        Rule::Within((p.max - lo) as f64 * TOLERANCE * 0.999, !p.min.is_finite())
    };
    let few = fewest(&e.points[r.clone()], p, &rule);
    if few.len() == r.len() {
        return None;
    }
    let mut out = e.clone();
    out.points.splice(r, few);
    Some(out)
}

/// Simplifies `at` in the document. Returns the points in the selection
/// before and after; `None`: nothing to do, and nothing was touched.
#[cold]
pub fn apply(a: &mut Arrangement, at: LaneTime) -> Option<(usize, usize)> {
    let (p, k) = at.lane(a)?;
    let e = a.automation.get(&k)?;
    let before = within(e, at.t0, at.t1).len();
    let new = simplify(e, &p, at.t0, at.t1)?;
    let after = within(&new, at.t0, at.t1).len();
    *a.automation.edit(&k) = new;
    Some((before, after))
}

/// The lane time selection at lane-space `y`, tick `t`: what a right-click
/// there is about (`None`: not in a selection).
#[cold]
pub fn selection_at(a: &Arrangement, lanes: &[LaneGeo], sel: Option<&LaneSel>, t: f64, y: f32) -> Option<LaneTime> {
    let sel = sel?;
    let g = lanes.iter().find(|g| g.contains(y))?;
    if g.key != sel.key || t < sel.t0 as f64 || t >= sel.t1 as f64 {
        return None;
    }
    let param = crate::automation::registry_for(&a.lanes, sel.key.0)?.iter().position(|p| p.id == sel.key.1)?;
    Some(LaneTime { owner: sel.key.0, param, t0: sel.t0, t1: sel.t1 })
}

const WHY_FEW: &str = "Fewer than three breakpoints in the selection: there is nothing to leave out.";

/// The context menu of a lane's time selection.
#[cold]
pub fn menu(a: &Arrangement, at: LaneTime) -> Vec<MenuItem> {
    let n = at.lane(a).and_then(|(_, k)| a.automation.get(&k).map(|e| within(e, at.t0, at.t1).len())).unwrap_or(0);
    vec![
        MenuItem::new(crate::state::MenuAction::SimplifyEnvelope(at), "Simplify Envelope").off_if(n < 3, WHY_FEW),
        MenuItem::sep(),
        MenuItem::new(crate::state::MenuAction::Sub(crate::state::SubMenu::Grid), format!("Grid ({})", a.grid_label())),
    ]
}

/// What the command did, for the status bar.
#[cold]
pub fn message(done: Option<(usize, usize)>) -> String {
    match done {
        Some((b, a)) => format!("Simplified the envelope: {b} breakpoints are now {a}."),
        None => "The envelope is already as simple as it can be here.".into(),
    }
}
