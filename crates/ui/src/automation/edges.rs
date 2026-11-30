//! The edges of an edited range (T32, T16): what is outside it keeps its
//! values, whatever lies on or over an edge.
//!
//! In a module of its own, cold: the drawing code has nothing to do with it.

use super::Pt;

/// The segment that crosses tick `t` (no point on it), if it is curved: the
/// index of its first point, and the curves of its two parts when it is cut
/// there.
///
/// The bias curve (`chip::auto::shape`) is x / D(x) with D(x) = x + (1 − x) k,
/// k = (1 − c) / (1 + c). The part of it from x0 to x1 is again a bias curve,
/// with k' = D(x0) / D(x1): the cut is exact, not an approximation.
#[cold]
#[inline(never)]
pub(super) fn cut(points: &[Pt], t: u32) -> Option<(usize, f32, f32)> {
    let i = points.partition_point(|p| p.t < t);
    let (a, b) = (points.get(i.checked_sub(1)?)?, points.get(i)?);
    if b.t == t || a.c == 0.0 {
        return None;
    }
    let c = a.c.clamp(-0.98, 0.98) as f64;
    let k = (1.0 - c) / (1.0 + c);
    let x = (t - a.t) as f64 / (b.t - a.t) as f64;
    let d = x + (1.0 - x) * k;
    // D(0) = k, D(1) = 1; c = (1 − k) / (1 + k).
    Some((i - 1, ((d - k) / (d + k)) as f32, ((1.0 - d) / (1.0 + d)) as f32))
}

/// Leaves the points on tick `t` the jump they play: the first (what comes
/// before meets it) and the last (what comes after starts there), or one if
/// they are equal, with the curve of the last.
#[cold]
#[inline(never)]
pub(super) fn thin(points: &mut Vec<Pt>, t: u32) {
    let lo = points.partition_point(|p| p.t < t);
    let hi = points.partition_point(|p| p.t <= t);
    if hi - lo >= 2 {
        points.drain(lo + 1..hi - 1);
        if points[lo].v == points[lo + 1].v {
            points[lo].c = points[lo + 1].c;
            points.remove(lo + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::Envelope;

    /// Every curve the editor makes, cut everywhere: both parts play what the
    /// whole did.
    #[test]
    fn a_cut_curve_plays_as_before() {
        let mut worst = 0f32;
        for c in (-19..=19).map(|c| c as f32 * 0.05).chain([0.98, -0.98, 1.0, -1.0]) {
            let whole = Envelope { points: vec![Pt { t: 1000, v: 6.0, c }, Pt::new(4840, -70.0)] };
            for t in (1001..4840).step_by(97) {
                let mut e = whole.clone();
                e.pin(t, t);
                assert_eq!(e.len(), 3);
                assert_eq!(c == 0.0, e.points[0].c == 0.0 && e.points[1].c == 0.0);
                for x in (1000..=4840).step_by(13) {
                    worst = worst.max((e.value_at(x as f64).unwrap() - whole.value_at(x as f64).unwrap()).abs());
                }
            }
        }
        println!("worst {worst} dB of 76");
        assert!(worst < 1e-3, "off by {worst} dB of 76");
    }

    #[test]
    fn nothing_to_cut_outside_on_a_point_or_on_a_straight_segment() {
        let p = [Pt { t: 10, v: 0.0, c: 0.5 }, Pt::new(20, 1.0), Pt { t: 30, v: 0.0, c: 0.5 }];
        for t in [0, 10, 20, 25, 30, 40] {
            assert_eq!(cut(&p, t), None, "{t}");
        }
        assert!(cut(&p, 15).is_some_and(|c| c.0 == 0));
        assert_eq!(cut(&[], 5), None);
    }
}
