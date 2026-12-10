//! SP1: the arrangement's retained layer keys a settled clip's notes by its
//! `(id, rev)`, not note by note. That is only right if a clip whose id and
//! revision stay the same keeps the same notes and length, whatever the edit.
//! Random edits through the model operations the UI uses, checked after each.

use ui::mock::{self, Rng};
use ui::notes::{self, Grid, RowKind};
use ui::state::{Arrangement, PPQ, TICKS_PER_BAR};

/// A note as (id, start, length, pitch, volume).
type NoteRow = (u32, u32, u32, u8, Option<u8>);

/// (id, rev, notes, length) for every clip.
fn snapshot(a: &Arrangement) -> Vec<(u32, u64, Vec<NoteRow>, u32)> {
    a.clips
        .iter()
        .map(|c| (c.id, c.rev.0, c.notes.iter().map(|n| (n.id, n.start, n.len, n.pitch, n.volume)).collect(), c.len_ticks))
        .collect()
}

fn pick(a: &Arrangement, r: &mut Rng) -> Option<u32> {
    (!a.clips.is_empty()).then(|| a.clips[r.range(0, a.clips.len() as u32) as usize].id)
}

fn edit(a: &mut Arrangement, r: &mut Rng) {
    let lanes = a.lanes.len().max(1) as u32;
    match r.range(0, 12) {
        0 => {
            a.add_clip(r.range(0, lanes) as usize, r.range(0, 32) * TICKS_PER_BAR, TICKS_PER_BAR);
        }
        1 => {
            if let Some(id) = pick(a, r) {
                a.clip_mut(id).unwrap().start_ticks = r.range(0, 120) * (PPQ / 4);
                a.resolve_overlaps(&[id]);
            }
        }
        2 => {
            if let Some(id) = pick(a, r) {
                a.clip_mut(id).unwrap().len_ticks = PPQ * r.range(1, 17);
            }
        }
        3 => {
            if let Some(id) = pick(a, r) {
                let c = a.clip(id).unwrap();
                let at = c.start_ticks + r.range(0, c.len_ticks.max(1));
                a.split_clip(id, at);
            }
        }
        4 => {
            let lane = r.range(0, lanes) as usize;
            let ids: Vec<u32> = a.clips.iter().filter(|c| c.lane == lane).map(|c| c.id).collect();
            a.consolidate(&ids, None);
        }
        5 => {
            let start = r.range(0, 16) * TICKS_PER_BAR;
            let lane = r.range(0, lanes) as usize;
            a.clear_range(start, start + TICKS_PER_BAR * r.range(1, 4), lane..=(lane + 2).min(lanes as usize - 1));
        }
        6 => a.insert_time(r.range(0, 16) * TICKS_PER_BAR, TICKS_PER_BAR * r.range(1, 3)),
        7 => {
            let start = r.range(0, 16) * TICKS_PER_BAR;
            a.delete_time(start, start + TICKS_PER_BAR * r.range(1, 3));
        }
        8 => {
            let start = r.range(0, 16) * TICKS_PER_BAR;
            let cb = a.copy_range(start, start + 2 * TICKS_PER_BAR, 0..=(lanes as usize - 1), r.f32() < 0.5);
            a.paste(&cb, r.range(0, 32) * TICKS_PER_BAR, r.range(0, lanes) as usize);
        }
        9 => {
            if let Some(id) = pick(a, r) {
                a.selection = vec![id];
                a.duplicate_selected();
            }
        }
        _ => {
            // A note edit inside a clip, as the piano roll makes it.
            let Some(id) = pick(a, r) else { return };
            let c = a.clip_mut(id).unwrap();
            let kind = RowKind::for_lane(c.lane);
            let mut next = c.next_note_id;
            let ids: Vec<u32> = c.notes.iter().filter(|_| r.f32() < 0.3).map(|n| n.id).collect();
            match r.range(0, 5) {
                0 => {
                    let (lo, hi) = kind.playable_rows();
                    let pitch = kind.pitch_of(r.range(lo, hi + 1));
                    notes::add(&mut c.notes, &mut next, r.range(0, 64) * (PPQ / 8), PPQ / 4 * r.range(1, 5), pitch);
                }
                1 => notes::delete(&mut c.notes, &ids),
                2 => {
                    notes::transpose(&mut c.notes, &ids, r.range(0, 25) as i32 - 12, kind, &mut next);
                }
                3 => notes::quantize(&mut c.notes, &ids, Grid::ALL[r.range(0, 8) as usize], &mut next),
                _ => notes::set_volume(&mut c.notes, &ids, Some(r.range(0, 16) as u8)),
            }
            c.next_note_id = next;
        }
    }
}

#[test]
fn a_clip_with_the_same_id_and_revision_has_the_same_notes() {
    for seed in 1..=20u64 {
        let mut r = Rng::new(seed);
        let mut a = mock::demo_arrangement();
        // Every (id, rev) seen so far, with what it held then.
        let mut seen = std::collections::HashMap::new();
        for step in 0..150 {
            for (id, rev, notes, len) in snapshot(&a) {
                let was = seen.entry((id, rev)).or_insert_with(|| (notes.clone(), len));
                assert!(*was == (notes, len), "seed {seed} step {step}: clip {id} rev {rev} changed without a new revision");
            }
            edit(&mut a, &mut r);
        }
    }
}
