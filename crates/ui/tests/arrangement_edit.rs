//! The arrangement edit commands (`edit.rs`) on the real app model: copy,
//! cut and paste, duplicate, delete, split, consolidate and the …Time
//! commands with Insert Silence (Live manual 6.11). Each one that changes
//! the song is one undo step, and one that can't do anything leaves the
//! song and the undo history alone.
//!
//! `build_ui` in a bare vizia context, no audio device, its own data folder;
//! the commands go in as `AppEvent::Run`, as a key or a menu sends them.

use std::sync::Once;

use ui::notes::Note;
use ui::shortcuts::Action;
use ui::state::{self, Clip, Target, TimeSel, PPQ, TICKS_PER_BAR};
use ui::{AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

const BAR: u32 = TICKS_PER_BAR;

/// One clip as the song has it: track, start, length (ticks).
type Span = (usize, u32, u32);

/// What the song is, for comparisons: the clips, and the notes each track
/// plays (absolute start, pitch), whichever clips they are in.
#[derive(Clone, Debug, PartialEq)]
struct Song {
    clips: Vec<Span>,
    heard: Vec<(usize, u32, u8)>,
}

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
    /// The song before the test's own one was committed.
    before_setup: Song,
    /// The ids of the clips the test starts with: A, B, C.
    ids: [u32; 3],
}

fn note(id: u32, start: u32, pitch: u8) -> Note {
    Note { id, start, len: PPQ, pitch, volume: None, fx: Default::default() }
}

impl App {
    /// The app with three clips, committed as one undo step:
    /// A on track 0, bars 0–2, notes 60 at bar 0 and 62 at bar 1;
    /// B on track 1, bars 1–3, note 64 at its start;
    /// C on track 0, bars 4–5, no notes.
    fn new() -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-edit-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::env::set_var("CARTWAVE_DATA_DIR", &dir);
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let mut cx = Context::new();
        cx.windows.insert(Entity::root(), WindowState::default());
        ui::build_ui(&mut cx);
        let s = cx.data::<AppState>().s;
        let mut app = App { cx, ev: EventManager::new(), s, before_setup: Song { clips: vec![], heard: vec![] }, ids: [0; 3] };
        app.before_setup = app.song();
        let mut ids = [0; 3];
        app.s.arrangement.update(|a| {
            a.clips.clear();
            a.selection.clear();
            a.track_sel.clear();
            let add =|a: &mut state::Arrangement, lane, start, len, notes| {
                let id = a.next_id;
                a.next_id += 1;
                a.push_clip(Clip::new(id, lane, start, len, format!("clip {id}"), notes));
                id
            };
            ids[0] = add(a, 0, 0, 2 * BAR, vec![note(1, 0, 60), note(2, BAR, 62)]);
            ids[1] = add(a, 1, BAR, 2 * BAR, vec![note(1, 0, 64)]);
            ids[2] = add(a, 0, 4 * BAR, BAR, vec![]);
            a.insert = (0, 0);
        });
        app.ids = ids;
        app.s.time_sel.set(None);
        app.send(AppEvent::Commit);
        app.s.arrangement.with_untracked(|a| assert!(a.lanes.len() >= 6, "the scenario needs six tracks"));
        assert_ne!(app.before_setup, app.start(), "the scenario: the setup is its own undo step");
        app
    }

    /// The song the test starts with.
    fn start(&self) -> Song {
        Song {
            clips: vec![(0, 0, 2 * BAR), (0, 4 * BAR, BAR), (1, BAR, 2 * BAR)],
            heard: vec![(0, 0, 60), (0, BAR, 62), (1, BAR, 64)],
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
    }

    fn run(&mut self, a: Action) {
        self.s.status.set(String::new());
        self.send(AppEvent::Run(a));
    }

    fn song(&self) -> Song {
        self.s.arrangement.with_untracked(|a| {
            let mut clips: Vec<Span> = a.clips.iter().map(|c| (c.lane, c.start_ticks, c.len_ticks)).collect();
            clips.sort_unstable();
            let mut heard: Vec<(usize, u32, u8)> =
                a.clips.iter().flat_map(|c| c.audible_notes().map(move |n| (c.lane, c.start_ticks + n.start, n.pitch))).collect();
            heard.sort_unstable();
            Song { clips, heard }
        })
    }

    fn select(&mut self, ids: &[u32]) {
        self.s.arrangement.update(|a| a.selection = ids.to_vec());
    }

    fn time(&mut self, start: u32, end: u32, lane0: usize, lane1: usize) {
        self.s.time_sel.set(Some(TimeSel { start, end, lane0, lane1 }));
    }

    fn insert_at(&mut self, tick: u32, lane: usize) {
        self.s.arrangement.update(|a| a.insert = (tick, lane));
    }

    fn selection(&self) -> Vec<Span> {
        self.s.arrangement.with_untracked(|a| {
            let mut v: Vec<Span> = a.selection.iter().filter_map(|id| a.clip(*id)).map(|c| (c.lane, c.start_ticks, c.len_ticks)).collect();
            v.sort_unstable();
            v
        })
    }

    fn status(&self) -> String {
        self.s.status.get_untracked()
    }

    /// The last command was one undo step from `before`: one Undo gives
    /// `before` back, Redo gives the edit again.
    fn one_step(&mut self, before: &Song) {
        let after = self.song();
        assert_ne!(&after, before, "the scenario: the command changed the song");
        self.send(AppEvent::Undo);
        assert_eq!(&self.song(), before, "one Undo takes the whole command back");
        self.send(AppEvent::Redo);
        assert_eq!(self.song(), after, "Redo puts it back");
    }

    /// The song is the test's start and nothing was added to undo: one Undo
    /// takes back the setup.
    fn unchanged_no_step(&mut self) {
        assert_eq!(self.song(), self.start(), "the song is unchanged");
        self.send(AppEvent::Undo);
        assert_eq!(self.song(), self.before_setup, "no undo step was added");
    }
}

// ───────────────────────────── Copy, cut, paste ─────────────────────────────

/// A9: Copy takes the selected clips; Paste puts them at the insert marker,
/// on its track; the marker moves to their end, so a second Paste follows on.
#[test]
fn copy_then_paste_twice_follows_on() {
    let mut app = App::new();
    app.select(&[app.ids[0]]);
    app.run(Action::Copy);
    assert_eq!(app.song(), app.start(), "Copy doesn't change the song");
    app.insert_at(8 * BAR, 2);
    let start = app.song();
    app.run(Action::Paste);
    let one = app.song();
    assert!(one.clips.contains(&(2, 8 * BAR, 2 * BAR)), "pasted at the marker, on its track: {:?}", one.clips);
    assert!(one.heard.contains(&(2, 8 * BAR, 60)) && one.heard.contains(&(2, 9 * BAR, 62)), "with its notes");
    assert_eq!(app.selection(), [(2, 8 * BAR, 2 * BAR)], "the pasted clip is selected");
    assert_eq!(app.s.arrangement.with_untracked(|a| a.insert), (10 * BAR, 2), "the marker moved to its end");
    app.one_step(&start);
    app.run(Action::Paste);
    assert!(app.song().clips.contains(&(2, 10 * BAR, 2 * BAR)), "the second paste follows the first");
    app.one_step(&one);
    app.send(AppEvent::Undo);
    app.send(AppEvent::Undo);
    assert_eq!(app.song(), app.start());
}

/// Cut is Copy and Delete in one undo step.
#[test]
fn cut_removes_the_clip_and_keeps_it_for_paste() {
    let mut app = App::new();
    app.select(&[app.ids[1]]);
    app.run(Action::Cut);
    let cut = app.song();
    assert_eq!(cut.clips, [(0, 0, 2 * BAR), (0, 4 * BAR, BAR)], "B went");
    app.one_step(&app.start());
    app.insert_at(0, 3);
    app.run(Action::Paste);
    assert!(app.song().clips.contains(&(3, 0, 2 * BAR)), "B pastes where the marker is");
    assert!(app.song().heard.contains(&(3, 0, 64)));
    app.one_step(&cut);
}

/// A9: with a time selection, Copy takes its contents on its tracks (clips
/// cut at its edges); Paste keeps their track offsets.
#[test]
fn copy_a_time_selection_takes_its_part_of_each_clip() {
    let mut app = App::new();
    app.time(BAR, 3 * BAR, 0, 1);
    app.run(Action::Copy);
    assert_eq!(app.song(), app.start(), "Copy doesn't change the song");
    app.insert_at(8 * BAR, 2);
    app.run(Action::Paste);
    let s = app.song();
    assert!(s.clips.contains(&(2, 8 * BAR, BAR)), "A's part, bars 1–2: {:?}", s.clips);
    assert!(s.clips.contains(&(3, 8 * BAR, 2 * BAR)), "B's part, all of it: {:?}", s.clips);
    assert!(s.heard.contains(&(2, 8 * BAR, 62)) && s.heard.contains(&(3, 8 * BAR, 64)), "their notes: {:?}", s.heard);
    assert_eq!(s.heard.iter().filter(|n| n.0 >= 2).count(), 2, "nothing from outside the selection: {:?}", s.heard);
    assert_eq!(app.s.time_sel.get_untracked(), None, "Paste ends the time selection");
    app.one_step(&app.start());
}

/// Cut with a time selection: the range's contents go (clips split at its
/// edges), no gap closes.
#[test]
fn cut_a_time_selection_clears_it() {
    let mut app = App::new();
    app.time(BAR, 3 * BAR, 0, 1);
    app.run(Action::Cut);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, BAR), (0, 4 * BAR, BAR)], "A cut at bar 1, B gone, C stays");
    assert_eq!(s.heard, [(0, 0, 60)]);
    app.one_step(&app.start());
    app.insert_at(6 * BAR, 0);
    app.run(Action::Paste);
    assert!(app.song().clips.contains(&(0, 6 * BAR, BAR)) && app.song().clips.contains(&(1, 6 * BAR, 2 * BAR)));
}

/// Nothing selected: Copy says why and the clipboard stays empty; Paste
/// with an empty clipboard says why. Neither touches the song or undo.
#[test]
fn copy_and_paste_with_nothing_say_why() {
    let mut app = App::new();
    app.run(Action::Copy);
    assert!(!app.status().is_empty(), "Copy with nothing selected says why");
    app.run(Action::Paste);
    assert!(!app.status().is_empty(), "Paste with an empty clipboard says why");
    app.unchanged_no_step();
}

/// C-01 (the owner's decision of 2026-12-04): a track on a channel the
/// target lacks (a VRC6 track under NES) plays as a studio track and takes
/// edits like any other; nothing is dimmed for being "not hardware" (it used
/// to be, F-04, and Paste skipped it).
#[test]
fn paste_lands_on_a_track_whose_channel_the_target_lacks() {
    let mut app = App::new();
    app.s.target.set(Target::Nes2A03);
    app.send(AppEvent::Commit);
    let chip = app.s.target.get_untracked();
    let lacks5 = app.s.arrangement.with_untracked(|a| a.lanes[5].channel.is_some_and(|c| !chip.has_channel(c)));
    assert!(lacks5, "the scenario: track 5 is on a channel NES doesn't have");
    app.select(&[app.ids[0], app.ids[1]]);
    app.run(Action::Copy);
    app.insert_at(8 * BAR, 4);
    let before = app.song();
    app.run(Action::Paste);
    let s = app.song();
    assert!(s.clips.contains(&(4, 8 * BAR, 2 * BAR)), "A's copy on track 4: {:?}", s.clips);
    assert!(s.clips.contains(&(5, 9 * BAR, 2 * BAR)), "B's copy on track 5: {:?}", s.clips);
    app.one_step(&before);
    // Select All takes its clips too.
    app.run(Action::SelectAll);
    let (on5, sel) = app.s.arrangement.with_untracked(|a| (a.clips.iter().filter(|c| c.lane == 5).map(|c| c.id).collect::<Vec<_>>(), a.selection.clone()));
    assert!(!on5.is_empty() && on5.iter().all(|id| sel.contains(id)), "{on5:?} in {sel:?}");
}

// ───────────────────────────── Duplicate ─────────────────────────────

/// A10: Duplicate places copies of the selected clips right after them; the
/// copies become the selection.
#[test]
fn duplicate_clips_places_copies_after_them() {
    let mut app = App::new();
    app.select(&[app.ids[0], app.ids[1]]);
    app.run(Action::Duplicate);
    let s = app.song();
    // The span is bars 0–3, so the copies start 3 bars later.
    assert!(s.clips.contains(&(0, 3 * BAR, 2 * BAR)) && s.clips.contains(&(1, 4 * BAR, 2 * BAR)), "{:?}", s.clips);
    assert_eq!(app.selection(), [(0, 3 * BAR, 2 * BAR), (1, 4 * BAR, 2 * BAR)]);
    assert!(s.heard.contains(&(0, 3 * BAR, 60)) && s.heard.contains(&(1, 4 * BAR, 64)));
    app.one_step(&app.start());
}

/// A10: with a time selection, its contents are copied right after it, and
/// the selection moves onto the copy.
#[test]
fn duplicate_a_time_selection() {
    let mut app = App::new();
    app.time(0, BAR, 0, 1);
    app.run(Action::Duplicate);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, BAR), (0, BAR, BAR), (0, 4 * BAR, BAR), (1, BAR, 2 * BAR)], "A's first bar again at bar 1");
    assert!(s.heard.contains(&(0, BAR, 60)), "with its note: {:?}", s.heard);
    assert_eq!(app.s.time_sel.get_untracked(), Some(TimeSel { start: BAR, end: 2 * BAR, lane0: 0, lane1: 1 }));
    app.one_step(&app.start());
}

#[test]
fn duplicate_with_nothing_says_why() {
    let mut app = App::new();
    app.run(Action::Duplicate);
    assert!(!app.status().is_empty());
    app.unchanged_no_step();
}

// ───────────────────────────── Delete ─────────────────────────────

#[test]
fn delete_removes_the_selected_clips() {
    let mut app = App::new();
    app.select(&[app.ids[0], app.ids[2]]);
    app.run(Action::Delete);
    assert_eq!(app.song().clips, [(1, BAR, 2 * BAR)]);
    app.one_step(&app.start());
}

/// A11, F-22: Delete with a time selection removes its contents on its
/// tracks only, splitting clips at its edges; no gap closes.
#[test]
fn delete_a_time_selection_splits_at_its_edges() {
    let mut app = App::new();
    app.time(BAR / 2, BAR + BAR / 2, 0, 0);
    app.run(Action::Delete);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, BAR / 2), (0, BAR + BAR / 2, BAR / 2), (0, 4 * BAR, BAR), (1, BAR, 2 * BAR)], "B (track 1) untouched");
    assert_eq!(s.heard, [(0, 0, 60), (1, BAR, 64)], "the note at bar 1 was inside the range");
    app.one_step(&app.start());
}

/// R86 / R87: with only a track selected (no clip, no time), Delete and
/// Duplicate act on the track, each one undo step.
#[test]
fn delete_and_duplicate_a_selected_track() {
    let mut app = App::new();
    let tracks = |app: &App| app.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.id).collect::<Vec<_>>());
    let start = tracks(&app);
    app.s.arrangement.update(|a| a.track_sel = vec![2]);
    app.run(Action::Duplicate);
    let dup = tracks(&app);
    assert_eq!(dup.len(), start.len() + 1, "a copy of track 2");
    assert_eq!(app.song(), app.start(), "no clip changed (track 2 has none)");
    app.send(AppEvent::Undo);
    assert_eq!(tracks(&app), start, "one undo step");
    app.s.arrangement.update(|a| a.track_sel = vec![2]);
    app.run(Action::Delete);
    let del = tracks(&app);
    assert_eq!(del.len(), start.len() - 1);
    assert!(!del.contains(&start[2]), "track 2 went");
    app.send(AppEvent::Undo);
    assert_eq!(tracks(&app), start, "one undo step");
    assert_eq!(app.song(), app.start());
}

// ───────────────────────────── Split ─────────────────────────────

/// R38: with no clip selected, the clips on the marker's track are split at
/// the marker; the notes play as before.
#[test]
fn split_at_the_marker() {
    let mut app = App::new();
    app.insert_at(BAR, 0);
    app.run(Action::Split);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, BAR), (0, BAR, BAR), (0, 4 * BAR, BAR), (1, BAR, 2 * BAR)]);
    assert_eq!(s.heard, app.start().heard, "the same notes play");
    app.one_step(&app.start());
}

/// R38: the selected clips are split at the marker whatever its track; the
/// right parts join the selection.
#[test]
fn split_the_selected_clips() {
    let mut app = App::new();
    app.select(&[app.ids[0], app.ids[1]]);
    app.insert_at(BAR + BAR / 2, 3);
    app.run(Action::Split);
    let h = BAR + BAR / 2;
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, h), (0, h, BAR / 2), (0, 4 * BAR, BAR), (1, BAR, BAR / 2), (1, h, h)]);
    assert_eq!(app.selection().len(), 4, "both parts of each are selected");
    assert_eq!(s.heard, app.start().heard);
    app.one_step(&app.start());
}

/// R38: with a time selection, its contents become clips of their own and
/// are selected; the time selection ends.
#[test]
fn split_a_time_selection_isolates_it() {
    let mut app = App::new();
    app.time(BAR / 2, BAR + BAR / 2, 0, 1);
    app.run(Action::Split);
    let (q, h) = (BAR / 2, BAR + BAR / 2);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, q), (0, q, BAR), (0, h, q), (0, 4 * BAR, BAR), (1, BAR, q), (1, h, h)]);
    assert_eq!(app.selection(), [(0, q, BAR), (1, BAR, q)]);
    assert_eq!(app.s.time_sel.get_untracked(), None);
    assert_eq!(s.heard, app.start().heard);
    app.one_step(&app.start());
}

#[test]
fn split_outside_any_clip_says_why() {
    let mut app = App::new();
    app.insert_at(3 * BAR, 0);
    app.run(Action::Split);
    assert!(!app.status().is_empty());
    app.unchanged_no_step();
}

// ───────────────────────────── Consolidate ─────────────────────────────

/// R39: the selected clips on a track become one clip from the first start
/// to the last end; the notes play as before.
#[test]
fn consolidate_the_selected_clips() {
    let mut app = App::new();
    app.select(&[app.ids[0], app.ids[2]]);
    app.run(Action::Consolidate);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, 5 * BAR), (1, BAR, 2 * BAR)]);
    assert_eq!(s.heard, app.start().heard);
    assert_eq!(app.selection(), [(0, 0, 5 * BAR)]);
    app.one_step(&app.start());
}

/// R39: with a time selection, each track's contents become one clip that
/// spans it exactly.
#[test]
fn consolidate_a_time_selection() {
    let mut app = App::new();
    app.time(BAR, 4 * BAR, 0, 1);
    app.run(Action::Consolidate);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, BAR), (0, BAR, 3 * BAR), (0, 4 * BAR, BAR), (1, BAR, 3 * BAR)]);
    assert_eq!(s.heard, app.start().heard);
    assert_eq!(app.s.time_sel.get_untracked(), None);
    app.one_step(&app.start());
}

#[test]
fn consolidate_one_clip_says_why() {
    let mut app = App::new();
    app.select(&[app.ids[0]]);
    app.run(Action::Consolidate);
    assert!(!app.status().is_empty());
    app.unchanged_no_step();
}

// ───────────────────────────── The …Time commands (manual 6.11) ─────────────────────────────

/// Copy Time takes the range on every track and leaves the song alone;
/// Paste Time inserts that much time at the marker on every track and puts
/// the copy there (from the first track), the time selection on it.
#[test]
fn copy_time_then_paste_time() {
    let mut app = App::new();
    // On track 1 only: the …Time commands act on every track all the same.
    app.time(BAR, 2 * BAR, 1, 1);
    app.run(Action::CopyTime);
    assert!(!app.status().is_empty(), "Copy Time says what it did");
    app.unchanged_no_step();
    app.send(AppEvent::Redo);
    assert_eq!(app.song(), app.start());

    app.insert_at(BAR, 3);
    app.run(Action::PasteTime);
    let s = app.song();
    // A split at bar 1 and its right part moved a bar on; B and C moved a
    // bar on; the copied bar on tracks 0 and 1 at bar 1.
    assert_eq!(s.clips, [(0, 0, BAR), (0, BAR, BAR), (0, 2 * BAR, BAR), (0, 5 * BAR, BAR), (1, BAR, BAR), (1, 2 * BAR, 2 * BAR)]);
    assert_eq!(s.heard, [(0, 0, 60), (0, BAR, 62), (0, 2 * BAR, 62), (1, BAR, 64), (1, 2 * BAR, 64)]);
    let lanes = app.s.arrangement.with_untracked(|a| a.lanes.len());
    assert_eq!(app.s.time_sel.get_untracked(), Some(TimeSel { start: BAR, end: 2 * BAR, lane0: 0, lane1: lanes - 1 }));
    app.one_step(&app.start());
}

/// Cut Time on the selected clips' span: that time goes on every track and
/// the gap closes.
#[test]
fn cut_time_closes_the_gap() {
    let mut app = App::new();
    app.select(&[app.ids[1]]);
    app.run(Action::CutTime);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, BAR), (0, 2 * BAR, BAR)], "A to bar 1, B gone, C two bars earlier");
    app.one_step(&app.start());
    app.insert_at(0, 0);
    app.run(Action::PasteTime);
    assert_eq!(app.song().clips, [(0, 0, BAR), (0, 2 * BAR, BAR), (0, 4 * BAR, BAR), (1, 0, 2 * BAR)], "the cut time pastes back");
}

#[test]
fn delete_time_closes_the_gap_on_every_track() {
    let mut app = App::new();
    app.time(2 * BAR, 4 * BAR, 0, 0);
    app.run(Action::DeleteTime);
    assert_eq!(app.song().clips, [(0, 0, 2 * BAR), (0, 2 * BAR, BAR), (1, BAR, BAR)], "B (track 1) cut too; C moved");
    assert_eq!(app.s.time_sel.get_untracked(), None);
    app.one_step(&app.start());
}

/// Duplicate Time inserts a copy of the range right after it on every
/// track; the time selection moves onto the copy.
#[test]
fn duplicate_time_inserts_a_copy() {
    let mut app = App::new();
    app.time(0, BAR, 0, 0);
    app.run(Action::DuplicateTime);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, BAR), (0, BAR, BAR), (0, 2 * BAR, BAR), (0, 5 * BAR, BAR), (1, 2 * BAR, 2 * BAR)]);
    assert_eq!(s.heard, [(0, 0, 60), (0, BAR, 60), (0, 2 * BAR, 62), (1, 2 * BAR, 64)]);
    let lanes = app.s.arrangement.with_untracked(|a| a.lanes.len());
    assert_eq!(app.s.time_sel.get_untracked(), Some(TimeSel { start: BAR, end: 2 * BAR, lane0: 0, lane1: lanes - 1 }));
    app.one_step(&app.start());
}

/// R47: Insert Silence puts the time selection's length of empty time at
/// its start, on every track.
#[test]
fn insert_silence() {
    let mut app = App::new();
    app.time(BAR, 2 * BAR, 0, 0);
    app.run(Action::InsertSilence);
    let s = app.song();
    assert_eq!(s.clips, [(0, 0, BAR), (0, 2 * BAR, BAR), (0, 5 * BAR, BAR), (1, 2 * BAR, 2 * BAR)]);
    assert_eq!(s.heard, [(0, 0, 60), (0, 2 * BAR, 62), (1, 2 * BAR, 64)]);
    app.one_step(&app.start());
}

#[test]
fn time_commands_with_nothing_say_why() {
    let mut app = App::new();
    for a in [Action::InsertSilence, Action::DeleteTime, Action::CutTime, Action::DuplicateTime, Action::CopyTime, Action::PasteTime] {
        app.run(a);
        assert!(!app.status().is_empty(), "{a:?} with nothing selected says why");
        assert_eq!(app.song(), app.start(), "{a:?} changed nothing");
    }
    app.unchanged_no_step();
}
