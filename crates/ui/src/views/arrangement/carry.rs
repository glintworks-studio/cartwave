//! Moved clips take their automation with them (Batch 5; manual 26.9.2).
//!
//! In a module of its own, cold, in plain loops over types the crate already
//! has: new generic code, or this code in `automation` or the view, makes the
//! compiler split the crate differently and recompiles more of the drawing
//! code this has nothing to do with.

use super::Origin;
use crate::automation::AutoOwner;
use crate::state::Arrangement;

/// How the clip of `o` was moved: from and to which track, and by how many
/// ticks. `None`: it is where it was, or gone.
pub(super) fn moved(a: &Arrangement, o: &Origin) -> Option<(AutoOwner, AutoOwner, i64)> {
    let c = a.clip(o.id)?;
    let from = AutoOwner::Track(a.lanes.get(o.lane)?.id);
    let to = AutoOwner::Track(a.lanes.get(c.lane)?.id);
    let dt = c.start_ticks as i64 - o.start as i64;
    if dt == 0 && from == to {
        return None;
    }
    Some((from, to, dt))
}

/// The clips of `origins` were dropped where they are now: their automation
/// goes with them. Every range is read as it was before any is written: one
/// clip may land where another was (B3).
#[cold]
#[inline(never)]
pub(super) fn carry_moved(a: &mut Arrangement, origins: &[Origin]) {
    if let [o] = origins {
        if let Some((from, to, dt)) = moved(a, o) {
            a.automation.carry(from, to, o.start, o.len, dt);
        }
        return;
    }
    let before = a.automation.envs.clone();
    let mut any = false;
    for o in origins {
        let Some((from, _, _)) = moved(a, o) else { continue };
        any = true;
        for k in before.keys() {
            if k.0 == from {
                a.automation.edit(k).delete_range(o.start, o.start.saturating_add(o.len));
            }
        }
    }
    for o in origins {
        let Some((from, to, dt)) = moved(a, o) else { continue };
        let at = (o.start as i64 + dt).max(0) as u32;
        for (k, e) in &before {
            if k.0 == from {
                let clip = e.copy_range(o.start, o.start.saturating_add(o.len));
                a.automation.edit(&(to, k.1.clone())).paste(at, o.len, &clip);
            }
        }
    }
    if any {
        a.automation.prune();
    }
}

/// The carry of dragged clips together with the …Time commands (B3 with B4).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{AutoKey, Envelope, Pt, TimeEdit};
    use crate::state::TICKS_PER_BAR;

    const BAR: u32 = TICKS_PER_BAR;

    fn key(a: &Arrangement, lane: usize) -> AutoKey {
        (AutoOwner::Track(a.lanes[lane].id), "track.gain".to_string())
    }

    /// Drops the clips `ids` `bars` bars on and `rows` tracks down.
    fn drag(a: &mut Arrangement, ids: &[u32], bars: i64, rows: usize) {
        let mut origins = Vec::new();
        for id in ids {
            let c = a.clip(*id).unwrap();
            origins.push(Origin { id: c.id, lane: c.lane, start: c.start_ticks, len: c.len_ticks, notes: c.notes.clone() });
        }
        for o in &origins {
            let c = a.clip_mut(o.id).unwrap();
            c.start_ticks = (o.start as i64 + bars * BAR as i64) as u32;
            c.lane = o.lane + rows;
        }
        a.resolve_overlaps(ids);
        carry_moved(a, &origins);
    }

    /// Clips in bars 4 and 5 of track 1, flat at −1 and −2 dB, 0 dB around.
    fn song() -> (Arrangement, Vec<u32>) {
        let mut a = Arrangement::empty();
        let ids = vec![a.add_clip(0, 4 * BAR, BAR), a.add_clip(0, 5 * BAR, BAR)];
        let k = key(&a, 0);
        *a.automation.edit(&k) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(16 * BAR, 0.0)]);
        for (bar, v) in [(4, -1.0), (5, -2.0)] {
            a.automation.edit(&k).paste(bar * BAR, BAR, &[Pt::new(0, v), Pt::new(BAR, v)]);
        }
        (a, ids)
    }

    /// The value in the middle of each bar 0 .. 16.
    fn bars(a: &Arrangement, k: &AutoKey) -> Vec<f32> {
        (0..16).map(|n| a.automation.get(k).unwrap().value_at((n * BAR + BAR / 2) as f64).unwrap()).collect()
    }

    fn insert(a: &mut Arrangement, bar: u32, bars: u32) {
        a.time_edit(TimeEdit::Insert { at: bar * BAR, len: bars * BAR }, false, &|_| true);
    }

    /// Two clips dragged together two bars on, then Insert Silence before
    /// them, then a nudge of both, then Delete Time of the inserted bars: the
    /// two levels are under their clips throughout, and elsewhere the
    /// envelope is what the drag alone made it.
    #[test]
    fn b4_drag_of_several_clips_then_insert_time() {
        let (mut a, ids) = song();
        let k = key(&a, 0);
        let level = |a: &Arrangement, n: u32, v: f32, what: &str| assert_eq!(bars(a, &k)[n as usize], v, "{what}: bar {n}: {:?}", bars(a, &k));
        drag(&mut a, &ids, 2, 0);
        level(&a, 6, -1.0, "drag");
        level(&a, 7, -2.0, "drag");
        let dragged = bars(&a, &k);
        insert(&mut a, 3, 2);
        level(&a, 8, -1.0, "insert");
        level(&a, 9, -2.0, "insert");
        assert_eq!(a.clip(ids[0]).unwrap().start_ticks, 8 * BAR);
        a.selection = ids.clone();
        assert!(a.nudge_selected(BAR as i64));
        level(&a, 9, -1.0, "nudge");
        level(&a, 10, -2.0, "nudge");
        a.time_edit(TimeEdit::Delete { start: 3 * BAR, end: 5 * BAR }, false, &|_| true);
        level(&a, 7, -1.0, "delete");
        level(&a, 8, -2.0, "delete");
        assert_eq!(a.clip(ids[1]).unwrap().start_ticks, 8 * BAR);
        // Elsewhere (the nudge's vacated bar 6 apart).
        for n in (0..16).filter(|n| !(6..=8).contains(n)) {
            assert!((bars(&a, &k)[n] - dragged[n]).abs() < 1e-3, "bar {n}: {}, not {}", bars(&a, &k)[n], dragged[n]);
        }
    }

    /// On 500 random envelopes, moving several clips and Insert Silence before
    /// all of them come to the same in either order. Straight segments, and no
    /// breakpoint on a clip's edge: the drag's own cut of a curve or a jump
    /// there is not exact (`delete_range`), and depends on the points before it.
    #[test]
    fn b4_drag_of_several_clips_and_insert_time_commute() {
        let mut seed = 5u32;
        let mut rnd = |n: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) % n
        };
        for case in 0..500 {
            let mut a = Arrangement::empty();
            let ids = vec![a.add_clip(0, 4 * BAR, BAR), a.add_clip(0, (5 + rnd(3)) * BAR, BAR)];
            let mut pts = Vec::new();
            for _ in 0..1 + rnd(9) {
                pts.push(Pt::new(rnd(80) * 480 + 240, rnd(60) as f32 - 59.0));
            }
            let k = key(&a, 0);
            *a.automation.edit(&k) = Envelope::new(pts);
            let (shift, len) = (1 + rnd(3) as i64, 1 + rnd(3));
            let bar = rnd(3);
            let (mut x, mut y) = (a.clone(), a);
            drag(&mut x, &ids, shift, 0);
            insert(&mut x, bar, len);
            insert(&mut y, bar, len);
            drag(&mut y, &ids, shift, 0);
            for t in (0..20 * BAR).step_by(240) {
                let (p, q) = (x.automation.get(&k).unwrap().value_at(t as f64).unwrap(), y.automation.get(&k).unwrap().value_at(t as f64).unwrap());
                assert!((p - q).abs() < 0.05, "case {case}, tick {t}: {p} and {q} (insert {len} at bar {bar}, clips {shift} on)");
            }
        }
    }
}
