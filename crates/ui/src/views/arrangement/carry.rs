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
