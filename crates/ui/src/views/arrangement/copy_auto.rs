//! Clips copied by a drag take a copy of their automation with them (T3).
//! The manual says this of a moved clip only (26.9.2; a copied one: unverified).
//!
//! In a module of its own, cold, for the same reason as `carry`.

use super::carry::{carry_moved, moved};
use super::Origin;
use crate::state::Arrangement;

/// The clips of `origins` were dropped where they are now. `copied`: they are
/// copies, and the clips at the origins stay (a Ctrl-drag, Option on macOS).
#[cold]
#[inline(never)]
pub(super) fn dropped(a: &mut Arrangement, origins: &[Origin], copied: bool) {
    if !copied {
        return carry_moved(a, origins);
    }
    // Every range is read as it was before any is written, as in `carry`: a
    // copy may land on another's original.
    let before = a.automation.envs.clone();
    for o in origins {
        let Some((from, to, dt)) = moved(a, o) else { continue };
        let at = (o.start as i64 + dt).max(0) as u32;
        for (k, e) in &before {
            if k.0 == from && !e.is_empty() {
                let clip = e.copy_range(o.start, o.start.saturating_add(o.len));
                a.automation.edit(&(to, k.1.clone())).paste(at, o.len, &clip);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{dropped, Origin};
    use crate::automation::{AutoKey, AutoOwner, Envelope, Pt};
    use crate::history::{Doc, History};
    use crate::state::{Arrangement, TICKS_PER_BAR};

    const BAR: u32 = TICKS_PER_BAR;

    fn key(a: &Arrangement, lane: usize) -> AutoKey {
        (AutoOwner::Track(a.lanes[lane].id), "track.gain".to_string())
    }

    /// One-bar clips on `lane` at `bars`, the n-th at −(n + 1) dB; 0 dB elsewhere.
    fn song(lane: usize, bars: &[u32]) -> (Arrangement, Vec<u32>) {
        let mut a = Arrangement::empty();
        let k = key(&a, lane);
        *a.automation.edit(&k) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(32 * BAR, 0.0)]);
        let mut ids = Vec::new();
        for (n, &bar) in bars.iter().enumerate() {
            ids.push(a.add_clip(lane, bar * BAR, BAR));
            let v = -(n as f32 + 1.0);
            // A peak, not a step: removing a range joins its edges straight,
            // and a flat one would look untouched.
            a.automation.edit(&k).paste(bar * BAR, BAR, &[Pt::new(0, 0.0), Pt::new(BAR / 2, v), Pt::new(BAR, 0.0)]);
        }
        (a, ids)
    }

    fn origin(a: &Arrangement, id: u32) -> Origin {
        let c = a.clip(id).unwrap();
        Origin { id, lane: c.lane, start: c.start_ticks, len: c.len_ticks, notes: c.notes.clone() }
    }

    /// Drags `ids` by `dt` ticks and `rows`, as the view does: a copy takes
    /// the original's place in the drag, with a new id.
    fn drag(a: &mut Arrangement, ids: &[u32], dt: i64, rows: usize, copied: bool) {
        let mut origins: Vec<Origin> = ids.iter().map(|id| origin(a, *id)).collect();
        for o in &mut origins {
            if copied {
                let mut c = a.clip(o.id).unwrap().clone();
                c.id = a.next_id;
                a.next_id += 1;
                o.id = c.id;
                a.push_clip(c);
            }
            let c = a.clip_mut(o.id).unwrap();
            c.start_ticks = (o.start as i64 + dt) as u32;
            c.lane = o.lane + rows;
        }
        let winners: Vec<u32> = origins.iter().map(|o| o.id).collect();
        a.resolve_overlaps(&winners);
        dropped(a, &origins, copied);
    }

    fn at(a: &Arrangement, lane: usize, t: u32) -> Option<f32> {
        a.automation.get(&key(a, lane))?.value_at(t as f64)
    }

    fn mid(a: &Arrangement, lane: usize, bar: u32) -> Option<f32> {
        at(a, lane, bar * BAR + BAR / 2)
    }

    /// T3 and T15: the copy has the envelope, the original keeps its own.
    #[test]
    fn t3_a_copy_takes_a_copy_of_the_automation() {
        for (bars, rows) in [(3i64, 0), (-3, 0), (1, 0), (0, 1), (3, 1)] {
            let (mut a, ids) = song(0, &[4]);
            let before = a.automation.get(&key(&a, 0)).unwrap().clone();
            drag(&mut a, &ids, bars * BAR as i64, rows, true);
            let to = (4 + bars) as u32;
            assert_eq!(mid(&a, rows, to), Some(-1.0), "the copy, {bars} {rows}");
            for t in (4 * BAR + 60..5 * BAR - 60).step_by(60) {
                assert_eq!(at(&a, 0, t), before.value_at(t as f64), "the original at {t}, {bars} {rows}");
            }
            assert_eq!(mid(&a, 0, 12), Some(0.0), "elsewhere");
            if rows == 1 {
                assert_eq!(a.automation.get(&key(&a, 0)), Some(&before), "the source track is untouched");
            }
        }
    }

    /// One copy lands on the next original: each takes what was there before.
    #[test]
    fn t3_copies_landing_on_originals_keep_every_envelope() {
        for reversed in [false, true] {
            let (mut a, mut ids) = song(0, &[2, 3]);
            if reversed {
                ids.reverse();
            }
            drag(&mut a, &ids, BAR as i64, 0, true);
            assert_eq!([2, 3, 4].map(|b| mid(&a, 0, b)), [-1.0, -1.0, -2.0].map(Some), "reversed {reversed}");
        }
    }

    /// A copy half over its original: the copy wins there, as its clip does.
    #[test]
    fn t3_a_copy_overlapping_its_original() {
        let (mut a, ids) = song(0, &[4]);
        let k = key(&a, 0);
        let pts = [(0, 0.0), (BAR / 4, -8.0), (BAR / 2, -4.0), (BAR, 0.0)].map(|(t, v)| Pt::new(t, v));
        *a.automation.edit(&k) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(32 * BAR, 0.0)]);
        a.automation.edit(&k).paste(4 * BAR, BAR, &pts);
        drag(&mut a, &ids, BAR as i64 / 2, 0, true);
        assert_eq!(at(&a, 0, 4 * BAR + BAR / 4), Some(-8.0), "the original's first half");
        assert_eq!(at(&a, 0, 5 * BAR), Some(-4.0), "the copy's middle");
    }

    /// A copy dropped back on its original changes no automation.
    #[test]
    fn t3_a_copy_in_place_changes_nothing() {
        let (mut a, ids) = song(0, &[4]);
        let before = a.automation.clone();
        drag(&mut a, &ids, 0, 0, true);
        assert_eq!(a.automation, before);
    }

    /// One undo step removes the copy and its automation; redo brings both.
    #[test]
    fn t3_undo_removes_the_copied_automation() {
        for rows in [0, 1] {
            let (mut a, ids) = song(0, &[4]);
            let doc = |a: &Arrangement| Doc::of(a, 150.0, crate::instruments::default_params());
            let before = a.automation.clone();
            let mut h = History::new(doc(&a));
            drag(&mut a, &ids, 3 * BAR as i64, rows, true);
            let after = a.automation.clone();
            assert!(h.commit(doc(&a)));
            assert_eq!((mid(&a, 0, 4), mid(&a, rows, 7)), (Some(-1.0), Some(-1.0)));
            h.undo(doc(&a)).unwrap().apply_to(&mut a);
            assert_eq!((a.automation.envs == before.envs, a.clips.len()), (true, 1));
            assert!(!h.can_undo(), "one step");
            h.redo(doc(&a)).unwrap().apply_to(&mut a);
            assert_eq!((a.automation.envs == after.envs, a.clips.len()), (true, 2));
        }
    }

    /// A move still takes the automation away from where it was.
    #[test]
    fn t3_a_move_still_carries() {
        for rows in [0, 1] {
            let (mut a, ids) = song(0, &[4]);
            let o = origin(&a, ids[0]);
            let mut want = a.automation.clone();
            want.carry(key(&a, 0).0, key(&a, rows).0, o.start, o.len, 3 * BAR as i64);
            drag(&mut a, &ids, 3 * BAR as i64, rows, false);
            assert_eq!(a.automation, want);
        }
    }
}
