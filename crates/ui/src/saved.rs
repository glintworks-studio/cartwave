//! What the project was when it was last saved, opened or created, and
//! whether the project now differs from it (F-01: the unsaved mark and the
//! "Save changes?" prompts).

use std::collections::BTreeMap;

use crate::automation::AutoOwner;
use crate::history::Doc;
use crate::state::Arrangement;
use crate::Extras;

/// The last saved, opened or created state of the project.
pub(crate) struct Saved {
    pub(crate) doc: Doc,
    extras: Extras,
    /// The automation lanes shown per track: in the file, not in undo.
    shown: BTreeMap<AutoOwner, Vec<String>>,
    /// Explicit hides the file can't tell (`Automation::hides`).
    hides: u32,
}

impl Saved {
    /// `doc` and `extras` (both of `a`, as it is now) are what is saved.
    pub(crate) fn of(a: &Arrangement, doc: Doc, extras: Extras) -> Self {
        Self { doc, extras, shown: a.automation.shown.clone(), hides: a.automation.hides }
    }

    /// The project is as saved: `current` is the last committed document, `a`
    /// the live arrangement. Asked every tick: the shown lanes are compared in
    /// place, not copied. Automation Mode and the lanes it adds by default
    /// are view state: not compared, not saved.
    pub(crate) fn matches(&self, a: &Arrangement, current: &Doc, extras: &Extras) -> bool {
        current.same_as(&self.doc) && *extras == self.extras && self.hides == a.automation.hides && same_shown(&self.shown, &a.automation.shown)
    }
}

/// The lanes shown per track as the file has them (autosave compares them
/// once per interval, so a copy).
pub(crate) fn shown_in_file(a: &Arrangement) -> BTreeMap<AutoOwner, Vec<String>> {
    a.automation.shown.iter().filter(|(_, v)| !v.is_empty()).map(|(o, v)| (*o, v.clone())).collect()
}

/// The same lanes as the file has them: a track's empty list isn't written.
fn same_shown(a: &BTreeMap<AutoOwner, Vec<String>>, b: &BTreeMap<AutoOwner, Vec<String>>) -> bool {
    a.iter().filter(|(_, v)| !v.is_empty()).eq(b.iter().filter(|(_, v)| !v.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::AutoOwner;
    use crate::file::{self, Project};
    use crate::history::{History, SongState};

    fn extras(p: &Project) -> Extras {
        Extras {
            target: p.target,
            filter: p.filter,
            filter_auto: p.filter_auto,
            loop_start: p.loop_start_ticks,
            loop_end: p.loop_end_ticks,
            loop_on: p.loop_on,
            mute: p.mute.clone(),
            solo: p.solo.clone(),
            master_db: p.master_db,
            format: (p.rate, p.bits),
        }
    }

    fn doc(p: &Project) -> Doc {
        let song = SongState { target: p.target, loop_start: p.loop_start_ticks, loop_end: p.loop_end_ticks, loop_on: p.loop_on };
        Doc::of(&p.arrangement, p.bpm, p.arrangement.console_params(p.target)).with_song(song)
    }

    /// A project on disk with one lane shown under its first track.
    fn saved_project() -> (Project, AutoOwner, Saved, History) {
        let mut p = Project::new_empty();
        p.arrangement = crate::mock::demo_arrangement();
        let owner = AutoOwner::Track(p.arrangement.lanes[0].id);
        p.arrangement.automation.shown.insert(owner, vec!["track.gain".into()]);
        let saved = Saved::of(&p.arrangement, doc(&p), extras(&p));
        let h = History::new(doc(&p));
        (p, owner, saved, h)
    }

    /// The tick's commit, then: is the project as saved?
    fn tick(p: &Project, saved: &Saved, h: &mut History) -> bool {
        h.commit(doc(p));
        saved.matches(&p.arrangement, h.current(), &extras(p))
    }

    /// Showing or hiding an automation lane changes the saved file, so it
    /// leaves the project unsaved; it is never an undo step (shown lanes are
    /// saved, not undoable).
    #[test]
    fn showing_or_hiding_a_lane_is_an_unsaved_change_but_not_an_undo_step() {
        type Change = fn(&mut Vec<String>);
        let changes: [(&str, Change); 4] = [
            ("show", |v| v.push("track.pan".into())),
            ("hide", |v| v.clear()),
            ("replace", |v| v[0] = "track.pan".into()),
            ("reorder", |v| {
                v.push("track.pan".into());
                v.swap(0, 1);
            }),
        ];
        let mut missed = Vec::new();
        for (name, f) in changes {
            let (mut p, owner, saved, mut h) = saved_project();
            let before = file::to_string(&p);
            assert!(tick(&p, &saved, &mut h), "{name}: as saved");
            f(p.arrangement.automation.shown.get_mut(&owner).unwrap());
            assert_ne!(file::to_string(&p), before, "{name}: the file changes");
            if tick(&p, &saved, &mut h) {
                missed.push(name);
            }
            assert_eq!(h.steps(), (0, 0), "{name}: no undo step");
            // Put back: the same file, so nothing is unsaved.
            p.arrangement.automation.shown.insert(owner, vec!["track.gain".into()]);
            assert_eq!(file::to_string(&p), before);
            assert!(tick(&p, &saved, &mut h), "{name}: put back, as saved again");
        }
        assert!(missed.is_empty(), "changes the file but isn't an unsaved change: {missed:?}");
    }

    /// A track's empty lane list isn't written, so it isn't a difference.
    #[test]
    fn an_empty_lane_list_is_not_an_unsaved_change() {
        let (mut p, _, saved, mut h) = saved_project();
        let before = file::to_string(&p);
        let other = AutoOwner::Track(p.arrangement.lanes[1].id);
        p.arrangement.automation.shown.insert(other, Vec::new());
        assert_eq!(file::to_string(&p), before);
        assert!(tick(&p, &saved, &mut h));
    }

    /// The model as the app drives it: Automation Mode and the lane commands
    /// act on the arrangement, every step ends with the tick's commit, and
    /// Save writes the file's text.
    struct App {
        p: Project,
        saved: Saved,
        h: History,
        /// The file as last saved.
        disk: String,
    }

    impl App {
        /// A new project's four studio tracks, saved; with `lane`, the first
        /// one's volume lane was shown and saved.
        fn new(lane: bool) -> Self {
            let mut p = Project::new_empty();
            p.arrangement = Arrangement::new_project();
            if lane {
                let owner = AutoOwner::Track(p.arrangement.lanes[0].id);
                p.arrangement.automation.shown.insert(owner, vec!["track.gain".into()]);
            }
            let saved = Saved::of(&p.arrangement, doc(&p), extras(&p));
            let h = History::new(doc(&p));
            let disk = file::to_string(&p);
            Self { p, saved, h, disk }
        }

        fn a(&mut self) -> &mut Arrangement {
            &mut self.p.arrangement
        }

        fn on(&mut self) {
            self.a().set_auto_mode(true);
            self.unsaved();
        }

        fn off(&mut self) {
            self.a().set_auto_mode(false);
            self.unsaved();
        }

        /// + on track 0's last lane header.
        fn show(&mut self) {
            self.a().auto_lane_add(0);
            self.unsaved();
        }

        /// − on track 0's lane `k`.
        fn hide(&mut self, k: usize) {
            self.a().auto_lane_remove(0, k);
            self.unsaved();
        }

        /// Parameter `id` in the chooser of track 0's lane `k`.
        fn choose(&mut self, k: usize, id: &str) {
            let owner = AutoOwner::Track(self.a().lanes[0].id);
            let reg = crate::automation::registry_for(&self.a().lanes, owner).unwrap();
            let n = reg.iter().position(|p| p.id == id).unwrap();
            self.a().auto_lane_choose(0, k, n);
            self.unsaved();
        }

        /// A breakpoint on track 0's parameter `id`.
        fn automate(&mut self, id: &str) {
            let owner = AutoOwner::Track(self.a().lanes[0].id);
            self.a().automation.edit(&(owner, id.to_string())).add(0, 1.0);
            self.unsaved();
        }

        /// Show Automated Parameters Only on track 0.
        fn automated_only(&mut self) {
            let owner = AutoOwner::Track(self.a().lanes[0].id);
            let ids = self.a().automation.automated(owner);
            self.a().auto_lanes_only(0, ids);
            self.unsaved();
        }

        fn delete_track(&mut self, i: usize) {
            assert!(self.a().delete_track(i));
            self.unsaved();
        }

        fn undo(&mut self) {
            let d = self.h.undo(doc(&self.p)).expect("an undo step");
            d.apply_to(self.a());
        }

        fn save(&mut self) {
            self.h.commit(doc(&self.p));
            self.disk = file::to_string(&self.p);
            self.saved = Saved::of(&self.p.arrangement, doc(&self.p), extras(&self.p));
        }

        /// Opens the file as last saved (a new session).
        fn reopen(&mut self) {
            self.p = file::from_str(&self.disk).unwrap();
            self.h = History::new(doc(&self.p));
            self.saved = Saved::of(&self.p.arrangement, doc(&self.p), extras(&self.p));
        }

        /// The unsaved mark after a tick.
        fn unsaved(&mut self) -> bool {
            !tick(&self.p, &self.saved, &mut self.h)
        }

        /// Whether Save would write other text than the file has.
        fn file_differs(&self) -> bool {
            file::to_string(&self.p) != self.disk
        }
    }

    /// What, whether the file had a lane before, the steps, then (unsaved,
    /// Save would change the file, the lanes track 0 shows now).
    type Row = (&'static str, bool, fn(&mut App), (bool, bool, &'static [&'static str]));

    /// Runs the rows; prints what marks the project unsaved as a table
    /// (`--nocapture`).
    fn check(rows: &[Row]) {
        println!("| Steps | Lane in the file | Unsaved | Save changes the file | Track 1 shows |\n|---|---|---|---|---|");
        let yes = |b: bool| if b { "yes" } else { "no" };
        let mut wrong = Vec::new();
        for (name, lane, steps, want) in rows {
            let mut m = App::new(*lane);
            steps(&mut m);
            let (unsaved, differs, shows) = (m.unsaved(), m.file_differs(), m.p.arrangement.auto_lanes(0));
            println!("| {name} | {} | {} | {} | {} |", yes(*lane), yes(unsaved), yes(differs), shows.join(", "));
            if (unsaved, differs) != (want.0, want.1) || shows != want.2 {
                wrong.push(format!("{name}: unsaved {unsaved}, file differs {differs}, shows {shows:?}; expected {want:?}"));
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    /// Turning Automation Mode on or off is a view change (the owner's
    /// decision, 2026-11-29): a track that showed no lane still gets its first
    /// one, but the project stays clean and the file stays as it was.
    #[test]
    fn automation_mode_is_not_an_unsaved_change() {
        check(&[
            ("on", false, |m| m.on(), (false, false, &["track.gain"])),
            ("on", true, |m| m.on(), (false, false, &["track.gain"])),
            ("on, off", false, |m| { m.on(); m.off() }, (false, false, &[])),
            ("on, off, on", false, |m| { m.on(); m.off(); m.on() }, (false, false, &["track.gain"])),
            ("on, off, on", true, |m| { m.on(); m.off(); m.on() }, (false, false, &["track.gain"])),
            ("on, save", false, |m| { m.on(); m.save() }, (false, false, &["track.gain"])),
            ("on, save, off", false, |m| { m.on(); m.save(); m.off() }, (false, false, &[])),
            ("on, save, reopen", false, |m| { m.on(); m.save(); m.reopen() }, (false, false, &[])),
            ("on, save, reopen, on", false, |m| { m.on(); m.save(); m.reopen(); m.on() }, (false, false, &["track.gain"])),
            ("on, Delete Track 4, undo", false, |m| { m.on(); m.delete_track(3); m.undo() }, (false, false, &["track.gain"])),
            ("on, Delete Track 1, undo, off, on", false, |m| { m.on(); m.delete_track(0); m.undo(); m.off(); m.on() }, (false, false, &["track.gain"])),
        ]);
    }

    /// Saving after the toggle writes what was there before it, byte for byte.
    #[test]
    fn a_save_after_the_toggle_writes_no_default_lanes() {
        for lane in [false, true] {
            let mut m = App::new(lane);
            let before = m.disk.clone();
            m.on();
            m.save();
            assert_eq!(m.disk, before, "lane in the file: {lane}");
        }
    }

    /// An explicit lane command marks the project unsaved, on a lane the file
    /// has and on one the mode added. Hiding the latter leaves the file's text
    /// as it is (a track with no lane isn't written).
    #[test]
    fn a_lane_command_in_automation_mode_is_an_unsaved_change() {
        check(&[
            ("on, show", false, |m| { m.on(); m.show() }, (true, true, &["track.gain", "track.pan"])),
            ("on, show", true, |m| { m.on(); m.show() }, (true, true, &["track.gain", "track.pan"])),
            ("on, replace", false, |m| { m.on(); m.choose(0, "track.pan") }, (true, true, &["track.pan"])),
            ("on, replace", true, |m| { m.on(); m.choose(0, "track.pan") }, (true, true, &["track.pan"])),
            ("on, choose what it shows already", false, |m| { m.on(); m.choose(0, "track.gain") }, (false, false, &["track.gain"])),
            ("on, show, save, reorder", false, |m| { m.on(); m.show(); m.save(); m.choose(0, "track.pan") }, (true, true, &["track.pan", "track.gain"])),
            ("on, show, save, off, on", false, |m| { m.on(); m.show(); m.save(); m.off(); m.on() }, (false, false, &["track.gain", "track.pan"])),
            ("on, show, save, reopen, on", false, |m| { m.on(); m.show(); m.save(); m.reopen(); m.on() }, (false, false, &["track.gain", "track.pan"])),
            ("on, automated only", false, |m| { m.automate("track.pan"); m.save(); m.on(); m.automated_only() }, (false, false, &["track.pan"])),
            ("on, automate pan, automated only", false, |m| { m.on(); m.automate("track.pan"); m.automated_only() }, (true, true, &["track.pan"])),
            ("on, hide", true, |m| { m.on(); m.hide(0) }, (true, true, &[])),
            ("on, hide", false, |m| { m.on(); m.hide(0) }, (true, false, &[])),
            ("on, hide, off", false, |m| { m.on(); m.hide(0); m.off() }, (true, false, &[])),
            ("on, hide, off, on", false, |m| { m.on(); m.hide(0); m.off(); m.on() }, (true, false, &["track.gain"])),
            ("on, hide, save", false, |m| { m.on(); m.hide(0); m.save() }, (false, false, &[])),
            ("on, hide, save, off, on", false, |m| { m.on(); m.hide(0); m.save(); m.off(); m.on() }, (false, false, &["track.gain"])),
            ("on, hide, save, off, on, hide", false, |m| { m.on(); m.hide(0); m.save(); m.off(); m.on(); m.hide(0) }, (true, false, &[])),
            ("on, Delete Track 1", false, |m| { m.on(); m.delete_track(0) }, (true, true, &["track.gain"])),
            // Shown lanes aren't undoable: undo doesn't bring the deleted
            // track's back, and the file would lose them.
            ("on, Delete Track 1, undo", true, |m| { m.on(); m.delete_track(0); m.undo() }, (true, true, &[])),
            ("on, add a breakpoint", false, |m| { m.on(); m.automate("track.gain") }, (true, true, &["track.gain"])),
        ]);
    }

    /// Snap to Grid is a view setting: on or off, the project stays as saved,
    /// the file keeps its text, and undo has no step for it. (A guard.)
    #[test]
    fn snap_to_grid_is_not_an_unsaved_change() {
        for lane in [false, true] {
            let mut m = App::new(lane);
            m.on();
            for on in [false, true] {
                m.a().grid_opts.snap = on;
                assert_eq!((m.unsaved(), m.file_differs(), m.h.steps()), (false, false, (0, 0)), "snap {on}");
                let before = m.disk.clone();
                m.save();
                assert_eq!(m.disk, before, "snap {on}");
            }
            // An undo of an edit leaves the setting alone.
            m.automate("track.gain");
            m.a().grid_opts.snap = false;
            m.undo();
            assert!(!m.a().grid_opts.snap, "undo put the grid back on");
            assert!(!m.unsaved(), "undone: as saved");
        }
    }

    /// The file's lanes that the track can't show now (it was locked since)
    /// stay in the file through the toggle.
    #[test]
    fn automation_mode_keeps_lanes_a_locked_track_cannot_show() {
        let (mut p, owner, saved, mut h) = saved_project();
        assert!(p.arrangement.lanes[0].channel.is_some(), "a locked track has no volume lane");
        let before = file::to_string(&p);
        p.arrangement.set_auto_mode(true);
        assert_eq!(p.arrangement.auto_lanes(0).len(), 1, "its first channel control is shown");
        assert_eq!(p.arrangement.automation.shown[&owner], ["track.gain"]);
        assert_eq!(file::to_string(&p), before);
        assert!(tick(&p, &saved, &mut h));
    }
}
