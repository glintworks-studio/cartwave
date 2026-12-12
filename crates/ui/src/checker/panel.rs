//! The checker's report panel, as a model (T58, phase A spec §3): one row
//! per finding (rule id, where, the message), the jump to its place and the
//! Fit where the spec defines one. The view (`views/report.rs`) and the app
//! (`AppEvent::Report*`) only draw and call these.

use super::adapter::{track_of, Checked};
use super::{Fit, Place, Severity};
use crate::ids::{Chan, TrackIx};
use crate::state::Arrangement;

/// One line of the panel.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Index into `Report::findings`.
    pub index: usize,
    pub rule: &'static str,
    pub mark: bool,
    pub place: String,
    pub message: String,
    /// There is somewhere to go (a track, note, device or strip).
    pub can_jump: bool,
    /// The spec's Fit applies to this row's note.
    pub fit: Option<Fit>,
}

/// Where a finding is, in words ("Pulse 1 · bar 3 beat 2 · note C4").
pub fn where_text(a: &Arrangement, c: &Checked, place: Place) -> String {
    let name = |i: usize| a.lanes.get(i).map_or_else(|| format!("track {}", i + 1), |l| format!("\"{}\"", l.name));
    match place {
        Place::Project => "Project".into(),
        Place::Main => "Main track".into(),
        Place::Sample(i) => format!("Sample {}", i + 1),
        Place::Track(i) => format!("Track {}", name(i)),
        Place::Strip(i) => format!("Mixer strip of {}", name(i)),
        // DC8: `device` is the position in the track's chain (adapter).
        Place::Device { track, device } => match a.lanes.get(track).and_then(|l| l.devices.iter().nth(device)) {
            Some(d) => format!("{} on {}", d.kind.name(), name(track)),
            None => format!("Device {} of {}", device + 1, name(track)),
        },
        Place::Note { track, note } => match c.notes.get(track).and_then(|v| v.get(note)).and_then(|(clip, nid)| a.clip(*clip).map(|cl| (cl, *nid))) {
            Some((cl, nid)) => {
                let n = cl.notes.iter().find(|n| n.id == nid);
                let at = cl.start_ticks + n.map_or(0, |n| n.start);
                // The meter map's bar and beat (batch 5 spec §2.8).
                let crate::state::meter::Place { bar, beat, .. } = a.meter.place(at as i64);
                format!("{} · bar {bar} beat {beat} · note {}", name(track), n.map_or(String::new(), |n| crate::notes::note_name(n.pitch)))
            }
            None => format!("A note of {}", name(track)),
        },
    }
}

/// The panel's rows: the marks first (in report order), then the info lines.
pub fn rows(a: &Arrangement, c: &Checked) -> Vec<Row> {
    let mut v: Vec<Row> = Vec::new();
    for sev in [Severity::Mark, Severity::Info] {
        for (index, f) in c.report.findings.iter().enumerate().filter(|(_, f)| f.severity == sev) {
            let fit = match f.place {
                Place::Note { .. } => f.fit,
                _ => None,
            };
            v.push(Row {
                index,
                rule: f.rule.id(),
                mark: sev == Severity::Mark,
                place: where_text(a, c, f.place),
                message: f.message.clone(),
                can_jump: track_of(f.place).is_some(),
                fit,
            });
        }
    }
    v
}

/// What a jump selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jump {
    pub lane: usize,
    /// The clip (and its note) to open in the piano roll.
    pub note: Option<(u32, u32)>,
    /// Show the device panel (a device or a studio control) rather than a clip.
    pub device: bool,
    /// The marked device's position in the track's chain (DC8), when the
    /// finding is on one: the chain view shows that device.
    pub at: Option<usize>,
    /// The mixer strip.
    pub strip: bool,
}

/// Where finding `index` is, or `None` (the project, Main, a sample).
pub fn jump_of(c: &Checked, index: usize) -> Option<Jump> {
    let f = c.report.findings.get(index)?;
    let lane = track_of(f.place)?;
    let note = match f.place {
        Place::Note { track, note } => c.notes.get(track).and_then(|v| v.get(note)).copied(),
        _ => None,
    };
    let at = match f.place {
        Place::Device { device, .. } => Some(device),
        _ => None,
    };
    Some(Jump { lane, note, device: matches!(f.place, Place::Device { .. }) || f.rule == super::Rule::K06, at, strip: matches!(f.place, Place::Strip(_)) })
}

/// The notes a Fit would change: (fit, clip id, note id) of finding `index`,
/// or of every finding with a fit when `index` is `None`.
pub fn fit_plan(c: &Checked, index: Option<usize>) -> Vec<(Fit, u32, u32)> {
    let mut out = Vec::new();
    for (i, f) in c.report.findings.iter().enumerate() {
        if index.is_some_and(|x| x != i) || f.severity != Severity::Mark {
            continue;
        }
        if let (Place::Note { track, note }, Some(fit)) = (f.place, f.fit) {
            if let Some(&(clip, nid)) = c.notes.get(track).and_then(|v| v.get(note)) {
                out.push((fit, clip, nid));
            }
        }
    }
    out
}

/// Applies a plan (spec §3: N-01 the last note wins, N-02 by octaves, N-08
/// remove). Returns how many notes it was applied to.
pub fn apply_fit(a: &mut Arrangement, plan: &[(Fit, u32, u32)]) -> usize {
    let mut clips: Vec<u32> = plan.iter().map(|p| p.1).collect();
    clips.sort_unstable();
    clips.dedup();
    let mut done = 0;
    for id in clips {
        let chan = a.clip(id).and_then(|c| a.channel_of(TrackIx(c.lane))).unwrap_or(Chan(0));
        let Some(c) = a.clip_mut(id) else { continue };
        let mut next = c.next_note_id;
        let mine = || plan.iter().filter(|p| p.1 == id);
        for (fit, _, nid) in mine() {
            match fit {
                Fit::FoldOctaves => {
                    if let Some(n) = c.notes.iter_mut().find(|n| n.id == *nid) {
                        n.pitch = crate::track_ui::fold_into_range(chan, n.pitch);
                    }
                }
                Fit::RemoveNote => c.notes.retain(|n| n.id != *nid),
                Fit::LastNoteWins => {}
            }
            done += 1;
        }
        // N-01 is the only Fit that resolves overlaps (a folded note that
        // lands on another is a new N-01 mark of its own).
        if mine().any(|p| p.0 == Fit::LastNoteWins) {
            crate::notes::resolve_mono(&mut c.notes, &[], &mut next);
        }
        c.next_note_id = next;
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checker::adapter::check_project;
    use crate::checker::Rule;
    use crate::state::Target;

    fn note(id: u32, start: u32, len: u32, pitch: u8) -> crate::notes::Note {
        crate::notes::Note { id, start, len, pitch, volume: None, fx: Default::default() }
    }

    /// Pulse 1 (track 0) with a chord, a note below the channel's range, and
    /// a fader moved off 0 dB on Pulse 2 (K-08): one project, three kinds of place.
    fn project() -> (Arrangement, u32) {
        let mut a = Arrangement::empty();
        let id = a.add_clip(0, 960, 1920);
        let c = a.clip_mut(id).unwrap();
        c.notes = vec![note(1, 0, 480, 60), note(2, 0, 480, 64), note(3, 960, 240, 20)];
        c.next_note_id = 4;
        a.lanes[1].vol_db = -6.0;
        (a, id)
    }

    #[test]
    fn every_mark_is_a_row_with_its_rule_where_and_a_jump() {
        let (a, clip) = project();
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        let list = rows(&a, &k);
        let marks: Vec<&Row> = list.iter().filter(|r| r.mark).collect();
        let rules: Vec<&str> = marks.iter().map(|r| r.rule).collect();
        for want in ["N-01", "N-02", "K-08"] {
            assert!(rules.contains(&want), "{want} in {rules:?}");
        }
        assert_eq!(marks.len(), k.report.marks().count(), "no mark is left out");
        // Marks come before Info.
        let first_info = list.iter().position(|r| !r.mark).unwrap_or(list.len());
        assert!(list[..first_info].iter().all(|r| r.mark) && list[first_info..].iter().all(|r| !r.mark));
        // The note's place says track, bar and beat, and its jump opens the clip at the note.
        let chord = marks.iter().find(|r| r.rule == "N-01").unwrap();
        assert!(chord.place.contains("bar 1 beat 2"), "{}", chord.place);
        assert!(chord.can_jump);
        let j = jump_of(&k, chord.index).unwrap();
        assert_eq!((j.lane, j.note.map(|n| n.0)), (0, Some(clip)));
        assert!(!j.strip && !j.device);
        // The strip's jump shows the mixer; the Fit is only on notes.
        let strip = marks.iter().find(|r| r.rule == "K-08").unwrap();
        assert!(strip.place.starts_with("Mixer strip"), "{}", strip.place);
        assert!(jump_of(&k, strip.index).unwrap().strip);
        assert!(strip.fit.is_none() && chord.fit.is_some());
    }

    #[test]
    fn project_level_findings_have_nowhere_to_go() {
        let (a, _) = project();
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        let info = k.report.findings.iter().position(|f| f.place == Place::Project).expect("a project-level line");
        assert_eq!(jump_of(&k, info), None);
        assert!(!rows(&a, &k).iter().find(|r| r.index == info).unwrap().can_jump);
    }

    /// Fit from the panel: N-01 cuts the earlier note at the later one's
    /// start (the last wins), N-02 moves the note by octaves into range; the
    /// marks are gone afterwards.
    #[test]
    fn fit_clears_the_marks_it_has_a_fit_for() {
        let (mut a, clip) = project();
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        let plan = fit_plan(&k, None);
        assert!(plan.iter().any(|p| p.0 == Fit::LastNoteWins) && plan.iter().any(|p| p.0 == Fit::FoldOctaves), "{plan:?}");
        assert!(apply_fit(&mut a, &plan) >= 2);
        let after = check_project(&a, Target::FamicomVrc6, 0.0, false);
        for r in [Rule::N01, Rule::N02] {
            assert_eq!(after.report.marks().filter(|f| f.rule == r).count(), 0, "{r:?} still marked: {:?}", after.report.marks().collect::<Vec<_>>());
        }
        // The fader mark has no Fit and stays.
        assert!(after.report.marks().any(|f| f.rule == Rule::K08));
        let c = a.clip(clip).unwrap();
        assert!(c.notes.iter().all(|n| n.pitch >= 33), "{:?}", c.notes);
    }

    /// One row's Fit touches only its note.
    #[test]
    fn fit_one_changes_only_that_finding() {
        let (a, _) = project();
        let k = check_project(&a, Target::FamicomVrc6, 0.0, false);
        let range = k.report.findings.iter().position(|f| f.rule == Rule::N02).unwrap();
        let plan = fit_plan(&k, Some(range));
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].0, Fit::FoldOctaves);
        let mut b = a.clone();
        apply_fit(&mut b, &plan);
        let after = check_project(&b, Target::FamicomVrc6, 0.0, false);
        assert!(after.report.marks().all(|f| f.rule != Rule::N02) && after.report.marks().any(|f| f.rule == Rule::N01));
    }

    /// N-08: the note with no sample goes.
    #[test]
    fn remove_note_removes_it() {
        let (mut a, clip) = project();
        assert_eq!(apply_fit(&mut a, &[(Fit::RemoveNote, clip, 2)]), 1);
        assert!(a.clip(clip).unwrap().notes.iter().all(|n| n.id != 2));
    }
}
