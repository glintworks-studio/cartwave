//! SN6 (Studio | NES spec §5): reopening changes nothing and says what was
//! kept. Save → reopen → save is byte-identical for a project with a chord on
//! a part with a voice, a wide sound and a part with no voice; the marks are
//! as before saving; the status message is the spec's.
//!
//! The kept original (SN5) isn't built yet: it isn't in the project here.

use chip::voice::VoiceKind;

use crate::checker::adapter::check_project;
use crate::file::{self, Project};
use crate::notes;
use crate::reopen::{message, opened, Kept};
use crate::state::{Arrangement, Target};

/// Adds a clip on `lane` with `notes` as (start, len, pitch), written as the
/// piano roll writes them (overlaps kept). Returns the clip's id.
fn clip(a: &mut Arrangement, lane: usize, at: u32, ns: &[(u32, u32, u8)]) -> u32 {
    let id = a.add_clip(lane, at, 1920);
    let _rule = notes::rule_scope(true);
    let c = a.clip_mut(id).unwrap();
    let mut next = c.next_note_id;
    for &(start, len, pitch) in ns {
        notes::add(&mut c.notes, &mut next, start, len, pitch);
    }
    c.next_note_id = next;
    id
}

/// The legacy eight parts on their voices under `target`, with the target's
/// own filter (as File ▸ New sets them); an NES project has no VRC6 parts.
fn project(target: Target) -> Project {
    let mut p = Project::new_legacy();
    p.target = target;
    p.filter = crate::tracks::default_filter(target);
    if !target.vrc6() {
        for i in (5..p.arrangement.lanes.len()).rev() {
            assert!(p.arrangement.delete_track(i));
        }
    }
    p
}

/// A project under `target` with: a three-note chord on the first pulse
/// part (it has a voice), a melody with a wide sound (unison 3, detune) on
/// the second, and a third pulse part, which finds no free voice.
fn marked_project(target: Target) -> Project {
    let mut p = project(target);
    let a = &mut p.arrangement;
    assert!(a.lanes[0].locked() && a.lanes[1].locked(), "the first two parts have a voice");
    clip(a, 0, 0, &[(0, 480, 60), (0, 480, 64), (0, 480, 67), (480, 480, 72)]);
    clip(a, 1, 0, &[(0, 240, 72), (240, 240, 74), (480, 480, 76)]);
    a.lanes[1].unison.voices = 3;
    a.lanes[1].unison.detune = 12;
    let color = a.lanes[0].color;
    let extra = a.insert_track(a.lanes.len(), VoiceKind::Pulse, color);
    assert_eq!(a.lanes[extra].channel, None, "the extra pulse part has no voice");
    clip(a, extra, 0, &[(0, 960, 55), (960, 960, 57)]);
    // A fixed part keeps its original (SN5): a chord on the triangle, fitted.
    let fixed = clip(a, 2, 1920, &[(0, 480, 48), (0, 480, 52)]);
    let plan: Vec<_> = crate::checker::panel::fit_plan(&check_project(a, target, 0.0, false), None).into_iter().filter(|x| x.1 == fixed).collect();
    assert!(crate::parts::apply_fit_keeping(a, &plan) > 0 && a.lanes[2].original.is_some(), "the triangle keeps its original");
    p
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("cartwave-sn6-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn save_reopen_save_is_byte_identical_and_the_marks_are_as_before() {
    for target in [Target::Nes2A03, Target::FamicomVrc6] {
        let p = marked_project(target);
        let first = scratch(&format!("{target:?}-1.cartwave"));
        let second = scratch(&format!("{target:?}-2.cartwave"));
        file::save(&p, &first).expect("saves");
        let q = file::load(&first).expect("reopens");
        assert!(q.load_report.is_empty(), "{target:?}: loading changed something: {:?}", q.load_report);
        file::save(&q, &second).expect("saves again");
        let (a, b) = (std::fs::read(&first).unwrap(), std::fs::read(&second).unwrap());
        assert!(a == b, "{target:?}: save → reopen → save differs ({} vs {} bytes)", a.len(), b.len());

        let filter = |p: &Project| p.filter != engine::FilterMode::Off;
        let before = check_project(&p.arrangement, p.target, p.master_db, filter(&p));
        let after = check_project(&q.arrangement, q.target, q.master_db, filter(&q));
        assert!(before.report.marks().next().is_some(), "{target:?}: the project is marked");
        assert_eq!(after, before, "{target:?}: the marks after reopening are the ones before saving");
        let _ = std::fs::remove_file(&first);
        let _ = std::fs::remove_file(&second);
    }
}

#[test]
fn the_reopened_project_counts_one_chord_one_wide_sound_and_one_part_left_out() {
    for target in [Target::Nes2A03, Target::FamicomVrc6] {
        let q = file::from_str(&file::to_string(&marked_project(target))).expect("reopens");
        assert_eq!(Kept::of_project(&q), Kept { chords: 1, hits: 0, wide: 1, left_out: 1, other: 0 }, "{target:?}");
        assert_eq!(
            opened("My song.cartwave", &q),
            "Opened My song.cartwave. Nothing was changed: 1 chord the NES plays as one note, \
             1 wide sound the NES plays as one voice and 1 part the NES leaves out are kept and marked."
        );
    }
}

/// The spec's own sentence (§5), for a song whose only mark is one chord.
#[test]
fn one_chord_is_the_specs_sentence() {
    let mut p = project(Target::Nes2A03);
    clip(&mut p.arrangement, 0, 0, &[(0, 480, 60), (0, 480, 64), (0, 480, 67)]);
    let q = file::from_str(&file::to_string(&p)).expect("reopens");
    assert_eq!(opened("My song.cartwave", &q), "Opened My song.cartwave. Nothing was changed: 1 chord the NES plays as one note is kept and marked.");
}

/// Each group of notes sounding together is one chord, however many notes
/// it has; notes one after another are no chord.
#[test]
fn chords_are_counted_as_groups_not_notes() {
    let mut p = project(Target::Nes2A03);
    clip(&mut p.arrangement, 0, 0, &[(0, 480, 60), (0, 480, 64), (0, 480, 67), (480, 240, 60), (960, 480, 62), (960, 480, 65)]);
    clip(&mut p.arrangement, 2, 0, &[(0, 480, 40), (240, 480, 43)]);
    assert_eq!(Kept::of_project(&p).chords, 3, "two chords on Pulse 1, one overlap on the triangle");
    assert!(opened("a.cartwave", &p).contains("3 chords the NES plays as one note are kept and marked."), "{}", opened("a.cartwave", &p));
}

/// Nothing marked: today's message. A Just music project (no console) has
/// no NES side, so its chords are never marked or mentioned.
#[test]
fn nothing_marked_says_only_opened() {
    let mut clean = project(Target::Nes2A03);
    clip(&mut clean.arrangement, 0, 0, &[(0, 480, 60), (480, 480, 64)]);
    assert!(Kept::of_project(&clean).is_empty());
    assert_eq!(opened("song.cartwave", &clean), "Opened song.cartwave");

    let mut music = marked_project(Target::Nes2A03);
    music.target = Target::None;
    music.filter = crate::tracks::default_filter(Target::None);
    assert!(Kept::of_project(&music).is_empty(), "no console, no marks");
    assert_eq!(opened("song.cartwave", &music), "Opened song.cartwave");
}

#[test]
fn the_message_reads_as_a_sentence() {
    let k = |chords, wide, left_out, other| Kept { chords, hits: 0, wide, left_out, other };
    assert_eq!(message("s", &k(0, 0, 0, 0)), "Opened s");
    assert_eq!(message("s", &k(2, 0, 0, 0)), "Opened s. Nothing was changed: 2 chords the NES plays as one note are kept and marked.");
    assert_eq!(message("s", &k(0, 1, 0, 0)), "Opened s. Nothing was changed: 1 wide sound the NES plays as one voice is kept and marked.");
    assert_eq!(message("s", &k(0, 0, 2, 0)), "Opened s. Nothing was changed: 2 parts the NES leaves out are kept and marked.");
    assert_eq!(message("s", &k(0, 0, 0, 1)), "Opened s. Nothing was changed: 1 thing that sounds different on the NES is kept and marked.");
    assert_eq!(
        message("s", &k(1, 0, 0, 2)),
        "Opened s. Nothing was changed: 1 chord the NES plays as one note and 2 other things that sound different on the NES are kept and marked."
    );
}
