//! What moves time, clips or tracks moves their automation (B4): the …Time
//! commands, the arrow-key nudge, Duplicate Track.
//!
//! What the reference says (Live 12 manual; docs/ux-audit/manual-refs.md):
//! moved clips take their automation unless Lock Envelopes is on (R112,
//! 26.9.2), and the …Time commands act on every track (R46, R47, 6.11). The
//! manual doesn't say the rest; what other sources say is in brackets:
//!
//! * the arrow keys count as a move (the maker's support staff: Lock
//!   Envelopes decides, asked about the cursor keys);
//! * Duplicate Track copies automation (staff: the one automatic way);
//! * Lock Envelopes stops the …Time commands from moving automation (users'
//!   reports, most of them of Cut / Paste Time; one, of Insert Time, doesn't
//!   mention it). **Unverified** for Insert Silence and Delete Time;
//! * inserted time holds the value reached there. **Unverified**: no source
//!   says what it holds.
//!
//! A module of its own, cold, in plain loops: the drawing code has nothing to
//! do with it.

use std::sync::Arc;

use super::{AutoKey, AutoOwner, Automation, Envelope, Pt};
use crate::state::{Arrangement, ClipBoard, Lane, MAX_SONG_TICKS};

/// A stretch of an envelope, from the value it leaves its start with to the
/// value it reaches its end with (a jump on an edge belongs to the outside).
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    /// Relative to the stretch's start.
    pub pts: Vec<Pt>,
    /// The first / last point is only the value there, not a breakpoint.
    pin: (bool, bool),
}

impl Envelope {
    /// Puts a point at `t` without changing what plays: a curved segment's
    /// two halves are curves of the same family (`chip::auto::shape`), so the
    /// split is exact. Returns whether a point was made.
    fn split(&mut self, t: u32) -> bool {
        if self.points.is_empty() || self.points.iter().any(|p| p.t == t) {
            return false;
        }
        let v = self.value_at(t as f64).unwrap_or(0.0);
        let i = self.points.partition_point(|p| p.t < t);
        let mut new = Pt::new(t, v);
        if i > 0 && i < self.points.len() && self.points[i - 1].c != 0.0 {
            let (a, b) = (self.points[i - 1], self.points[i]);
            let u = (t - a.t) as f32 / (b.t - a.t) as f32;
            let k = (1.0 - a.c) / (1.0 + a.c);
            let d = u + (1.0 - u) * k;
            let curve = |k: f32| (1.0 - k) / (1.0 + k);
            self.points[i - 1].c = curve(k / d);
            new.c = curve(d);
        }
        self.points.insert(i, new);
        true
    }

    /// Removes the point at `t` if it is alone there and what plays is the
    /// same without it.
    fn drop_redundant(&mut self, t: u32) {
        let lo = self.points.partition_point(|p| p.t < t);
        let hi = self.points.partition_point(|p| p.t <= t);
        if hi != lo + 1 || self.points.len() < 2 {
            return;
        }
        let p = self.points[lo];
        let prev = lo.checked_sub(1).map(|i| self.points[i]);
        let redundant = match (prev, self.points.get(hi)) {
            (Some(a), Some(b)) if a.v == p.v && b.v == p.v => true,
            (Some(a), Some(b)) => {
                let x = (t - a.t) as f32 / (b.t - a.t) as f32;
                a.c == 0.0 && p.c == 0.0 && (a.v + (b.v - a.v) * x - p.v).abs() < 1e-4
            }
            (Some(a), None) => a.v == p.v,
            (None, Some(b)) => b.v == p.v,
            (None, None) => false,
        };
        if redundant {
            self.points.remove(lo);
        }
    }

    /// The stretch `t0 .. t1`.
    pub fn span(&self, t0: u32, t1: u32) -> Span {
        let mut e = self.clone();
        let pin = (e.split(t0), e.split(t1));
        let lo = e.points.iter().rposition(|p| p.t == t0);
        let hi = e.points.iter().position(|p| p.t == t1);
        let pts = match (lo, hi) {
            (Some(lo), Some(hi)) if lo <= hi => e.points[lo..=hi].iter().map(|p| Pt { t: p.t - t0, ..*p }).collect(),
            _ => Vec::new(),
        };
        Span { pts, pin }
    }

    /// Puts `mid` (absolute ticks) in place of `t0 .. t1` and moves what
    /// follows by `dt`. The values the outside reaches at both edges are kept
    /// (a jump where `mid` differs); with no `mid`, they join.
    fn splice(&mut self, t0: u32, t1: u32, mid: Vec<Pt>, dt: i64) {
        if self.points.is_empty() {
            self.points = mid;
            return;
        }
        let made0 = self.split(t0);
        let made1 = if t1 == t0 { made0 } else { self.split(t1) };
        let lo = self.points.partition_point(|p| p.t < t0);
        let hi = self.points.partition_point(|p| p.t <= t1) - 1;
        let moved = |t: u32| (t as i64 + dt).clamp(0, crate::state::MAX_SONG_TICKS as i64) as u32;
        let tidy = mid.is_empty();
        let mut out = self.points[..lo].to_vec();
        out.push(Pt { c: 0.0, ..self.points[lo] });
        out.extend(mid);
        out.extend(self.points[hi..].iter().map(|p| Pt { t: if dt == 0 { p.t } else { moved(p.t) }, ..*p }));
        // Of two equal points the later one stays (its curve is the one heard).
        out.dedup_by(|b, a| {
            let same = a.t == b.t && a.v == b.v;
            if same {
                *a = *b;
            }
            same
        });
        self.points = out;
        if tidy {
            if made1 {
                self.drop_redundant(if dt == 0 { t1 } else { moved(t1) });
            }
            if made0 || t0 == t1 {
                self.drop_redundant(t0);
            }
        }
    }

    /// Puts `span` at `at .. at + len`, keeping the envelope outside it.
    fn put(&mut self, at: u32, len: u32, span: &Span) {
        let end = at.saturating_add(len);
        self.splice(at, end, span.pts.iter().map(|p| Pt { t: p.t.saturating_add(at), ..*p }).collect(), 0);
        if span.pin.1 {
            self.drop_redundant(end);
        }
        if span.pin.0 {
            self.drop_redundant(at);
        }
    }

    /// Of several points on the song's first tick only the last one plays.
    fn trim_start(&mut self) {
        while self.points.len() > 1 && self.points[1].t == 0 {
            self.points.remove(0);
        }
    }

    /// `len` ticks of time inserted at `at`: the value reached there is held.
    /// A jump at `at` stays with what follows it.
    fn insert_time(&mut self, at: u32, len: u32) {
        if at == 0 {
            self.trim_start();
        }
        let lo = self.points.partition_point(|p| p.t < at);
        let hi = self.points.partition_point(|p| p.t <= at);
        let mut mid = Vec::new();
        if hi > lo + 1 {
            mid.push(Pt::new(at.saturating_add(len).min(MAX_SONG_TICKS), self.points[lo].v));
        }
        self.splice(at, at, mid, len as i64);
    }

    /// The time `t0 .. t1` goes and the gap closes.
    fn delete_time(&mut self, t0: u32, t1: u32) {
        self.splice(t0, t1, Vec::new(), t0 as i64 - t1 as i64);
        if t0 == 0 {
            self.trim_start();
        }
    }

    /// Clears the stretch `t0 .. t1`: it runs straight between the outside's
    /// values.
    fn clear(&mut self, t0: u32, t1: u32) {
        self.splice(t0, t1, Vec::new(), 0);
        self.drop_redundant(t1);
        self.drop_redundant(t0);
    }
}

impl Automation {
    /// `len` ticks inserted at `at` on every track and Main.
    #[cold]
    #[inline(never)]
    pub fn insert_time(&mut self, at: u32, len: u32) {
        for e in self.envs.values_mut() {
            if !e.is_empty() {
                Arc::make_mut(e).insert_time(at, len);
            }
        }
    }

    /// `t0 .. t1` deleted on every track and Main; the gap closes.
    #[cold]
    #[inline(never)]
    pub fn delete_time(&mut self, t0: u32, t1: u32) {
        for e in self.envs.values_mut() {
            if !e.is_empty() {
                Arc::make_mut(e).delete_time(t0, t1);
            }
        }
    }

    /// Puts `span` at `at` in `k`'s envelope.
    #[cold]
    #[inline(never)]
    pub fn put_span(&mut self, k: &AutoKey, at: u32, len: u32, span: &Span) {
        if !span.pts.is_empty() {
            self.edit(k).put(at, len, span);
        }
    }

    /// Clips of one track covering `spans` (start, end) moved together by
    /// `dt`: their automation goes with them. Clips that touch move as one;
    /// every range is read before any is cleared, and cleared before any is
    /// written (as a drag of several clips, B3).
    #[cold]
    #[inline(never)]
    pub fn move_spans(&mut self, owner: AutoOwner, mut spans: Vec<(u32, u32)>, dt: i64) {
        spans.sort_unstable();
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for (s, e) in spans {
            match runs.last_mut() {
                Some(r) if s <= r.1 => r.1 = r.1.max(e),
                _ => runs.push((s, e)),
            }
        }
        for (k, e) in self.envs.iter_mut() {
            if k.0 != owner || e.is_empty() {
                continue;
            }
            let e = Arc::make_mut(e);
            let mut read = Vec::new();
            for &(t0, t1) in &runs {
                read.push(e.span(t0, t1));
            }
            for &(t0, t1) in &runs {
                e.clear(t0, t1);
            }
            for (&(t0, t1), span) in runs.iter().zip(&read) {
                e.put((t0 as i64 + dt).max(0) as u32, t1 - t0, span);
            }
        }
    }

    /// Duplicate Track: `to` gets copies of `from`'s envelopes, the lanes it
    /// shows (the project's, or Automation Mode's own, which isn't saved) and
    /// its overrides: the copy plays and shows what the original does.
    #[cold]
    #[inline(never)]
    pub fn copy_owner(&mut self, from: AutoOwner, to: AutoOwner) {
        let mut envs = Vec::new();
        for ((o, id), e) in &self.envs {
            if *o == from {
                envs.push(((to, id.clone()), e.clone()));
            }
        }
        for (k, e) in envs {
            self.envs.insert(k, e);
        }
        if let Some(shown) = self.shown.get(&from).cloned() {
            self.shown.insert(to, shown);
        }
        if let Some(lane) = self.by_default.get(&from).cloned() {
            self.by_default.insert(to, lane);
        }
        let mut over = Vec::new();
        for (o, id) in &self.overridden {
            if *o == from {
                over.push((to, id.clone()));
            }
        }
        for k in over {
            self.overridden.insert(k);
        }
    }

    /// Forgets the lanes of tracks that `lanes` doesn't have: an undo took
    /// them away, and a new track may get the same id.
    #[cold]
    #[inline(never)]
    pub fn drop_gone(&mut self, lanes: &[Lane]) {
        let mut gone = Vec::new();
        for o in self.shown.keys().chain(self.by_default.keys()) {
            if let AutoOwner::Track(id) = *o {
                if !lanes.iter().any(|l| l.id == id) {
                    gone.push(*o);
                }
            }
        }
        for o in gone {
            self.shown.remove(&o);
            self.by_default.remove(&o);
        }
    }
}

/// A command that inserts or removes time on every track (R46, R47).
#[derive(Clone, Copy, Debug)]
pub enum TimeEdit<'a> {
    /// Insert Silence.
    Insert { at: u32, len: u32 },
    /// Delete Time, and Cut Time once it is on the clipboard.
    Delete { start: u32, end: u32 },
    /// Paste Time, its top track on `lane`.
    Paste { cb: &'a ClipBoard, at: u32, lane: usize },
    /// Duplicate Time.
    Duplicate { start: u32, end: u32 },
}

impl Arrangement {
    /// Runs a …Time command. `locked`: Lock Envelopes is on, and every
    /// envelope stays at its song position while the clips move.
    #[cold]
    #[inline(never)]
    pub fn time_edit(&mut self, e: TimeEdit, locked: bool, open: &dyn Fn(usize) -> bool) {
        let held = if locked { Some(self.automation.envs.clone()) } else { None };
        match e {
            TimeEdit::Insert { at, len } => self.insert_time(at, len),
            TimeEdit::Delete { start, end } => self.delete_time(start, end),
            TimeEdit::Paste { cb, at, lane } => self.paste_time(cb, at, lane, open),
            TimeEdit::Duplicate { start, end } => {
                let cb = self.copy_range(start, end, 0..=self.lanes.len().saturating_sub(1), true);
                self.paste_time(&cb, end, 0, open);
            }
        }
        if let Some(envs) = held {
            self.automation.envs = envs;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::{self, Project};
    use crate::history::{Doc, History, SongState};
    use crate::state::{PPQ, TICKS_PER_BAR};

    const B: u32 = TICKS_PER_BAR;
    const VOL: &str = "chip.volume";

    fn all(_: usize) -> bool {
        true
    }

    fn key(a: &Arrangement, lane: usize) -> AutoKey {
        (AutoOwner::Track(a.lanes[lane].id), VOL.into())
    }

    fn main_key() -> AutoKey {
        (AutoOwner::Main, "main.gain".into())
    }

    fn at(a: &Arrangement, k: &AutoKey, t: u32) -> f32 {
        a.automation.get(k).expect("the envelope").value_at(t as f64).unwrap()
    }

    /// Bar `n` (from 0) is flat at level `n`, for ten bars.
    fn stairs() -> Envelope {
        let mut p = Vec::new();
        for n in 0..10 {
            p.push(Pt::new(n * B, n as f32));
            p.push(Pt::new((n + 1) * B, n as f32));
        }
        Envelope::new(p)
    }

    /// The hand-made song: one-bar clips in bars 2, 4, 5 and 8 of track 1,
    /// stairs on tracks 1 and 2 and on Main.
    fn song() -> (Arrangement, Vec<u32>) {
        let mut a = Arrangement::empty();
        let ids = [2, 4, 5, 8].map(|n| a.add_clip(0, n * B, B)).to_vec();
        for k in [key(&a, 0), key(&a, 1), main_key()] {
            *a.automation.edit(&k) = stairs();
        }
        (a, ids)
    }

    /// The values in the middle of bars 0 .. 12.
    fn bars(a: &Arrangement, k: &AutoKey) -> Vec<f32> {
        (0..12).map(|n| at(a, k, n * B + B / 2)).collect()
    }

    type Edit = fn(&mut Arrangement, &[u32]);

    fn cut_paste(a: &mut Arrangement, locked: bool) {
        let cb = a.copy_range(2 * B, 4 * B, 0..=7, true);
        a.time_edit(TimeEdit::Delete { start: 2 * B, end: 4 * B }, locked, &all);
        a.time_edit(TimeEdit::Paste { cb: &cb, at: 5 * B, lane: 0 }, locked, &all);
    }

    /// Every command: its name, the edit, and track 1's values after it.
    fn commands() -> Vec<(&'static str, Edit, [i32; 12])> {
        vec![
            ("Insert Silence, 2 bars at 3", |a, _| a.time_edit(TimeEdit::Insert { at: 3 * B, len: 2 * B }, false, &all), [0, 1, 2, 2, 2, 3, 4, 5, 6, 7, 8, 9]),
            ("Delete Time, 2 to 4", |a, _| a.time_edit(TimeEdit::Delete { start: 2 * B, end: 4 * B }, false, &all), [0, 1, 4, 5, 6, 7, 8, 9, 9, 9, 9, 9]),
            ("Cut Time 2 to 4, Paste Time at 5", |a, _| cut_paste(a, false), [0, 1, 4, 5, 6, 2, 3, 7, 8, 9, 9, 9]),
            ("Duplicate Time, 2 to 4", |a, _| a.time_edit(TimeEdit::Duplicate { start: 2 * B, end: 4 * B }, false, &all), [0, 1, 2, 3, 2, 3, 4, 5, 6, 7, 8, 9]),
            (
                "Nudge the clips of 4 and 5, one bar on",
                |a, ids| {
                    a.selection = ids[1..3].to_vec();
                    assert!(a.nudge_selected(B as i64));
                },
                [0, 1, 2, 3, 4, 4, 5, 7, 8, 9, 9, 9],
            ),
            ("Duplicate Track 1", |a, _| assert!(a.duplicate_track(0).is_some()), [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 9, 9]),
        ]
    }

    /// The value in the middle of each bar, before and after each command
    /// (`--nocapture` prints the table). The bars 4 and 5 a nudge leaves run
    /// straight from the level before them (3) to the level after them (6),
    /// and bar 5 is then under the clip of bar 4: 3.75 in the middle of bar 4.
    #[test]
    fn b4_table_of_values_before_and_after() {
        println!("| Command | {} |", (0..12).map(|n| format!("{n}")).collect::<Vec<_>>().join(" | "));
        println!("|---|{}", "---|".repeat(12));
        let row = |name: &str, v: &[f32]| println!("| {name} | {} |", v.iter().map(|x| format!("{x}")).collect::<Vec<_>>().join(" | "));
        let (a, _) = song();
        row("before", &bars(&a, &key(&a, 0)));
        let mut wrong = Vec::new();
        for (name, edit, want) in commands() {
            let (mut a, ids) = song();
            edit(&mut a, &ids);
            let k = key(&a, 0);
            row(name, &bars(&a, &k));
            let want: Vec<f32> = want.iter().map(|v| *v as f32).collect();
            if !name.starts_with("Nudge") && bars(&a, &k) != want {
                wrong.push(format!("{name}: {:?}, not {want:?}", bars(&a, &k)));
            }
            if name.starts_with("Nudge") {
                // The moved bars and the outside; the vacated one apart.
                let got = bars(&a, &k);
                for n in (0..12).filter(|n| *n != 4) {
                    if got[n] != want[n] {
                        wrong.push(format!("{name}: bar {n}: {}, not {}", got[n], want[n]));
                    }
                }
                assert_eq!(got[4], 3.75, "vacated");
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    /// Lock Envelopes on: the …Time commands move clips, and every envelope
    /// stays at its song position (track's and Main's).
    #[test]
    fn b4_lock_envelopes_keeps_envelopes_through_the_time_commands() {
        let edits: [(&str, Edit); 4] = [
            ("Insert", |a, _| a.time_edit(TimeEdit::Insert { at: 3 * B, len: 2 * B }, true, &all)),
            ("Delete", |a, _| a.time_edit(TimeEdit::Delete { start: 2 * B, end: 4 * B }, true, &all)),
            ("Cut and Paste", |a, _| cut_paste(a, true)),
            ("Duplicate", |a, _| a.time_edit(TimeEdit::Duplicate { start: 2 * B, end: 4 * B }, true, &all)),
        ];
        let mut wrong = Vec::new();
        for (name, edit) in edits {
            let (mut a, ids) = song();
            let (envs, clips) = (a.automation.envs.clone(), a.clips.clone());
            edit(&mut a, &ids);
            assert_ne!(a.clips, clips, "{name}: the clips moved");
            if a.automation.envs != envs {
                wrong.push(name);
            }
        }
        assert!(wrong.is_empty(), "moved locked envelopes: {wrong:?}");
    }

    /// Automation Mode on: Duplicate Track's copy shows the lane the original
    /// shows, the mode's own (`by_default`) as much as one the project has;
    /// what the mode gave isn't saved; a lane command on the copy makes it the
    /// project's and leaves the original's alone.
    #[test]
    fn b4_duplicate_track_in_automation_mode_shows_the_same_lanes() {
        for lanes in [vec![], vec!["track.pan".to_string()], vec!["track.gain".to_string(), "track.pan".to_string()]] {
            let mut a = Arrangement::new_project();
            let owner = AutoOwner::Track(a.lanes[0].id);
            if !lanes.is_empty() {
                a.automation.shown.insert(owner, lanes.clone());
            }
            a.set_auto_mode(true);
            let want = a.auto_lanes(0);
            assert!(!want.is_empty());
            let saved = a.automation.shown.clone();
            let i = a.duplicate_track(0).unwrap();
            assert_eq!(a.auto_lanes(i), want, "the copy's lanes ({lanes:?})");
            let copy = AutoOwner::Track(a.lanes[i].id);
            if lanes.is_empty() {
                assert_eq!(a.automation.shown, saved, "nothing to save");
            } else {
                assert_eq!(a.automation.shown.get(&copy), a.automation.shown.get(&owner));
            }
            // A lane command on the copy starts from what it shows.
            let (before, orig) = (a.auto_lanes(i), a.auto_lanes(0));
            a.auto_lane_add(i);
            assert_eq!(a.auto_lanes(i)[..before.len()], before[..]);
            assert_eq!(a.auto_lanes(i).len(), before.len() + 1);
            assert_eq!(a.auto_lanes(0), orig, "the original's lanes");
            a.auto_lane_remove(i, 0);
            assert_eq!(a.auto_lanes(0), orig, "the original's lanes");
        }
    }

    fn project(a: &Arrangement) -> Project {
        let mut p = Project::new_empty();
        p.arrangement = a.clone();
        p
    }

    fn doc(a: &Arrangement) -> Doc {
        Doc::of(a, 150.0, engine::Params::default()).with_song(SongState::default())
    }

    /// Runs `edit` as one step, undoes it: the file's text is the same as
    /// before, byte for byte, and so is the engine's snapshot of the song.
    fn undone(mut a: Arrangement, edit: &dyn Fn(&mut Arrangement)) -> (String, String) {
        let before = file::to_string(&project(&a));
        let mut h = History::new(doc(&a));
        edit(&mut a);
        h.commit(doc(&a));
        h.undo(doc(&a)).expect("a step").apply_to(&mut a);
        (before, file::to_string(&project(&a)))
    }

    /// Undo of each command is a byte-identical file, with lanes shown in
    /// Automation Mode and an envelope of every kind.
    #[test]
    fn b4_undo_is_a_byte_identical_document() {
        let mut wrong = Vec::new();
        for (name, edit, _) in commands() {
            for shown in [false, true] {
                let (mut a, ids) = song();
                if shown {
                    let k = key(&a, 0);
                    a.automation.shown.insert(k.0, vec![VOL.into()]);
                }
                let (before, after) = undone(a, &|a| edit(a, &ids));
                if before != after {
                    wrong.push(format!("{name} (lane shown: {shown})"));
                }
            }
        }
        assert!(wrong.is_empty(), "undo leaves the file different: {wrong:?}");
    }

    /// A track that an undo takes away leaves nothing for the next one: a new
    /// track has the same id, and must not show or play its lanes.
    #[test]
    fn b4_undone_duplicate_leaves_nothing_for_the_next_track() {
        let (mut a, _) = song();
        let k = key(&a, 0);
        a.automation.shown.insert(k.0, vec![VOL.into()]);
        a.automation.overridden.insert(k.clone());
        let mut h = History::new(doc(&a));
        let i = a.duplicate_track(0).unwrap();
        let gone = a.lanes[i].id;
        h.commit(doc(&a));
        h.undo(doc(&a)).unwrap().apply_to(&mut a);
        let owner = AutoOwner::Track(gone);
        assert_eq!(a.automation.shown.get(&owner), None, "its lanes are gone");
        assert!(!a.automation.overridden.iter().any(|(o, _)| *o == owner), "its overrides are gone");
        assert!(a.automation.envs.keys().all(|(o, _)| *o != owner), "its envelopes are gone");
    }

    struct Rnd(u32);

    impl Rnd {
        fn n(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (self.0 >> 8) % n
        }

        fn env(&mut self) -> Envelope {
            let n = 1 + self.n(8);
            Envelope::new((0..n).map(|_| Pt { t: self.n(40) * 100, v: self.n(16) as f32, c: self.n(19) as f32 / 10.0 - 0.9 }).collect())
        }
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    /// Clips nudged together, with gaps, touching or both, on random
    /// envelopes: each stretch at its new place is the old one, and nothing
    /// outside the old and the new places changes. Every range is read before
    /// any is written: one may land where another was.
    #[test]
    fn b4_nudging_several_clips_keeps_what_plays() {
        let mut r = Rnd(11);
        for case in 0..500 {
            let old = r.env();
            let mut spans = Vec::new();
            let mut t = r.n(8) * 100;
            for _ in 0..1 + r.n(4) {
                let len = 100 + r.n(6) * 100;
                spans.push((t, t + len));
                t += len + if r.n(3) == 0 { 0 } else { 100 + r.n(5) * 100 };
            }
            let min = spans[0].0 as i64;
            let d = 50 * (1 + r.n(24)) as i64;
            let dt = if r.n(2) == 0 { d } else { -d.min(min) };
            if dt == 0 {
                continue;
            }
            let mut a = Arrangement::empty();
            let k = key(&a, 0);
            *a.automation.edit(&k) = old.clone();
            let mut order = spans.clone();
            if r.n(2) == 0 {
                order.reverse();
            }
            a.automation.move_spans(k.0, order, dt);
            let e = a.automation.get(&k).unwrap().clone();
            let inside = |t: u32, d: i64| spans.iter().any(|s| (t as i64) >= s.0 as i64 + d && (t as i64) < s.1 as i64 + d);
            for t in (0..8000).step_by(10) {
                let want = if inside(t, dt) { old.value_at((t as i64 - dt) as f64) } else { old.value_at(t as f64) };
                if inside(t, dt) || !inside(t, 0) {
                    let got = e.value_at(t as f64).unwrap();
                    assert!(close(got, want.unwrap()), "case {case}: {spans:?} by {dt}, tick {t}: {got}, not {want:?}\nold {old:?}\nnew {e:?}");
                }
            }
        }
    }

    /// Identities on random envelopes: Insert Silence then Delete Time of the
    /// same time, Cut Time then Paste Time back in place, and Duplicate Time
    /// then deleting the copy all play as before.
    #[test]
    fn b4_time_commands_undo_each_other() {
        let mut r = Rnd(23);
        for case in 0..500 {
            let mut a = Arrangement::empty();
            let k = key(&a, 0);
            *a.automation.edit(&k) = r.env();
            let old = a.automation.get(&k).unwrap().clone();
            let start = r.n(40) * 100 + 50 * r.n(2);
            let len = 100 + r.n(12) * 100;
            let base = a.clone();
            let same = |what: &str, a: &Arrangement| {
                for t in (0..8000).step_by(10) {
                    let (got, want) = (at(a, &k, t), old.value_at(t as f64).unwrap());
                    assert!(close(got, want), "case {case} {what} {start}+{len}: tick {t}: {got}, not {want}\n{old:?}\n{:?}", a.automation.get(&k));
                }
            };
            a.time_edit(TimeEdit::Insert { at: start, len }, false, &all);
            a.time_edit(TimeEdit::Delete { start, end: start + len }, false, &all);
            same("insert, delete", &a);
            let mut a = base.clone();
            let cb = a.copy_range(start, start + len, 0..=7, true);
            a.time_edit(TimeEdit::Delete { start, end: start + len }, false, &all);
            if a.automation.get(&k).is_some() {
                a.time_edit(TimeEdit::Paste { cb: &cb, at: start, lane: 0 }, false, &all);
                same("cut, paste", &a);
            }
            let mut a = base.clone();
            a.time_edit(TimeEdit::Duplicate { start, end: start + len }, false, &all);
            for t in (0..len).step_by(10) {
                let (x, y) = (at(&a, &k, start + t), at(&a, &k, start + len + t));
                assert!(close(x, y), "case {case} duplicate {start}+{len}: tick {t}: {x} and {y}\n{old:?}");
            }
            a.time_edit(TimeEdit::Delete { start: start + len, end: start + 2 * len }, false, &all);
            same("duplicate, delete the copy", &a);
        }
    }

    /// Inserted time holds the value the envelope has reached there, on random
    /// envelopes: at a jump, the value before it (the jump stays with what
    /// follows); at the song's start, the value that plays there.
    #[test]
    fn b4_inserted_time_holds_the_value() {
        let mut r = Rnd(41);
        for case in 0..500 {
            let mut a = Arrangement::empty();
            let k = key(&a, 0);
            *a.automation.edit(&k) = r.env();
            let old = a.automation.get(&k).unwrap().clone();
            let start = if r.n(8) == 0 { 0 } else { r.n(40) * 100 + 50 * r.n(2) };
            let len = 100 + r.n(12) * 100;
            let hold = if start == 0 { old.value_at(0.0) } else { old.value_at(start as f64 - 1e-3) }.unwrap();
            a.time_edit(TimeEdit::Insert { at: start, len }, false, &all);
            for t in (start..start + len).step_by(10) {
                let got = at(&a, &k, t);
                assert!(close(got, hold), "case {case}: {start}+{len}, tick {t}: {got}, not {hold}\n{old:?}");
            }
            for t in (0..6000).step_by(10) {
                let want = old.value_at(t as f64).unwrap();
                let got = at(&a, &k, if t < start { t } else { t + len });
                assert!(close(got, want), "case {case}: {start}+{len}, tick {t}: {got}, not {want}\n{old:?}");
            }
        }
    }

    /// Undo on random envelopes is the same file, for a random command.
    #[test]
    fn b4_random_undo_is_byte_identical() {
        let mut r = Rnd(37);
        for case in 0..500 {
            let (mut a, ids) = song();
            for k in [key(&a, 0), key(&a, 1), main_key()] {
                *a.automation.edit(&k) = r.env();
            }
            let (start, len) = (r.n(40) * 100, 100 + r.n(30) * 100);
            let pick = r.n(5);
            let (before, after) = undone(a, &|a| match pick {
                0 => a.time_edit(TimeEdit::Insert { at: start, len }, false, &all),
                1 => a.time_edit(TimeEdit::Delete { start, end: start + len }, false, &all),
                2 => a.time_edit(TimeEdit::Duplicate { start, end: start + len }, false, &all),
                3 => {
                    a.selection = ids.clone();
                    a.nudge_selected(PPQ as i64);
                }
                _ => assert!(a.duplicate_track(0).is_some()),
            });
            assert_eq!(before, after, "case {case}, command {pick}");
        }
    }

    /// Times past the song's end are clamped, as the clips' are.
    #[test]
    fn b4_insert_time_at_the_end_stays_in_the_song() {
        let mut a = Arrangement::empty();
        let k = key(&a, 0);
        *a.automation.edit(&k) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(MAX_SONG_TICKS - 10, 5.0)]);
        a.time_edit(TimeEdit::Insert { at: B, len: 2 * B }, false, &all);
        assert!(a.automation.get(&k).unwrap().points.iter().all(|p| p.t <= MAX_SONG_TICKS));
    }
}
