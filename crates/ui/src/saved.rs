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
}

impl Saved {
    /// `doc` and `extras` (both of `a`, as it is now) are what is saved.
    pub(crate) fn of(a: &Arrangement, doc: Doc, extras: Extras) -> Self {
        Self { doc, extras, shown: a.automation.shown.clone() }
    }

    /// The project is as saved: `current` is the last committed document, `a`
    /// the live arrangement. Asked every tick: the shown lanes are compared in
    /// place, not copied.
    pub(crate) fn matches(&self, a: &Arrangement, current: &Doc, extras: &Extras) -> bool {
        current.same_as(&self.doc) && *extras == self.extras && same_shown(&self.shown, &a.automation.shown)
    }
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
            chip: p.chip,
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
        let song = SongState { chip: p.chip, loop_start: p.loop_start_ticks, loop_end: p.loop_end_ticks, loop_on: p.loop_on };
        Doc::of(&p.arrangement, p.bpm, p.arrangement.console_params()).with_song(song)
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
}
