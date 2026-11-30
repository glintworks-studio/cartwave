//! T32: dragging a clip changes automation inside its old and its new place
//! only. Tables of value at tick, before and after the drop, with jumps and
//! curves on both edges of both places.

use super::copy_auto::dropped;
use super::Origin;
use crate::automation::{AutoKey, AutoOwner, Envelope, Pt};
use crate::state::{Arrangement, TICKS_PER_BAR};

const BAR: u32 = TICKS_PER_BAR;
/// dB (the fader's lane spans 76): what the f32 arithmetic may move a value by.
const EPS: f32 = 1e-3;

fn key(a: &Arrangement, lane: usize) -> AutoKey {
    (AutoOwner::Track(a.lanes[lane].id), "track.gain".to_string())
}

/// Points (bar, dB, curve).
fn env(p: &[(f32, f32, f32)]) -> Envelope {
    Envelope::new(p.iter().map(|&(b, v, c)| Pt { t: (b * BAR as f32) as u32, v, c }).collect())
}

/// One-bar clips on track 0 at `bars`; tracks 0 and 1 have `e0` and `e1`.
fn song(bars: &[u32], e0: &Envelope, e1: &Envelope) -> (Arrangement, Vec<u32>) {
    let mut a = Arrangement::empty();
    for (lane, e) in [(0, e0), (1, e1)] {
        let k = key(&a, lane);
        *a.automation.edit(&k) = e.clone();
    }
    let ids = bars.iter().map(|b| a.add_clip(0, b * BAR, BAR)).collect();
    (a, ids)
}

/// Drags `ids` by `dt` ticks and `rows`, and drops, as the view does.
fn drag(a: &mut Arrangement, ids: &[u32], dt: i64, rows: usize, copied: bool) {
    let mut origins = Vec::new();
    for id in ids {
        let mut c = a.clip(*id).unwrap().clone();
        let mut o = Origin { id: *id, lane: c.lane, start: c.start_ticks, len: c.len_ticks, notes: Vec::new() };
        if copied {
            c.id = a.next_id;
            a.next_id += 1;
            o.id = c.id;
            a.push_clip(c);
        }
        let c = a.clip_mut(o.id).unwrap();
        c.start_ticks = (o.start as i64 + dt) as u32;
        c.lane = o.lane + rows;
        origins.push(o);
    }
    let winners: Vec<u32> = origins.iter().map(|o| o.id).collect();
    a.resolve_overlaps(&winners);
    dropped(a, &origins, copied);
}

fn at(e: &Envelope, t: f64) -> f32 {
    e.value_at(t).unwrap()
}

/// The worst change of any tick outside `holes` (`start .. end`): (tick, before, after).
fn worst_outside(before: &Envelope, after: &Envelope, holes: &[(u32, u32)]) -> (f64, f32, f32) {
    let mut ticks: Vec<u32> = (0..14 * BAR).step_by(40).collect();
    for &(s, e) in holes {
        ticks.extend([s.saturating_sub(1), s.saturating_sub(2), e, e + 1, e + 2]);
    }
    let mut worst = (0.0, 0.0, 0.0);
    for t in ticks {
        if holes.iter().any(|&(s, e)| t >= s && t < e) {
            continue;
        }
        let (x, y) = (at(before, t as f64), at(after, t as f64));
        assert!(x.is_finite() && y.is_finite(), "{x}, {y} at {t}");
        if (x - y).abs() > f32::abs(worst.1 - worst.2) {
            worst = (t as f64, x, y);
        }
    }
    worst
}

type Case = (&'static str, Vec<(f32, f32, f32)>);

/// What a clip at bar 4 may have round it (flat 0 dB, jumps and curves on its
/// edges), and what it may land on from bar 6 on.
fn sources() -> Vec<Case> {
    vec![
        ("jumps", vec![(0.0, 0.0, 0.0), (4.0, 0.0, 0.0), (4.0, -1.0, 0.0), (5.0, -1.0, 0.0), (5.0, 0.0, 0.0), (6.0, 0.0, 0.0)]),
        ("jumps, the first and last points", vec![(4.0, 0.0, 0.0), (4.0, -9.0, 0.0), (5.0, -3.0, 0.0), (5.0, 2.0, 0.0)]),
        ("a jump at the start", vec![(0.0, -2.0, 0.0), (4.0, 0.0, 0.0), (4.0, -12.0, 0.0), (6.0, -3.0, 0.0)]),
        ("a jump at the end", vec![(0.0, -2.0, 0.0), (4.5, -12.0, 0.0), (5.0, 0.0, 0.0), (5.0, -7.0, 0.0), (6.0, -3.0, 0.0)]),
        ("a curve over the start", vec![(1.0, 0.0, 0.9), (4.5, -40.0, 0.0), (6.0, -40.0, 0.0)]),
        ("a curve over the end", vec![(0.0, 0.0, 0.0), (4.5, 0.0, -0.9), (6.0, -40.0, 0.0)]),
        ("a curve over the whole clip", vec![(1.0, 0.0, 0.8), (6.0, -40.0, 0.0)]),
        ("a curve over each edge", vec![(1.0, 0.0, -0.9), (4.5, -40.0, 0.9), (6.0, 0.0, 0.0)]),
        ("curves ending on jumps", vec![(1.0, 0.0, 0.7), (4.0, -20.0, 0.0), (4.0, -5.0, 0.6), (5.0, -15.0, 0.0), (5.0, -1.0, -0.8), (6.0, -30.0, 0.0)]),
        ("curves joined on the edges", vec![(1.0, 0.0, 0.7), (4.0, -20.0, 0.6), (5.0, -5.0, -0.8), (6.0, -30.0, 0.0)]),
        ("straight", vec![(0.0, 0.0, 0.0), (4.5, -12.0, 0.0), (6.0, 0.0, 0.0)]),
    ]
}

fn landings() -> Vec<Case> {
    vec![
        ("flat", vec![(12.0, 0.0, 0.0)]),
        ("jumps", vec![(8.0, -4.0, 0.0), (8.0, -6.0, 0.0), (9.0, -6.0, 0.0), (9.0, -8.0, 0.0), (12.0, -8.0, 0.0)]),
        ("a curve over it", vec![(7.0, 0.0, 0.9), (11.0, -40.0, 0.0)]),
        ("a curve over each edge", vec![(7.0, 0.0, -0.9), (8.5, -40.0, 0.9), (11.0, 0.0, 0.0)]),
        ("curves from the edges", vec![(8.0, -20.0, 0.8), (9.0, -1.0, -0.8), (12.0, -30.0, 0.0)]),
    ]
}

/// Checks every source on every landing; `bars` are the clips, dragged by `dt`.
fn table(only: &str, bars: &[u32], dts: &[f32], copied: bool, rows: &[usize]) {
    let mut bad = Vec::new();
    let mut checked = 0;
    for (from, s) in sources().iter().filter(|s| s.0.contains(only)) {
        for (to, l) in landings() {
            let e = env(&[s.as_slice(), l.as_slice()].concat());
            for &b in dts {
                for &r in rows {
                    let dt = (b * BAR as f32) as i64;
                    let (mut a, ids) = song(bars, &e, &e);
                    drag(&mut a, &ids, dt, r, copied);
                    let old: Vec<(u32, u32)> = bars.iter().map(|x| (x * BAR, (x + 1) * BAR)).collect();
                    let new = old.iter().map(|&(s, e)| ((s as i64 + dt) as u32, (e as i64 + dt) as u32));
                    let mut holes: [Vec<(u32, u32)>; 2] = Default::default();
                    holes[r].extend(new);
                    if !copied {
                        holes[0].extend(old);
                    }
                    for (lane, holes) in holes.iter().enumerate() {
                        let after = a.automation.get(&key(&a, lane)).expect("kept");
                        let (t, x, y) = worst_outside(&e, after, holes);
                        checked += 1;
                        if (x - y).abs() > EPS {
                            bad.push(format!("{from} onto {to}, {b} bars, {r} rows, track {lane}: at bar {:.3} {x} dB became {y}", t / BAR as f64));
                        }
                    }
                }
            }
        }
    }
    assert!(checked > 0, "no case is named {only:?}");
    assert!(bad.is_empty(), "{} of {checked} changed outside the clip:\n{}", bad.len(), bad.join("\n"));
}

const DTS: [f32; 8] = [4.0, 1.0, 0.5, -0.5, -1.0, -3.0, -4.0, 3.75];

/// The ticket's numbers: 0 dB up to a clip with jumps at its edges.
#[test]
fn t32_flat_before_a_clip_with_edge_jumps_stays_flat() {
    let e = env(&[(0.0, 0.0, 0.0), (4.0, 0.0, 0.0), (4.0, -1.0, 0.0), (5.0, -1.0, 0.0), (5.0, 0.0, 0.0), (16.0, 0.0, 0.0)]);
    let (mut a, ids) = song(&[4], &e, &e);
    drag(&mut a, &ids, 8 * BAR as i64, 0, false);
    let after = a.automation.get(&key(&a, 0)).unwrap();
    let table: Vec<f32> = [0.5, 1.5, 2.5, 3.5, 5.5, 6.5, 11.5, 13.5].iter().map(|b| at(after, b * BAR as f64)).collect();
    assert_eq!(table, [0.0; 8], "in the middle of bars 1 to 4, 6, 7, 12 and 14");
}

#[test]
fn t32_jumps_on_the_edges() {
    table("jump", &[4], &DTS, false, &[0]);
}

#[test]
fn t32_curves_over_the_edges() {
    table("curve", &[4], &DTS, false, &[0]);
}

/// Straight source, every landing: the new place's edges.
#[test]
fn t32_the_landing_place() {
    table("straight", &[4], &DTS, false, &[0]);
}

#[test]
fn t32_another_track() {
    table("", &[4], &[0.0, 4.0, 1.0, -0.5, -3.0], false, &[1]);
}

/// T3's copy: only its new place changes.
#[test]
fn t32_a_copy() {
    table("", &[4], &DTS, true, &[0, 1]);
}

/// B3's carry of several clips: side by side, and apart.
#[test]
fn t32_several_clips() {
    for copied in [false, true] {
        table("", &[4, 5], &[4.0, 1.0, 0.5, -0.5, -1.0, -4.0], copied, &[0, 1]);
        table("", &[4, 8], &[2.0, 1.0, 0.5, -1.0, -4.0], copied, &[0, 1]);
    }
}

/// The clip's own envelope arrives as it was, cut curves and all.
#[test]
fn t32_the_clips_own_envelope_arrives_unchanged() {
    let mut bad = Vec::new();
    for (from, s) in sources() {
        for (to, l) in landings() {
            let e = env(&[s.as_slice(), l.as_slice()].concat());
            for (b, copied) in [(4u32, false), (4, true), (1, false), (1, true)] {
                let (mut a, ids) = song(&[4], &e, &e);
                drag(&mut a, &ids, (b * BAR) as i64, 0, copied);
                let after = a.automation.get(&key(&a, 0)).unwrap();
                let worst = (0..BAR).step_by(20).map(|t| (at(&e, (4 * BAR + t) as f64) - at(after, ((4 + b) * BAR + t) as f64)).abs()).fold(0.0, f32::max);
                if worst > EPS {
                    bad.push(format!("{from} onto {to}, {b} bars, copied {copied}: off by {worst} dB"));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// T16: a deleted range keeps both points of a jump on either edge, and is
/// straight in between, from the inner point of one to that of the other.
#[test]
fn t16_delete_range_keeps_both_sides_of_an_edge_jump() {
    let mut e = env(&[(0.0, 0.0, 0.5), (4.0, -1.0, 0.0), (4.0, -9.0, 0.4), (4.5, -30.0, 0.0), (5.0, -5.0, 0.0), (5.0, -2.0, 0.6), (8.0, 0.0, 0.0)]);
    e.delete_range(4 * BAR, 5 * BAR);
    assert_eq!(e, env(&[(0.0, 0.0, 0.5), (4.0, -1.0, 0.0), (4.0, -9.0, 0.0), (5.0, -5.0, 0.0), (5.0, -2.0, 0.6), (8.0, 0.0, 0.0)]));
    // Again: nothing left to delete.
    let once = e.clone();
    e.delete_range(4 * BAR, 5 * BAR);
    assert_eq!(e, once);
}

/// T16: a drag to and fro leaves no pile of points on the edges.
#[test]
fn t16_edges_hold_two_points_at_most() {
    for (from, s) in sources() {
        for (to, l) in landings() {
            let e = env(&[s.as_slice(), l.as_slice()].concat());
            let (mut a, ids) = song(&[4], &e, &e);
            for dt in [4, -4, 4, -3, 2, -1] {
                drag(&mut a, &ids, dt * BAR as i64, 0, false);
                let p = &a.automation.get(&key(&a, 0)).unwrap().points;
                assert!(p.windows(3).all(|w| w[0].t != w[2].t), "{from} onto {to}, {dt} bars: {p:?}");
            }
        }
    }
}

/// A drag as it was before T32, written out, of an envelope without curves.
mod before_t32 {
    use super::{Envelope, Pt};

    fn pin(p: &mut Vec<Pt>, t0: u32, t1: u32) {
        if p.is_empty() {
            return;
        }
        for t in [t0, t1] {
            if !p.iter().any(|p| p.t == t) {
                let v = Envelope { points: p.clone() }.value_at(t as f64).unwrap_or(0.0);
                let i = p.partition_point(|p| p.t <= t);
                p.insert(i, Pt::new(t, v));
            }
        }
    }

    pub fn copy(p: &[Pt], t0: u32, t1: u32) -> Vec<Pt> {
        let mut p = p.to_vec();
        pin(&mut p, t0, t1);
        p.iter().filter(|p| p.t >= t0 && p.t <= t1).map(|p| Pt { t: p.t - t0, ..*p }).collect()
    }

    pub fn delete(p: &mut Vec<Pt>, t0: u32, t1: u32) {
        pin(p, t0, t1);
        let first = p.iter().rposition(|p| p.t == t0);
        let last = p.iter().position(|p| p.t == t1);
        let mut k = 0;
        p.retain(|p| {
            let keep = p.t < t0 || p.t > t1 || (p.t == t0 && Some(k) == first) || (p.t == t1 && Some(k) == last);
            k += 1;
            keep
        });
        if let Some(i) = p.iter().rposition(|p| p.t == t0) {
            p[i].c = 0.0;
        }
    }

    pub fn paste(p: &mut Vec<Pt>, at: u32, len: u32, clip: &[Pt]) {
        if clip.is_empty() {
            return;
        }
        let end = at + len;
        let value = |p: &[Pt], t: u32| Envelope { points: p.to_vec() }.value_at(t as f64);
        let (lo, hi) = (p.partition_point(|p| p.t < at), p.partition_point(|p| p.t <= end));
        let edge_in = p.get(lo).filter(|p| p.t == at).map(|p| p.v).or_else(|| value(p, at));
        let last = if hi > lo { p.get(hi - 1) } else { None };
        let edge_out = last.filter(|p| p.t == end).map(|p| p.v).or_else(|| value(p, end));
        let mut mid: Vec<Pt> = edge_in.map(|v| Pt::new(at, v)).into_iter().collect();
        mid.extend(clip.iter().map(|p| Pt { t: p.t + at, ..*p }));
        mid.extend(edge_out.map(|v| Pt::new(end, v)));
        p.splice(lo..hi, mid);
        p.sort_by_key(|p| p.t);
        p.dedup_by(|b, a| a.t == b.t && a.v == b.v);
    }
}

/// 4000 envelopes without curves, and without jumps on the clip's edges or
/// where it lands: the drag writes the same points as before T32, bit for bit.
#[test]
fn t32_without_edge_jumps_or_curves_a_drag_is_the_same_point_for_point() {
    let mut seed = 7u64;
    let mut r = |n: u32| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as u32 % n
    };
    let (mut moves, mut on_edges) = (0, 0);
    for _ in 0..4000 {
        let dt = [BAR as i64, -(BAR as i64), BAR as i64 / 2, -777, 4 * BAR as i64, 1234, -3 * BAR as i64][r(7) as usize];
        let (rows, copied) = (r(2) as usize, r(2) == 1);
        let (start, end) = (4 * BAR, 5 * BAR);
        let (to, to_end) = ((start as i64 + dt) as u32, (end as i64 + dt) as u32);
        let edges = [start, end, to, to_end];
        let mut make = |r: &mut dyn FnMut(u32) -> u32| {
            let mut p: Vec<Pt> = (0..2 + r(30)).map(|_| Pt::new(if r(4) == 0 { edges[r(4) as usize] } else { r(12 * BAR / 10) * 10 }, r(700) as f32 / -11.0)).collect();
            p.sort_by_key(|p| p.t);
            p.dedup_by(|b, a| a.t == b.t && edges.contains(&b.t));
            on_edges += p.iter().filter(|p| edges.contains(&p.t)).count();
            Envelope { points: p }
        };
        let (e0, e1) = (make(&mut r), make(&mut r));
        let (mut a, ids) = song(&[4], &e0, &e1);
        drag(&mut a, &ids, dt, rows, copied);
        let mut want = [e0.points.clone(), e1.points.clone()];
        let clip = before_t32::copy(&e0.points, start, end);
        if !copied {
            before_t32::delete(&mut want[0], start, end);
        }
        before_t32::paste(&mut want[rows], to, BAR, &clip);
        for (lane, want) in want.iter().enumerate() {
            let got = &a.automation.get(&key(&a, lane)).unwrap().points;
            let bits = |p: &[Pt]| p.iter().map(|p| (p.t, p.v.to_bits(), p.c.to_bits())).collect::<Vec<_>>();
            assert_eq!(bits(got), bits(want), "dt {dt}, {rows} rows, copied {copied}, track {lane}");
        }
        moves += 1;
    }
    assert!(moves == 4000 && on_edges > 4000, "{moves} moves, {on_edges} points on edges");
}
