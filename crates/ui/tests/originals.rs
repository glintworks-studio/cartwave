//! SN5 (Studio | NES spec §0.5, §4; file format 13): every fix keeps the
//! original; roles, the side and the saved channel assignment. The v12 -> v13
//! migration is exact: a version 12 file saves as itself with only its
//! version number changed, and sounds the same.

use std::sync::Arc;

use ui::checker::adapter::check_project;
use ui::checker::panel::fit_plan;
use ui::checker::Fit;
use ui::file::{self, Project};
use ui::history::{Doc, History, SongState};
use ui::notes::Note;
use ui::parts::{self, Role, Side};
use ui::render;
use ui::state::{Arrangement, Target, TICKS_PER_BAR};

fn note(id: u32, start: u32, len: u32, pitch: u8) -> Note {
    Note { id, start, len, pitch, volume: None, fx: Default::default() }
}

fn songs() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs")
}

/// The legacy NES + VRC6 project with a 3-note chord on Pulse 1 in bar 3
/// (an N-01 mark with a Fit) and a single note on Pulse 2.
fn chord_song() -> (Project, u32, u32) {
    let mut p = Project::new_legacy();
    let a = &mut p.arrangement;
    let chord = a.add_clip(0, 2 * TICKS_PER_BAR, TICKS_PER_BAR);
    let c = a.clip_mut(chord).unwrap();
    c.notes = vec![note(1, 0, 480, 60), note(2, 0, 480, 64), note(3, 0, 480, 67), note(4, 960, 240, 72)];
    c.next_note_id = 5;
    let single = a.add_clip(1, 0, TICKS_PER_BAR);
    let c = a.clip_mut(single).unwrap();
    c.notes = vec![note(1, 0, 480, 62)];
    c.next_note_id = 2;
    (p, chord, single)
}

fn n01(a: &Arrangement) -> usize {
    check_project(a, Target::FamicomVrc6, 0.0, false).report.marks().filter(|f| f.rule.id() == "N-01").count()
}

/// The report panel's Fit for every finding, keeping the originals.
fn fix_all(a: &mut Arrangement) -> usize {
    let plan = fit_plan(&check_project(a, Target::FamicomVrc6, 0.0, false), None);
    parts::apply_fit_keeping(a, &plan)
}

fn notes_of(a: &Arrangement, id: u32) -> Vec<Note> {
    a.clip(id).unwrap().notes.clone()
}

// ───────────────────────────── The migration ─────────────────────────────

/// Every version 12 file of the corpus (docs/songs/v12) opens with nothing to
/// report and saves as the same bytes with only `"version": 12` changed to
/// the current version; reopened, it renders and exports with the same hashes
/// and saves the same bytes again.
#[test]
fn version_12_files_save_as_version_13_with_only_the_version_changed() {
    assert_eq!(file::VERSION, 13);
    let mut n = 0;
    for e in std::fs::read_dir(songs().join("v12")).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|x| x != "cartwave") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        assert!(text.contains("\n  \"version\": 12,\n"), "{path:?} is a version 12 file");
        let p = file::from_str(&text).unwrap();
        assert!(p.load_report.is_empty(), "{path:?}: {:?}", p.load_report);
        assert_eq!(p.side, Side::Nes, "an older file opens on the NES side");
        assert!(p.arrangement.lanes.iter().all(|l| l.role.is_none() && l.original.is_none()));
        let v13 = file::to_string(&p);
        assert_eq!(v13, text.replacen("\n  \"version\": 12,\n", "\n  \"version\": 13,\n", 1), "{path:?}: only the version changes");
        let q = file::from_str(&v13).unwrap();
        assert_eq!(q.arrangement.lanes, p.arrangement.lanes, "{path:?}");
        let hashes = |p: &Project| (render::hash(&render::render(p, 4.0)), render::hash(&ui::export::render_channels(p).0));
        assert_eq!(hashes(&q), hashes(&p), "{path:?}: the same sound");
        assert_eq!(file::to_string(&q), v13, "{path:?}: saved again unchanged");
        n += 1;
    }
    assert_eq!(n, 8, "the version 12 corpus");
}

/// Version 13's fields are only in version 13 files: in an older file they
/// make it a damaged file; unknown values are refused.
#[test]
fn version_13_fields_are_refused_in_older_files_and_checked() {
    let v12 = std::fs::read_to_string(songs().join("v12/demo_band.cartwave")).unwrap().replace("\r\n", "\n");
    let v13 = file::to_string(&file::from_str(&v12).unwrap());
    let with_side = |t: &str, side: &str| t.replacen("\n  \"bpm\": ", &format!("\n  \"side\": \"{side}\",\n  \"bpm\": "), 1);
    let with_role = |t: &str, role: &str| t.replacen("\"channel\": \"2a03_p1\"", &format!("\"channel\": \"2a03_p1\",\n      \"role\": \"{role}\""), 1);
    // Accepted in version 13.
    assert_eq!(file::from_str(&with_side(&v13, "studio")).unwrap().side, Side::Studio);
    assert_eq!(file::from_str(&with_role(&v13, "bass")).unwrap().arrangement.lanes[0].role, Some(Role::Bass));
    // Refused in version 12, or with an unknown value.
    for (i, bad) in [with_side(&v12, "studio"), with_role(&v12, "bass"), with_side(&v13, "loud"), with_role(&v13, "drummer")].iter().enumerate() {
        assert!(file::from_str(bad).is_err(), "case {i} is refused");
    }
}

/// d-2026-12-06c-4: the channel assignment is read as saved, never worked
/// out again. Two pulse parts saved the "wrong" way round (the melody on
/// Pulse 2) open on the same channels and save the same bytes.
#[test]
fn the_channel_assignment_is_kept_as_saved() {
    let mut p = Project::new_legacy();
    let a = &mut p.arrangement;
    a.lanes[0].channel = Some(1);
    a.lanes[1].channel = Some(0);
    a.lanes[0].role = Some(Role::Melody);
    a.lanes[1].role = Some(Role::Harmony);
    let text = file::to_string(&p);
    let q = file::from_str(&text).unwrap();
    assert_eq!((q.arrangement.lanes[0].channel, q.arrangement.lanes[1].channel), (Some(1), Some(0)));
    assert_eq!((q.arrangement.lanes[0].role, q.arrangement.lanes[1].role), (Some(Role::Melody), Some(Role::Harmony)));
    assert_eq!(file::to_string(&q), text);
}

// ───────────────────────────── Kept originals ─────────────────────────────

/// The Fit keeps the part's notes as written, once per part, and tags the
/// fixed clip; the other part is untouched.
#[test]
fn a_fix_keeps_the_original_once_per_part() {
    let (mut p, chord, single) = chord_song();
    let a = &mut p.arrangement;
    let written = notes_of(a, chord);
    assert!(n01(a) > 0);
    assert!(fix_all(a) > 0);
    assert_eq!(n01(a), 0, "the Fit clears the mark");
    assert_ne!(notes_of(a, chord), written);
    let o = a.lanes[0].original.clone().expect("Pulse 1 keeps its original");
    assert_eq!(o.0.clips.len(), 1);
    assert_eq!((o.0.clips[0].clip, &o.0.clips[0].notes), (chord, &written));
    assert_eq!(o.0.fixed[0].fit, Fit::LastNoteWins);
    assert_eq!(o.0.fixed[0].bar, 3);
    assert!(o.0.fixed_line().starts_with("Fixed: ") && o.0.fixed_line().contains("(bar 3)"), "{}", o.0.fixed_line());
    assert!(parts::is_fixed_clip(a, chord) && !parts::is_fixed_clip(a, single));
    assert!(a.lanes[1].original.is_none(), "an unfixed part keeps nothing");

    // A second fix keeps the first original, the one you wrote.
    let c = a.clip_mut(chord).unwrap();
    c.notes.push(note(9, 1440, 240, 50));
    c.notes.push(note(10, 1440, 240, 55));
    c.next_note_id = 11;
    assert!(fix_all(a) > 0);
    let o2 = a.lanes[0].original.clone().unwrap();
    assert_eq!(o2.0.clips.len(), 1);
    assert_eq!(o2.0.clips[0].notes, written, "still the notes as first written");
    assert_eq!(o2.0.settings, o.0.settings);
}

/// Go back to my original: the notes and settings come back, the marks come
/// back, the original is freed. Forget: the fixed part stays.
#[test]
fn go_back_and_forget() {
    let (mut p, chord, _) = chord_song();
    let a = &mut p.arrangement;
    let written = notes_of(a, chord);
    let (vol, pan) = (a.lanes[0].vol_db, a.lanes[0].pan);
    fix_all(a);
    let fixed = notes_of(a, chord);
    // Settings changed after the fix come back too (the original keeps the
    // settings at the first fix).
    a.lanes[0].vol_db = -6.0;
    a.lanes[0].pan = 10;

    // Listening changes nothing.
    let heard = parts::with_original(a, 0).unwrap();
    assert_eq!(notes_of(&heard, chord), written);
    assert_eq!(notes_of(a, chord), fixed, "the song itself is unchanged");
    assert!(a.lanes[0].original.is_some());

    let mut b = a.clone();
    assert_eq!(parts::go_back(&mut b, 0), Some(1));
    assert_eq!(notes_of(&b, chord), written);
    assert_eq!((b.lanes[0].vol_db, b.lanes[0].pan), (vol, pan));
    assert!(b.lanes[0].original.is_none() && !parts::is_fixed_clip(&b, chord));
    assert!(n01(&b) > 0, "the marks come back");
    assert!(b.clip(chord).unwrap().next_note_id > b.clip(chord).unwrap().notes.iter().map(|n| n.id).max().unwrap());
    assert_eq!(parts::go_back(&mut b, 0), None, "nothing to go back to");

    let mut c = a.clone();
    assert!(parts::forget(&mut c, 0));
    assert_eq!(notes_of(&c, chord), fixed);
    assert!(c.lanes[0].original.is_none());
    assert!(!parts::forget(&mut c, 0));
}

/// A kept clip that was deleted since is skipped; the rest comes back.
#[test]
fn going_back_skips_a_deleted_clip() {
    let (mut p, chord, _) = chord_song();
    let a = &mut p.arrangement;
    fix_all(a);
    a.clips.retain(|c| c.id != chord);
    assert_eq!(parts::go_back(a, 0), Some(0));
    assert!(a.lanes[0].original.is_none());
}

/// Apply, Go back and Forget are each one undo step: undo brings the part
/// and its original back exactly.
#[test]
fn undo_covers_fix_go_back_and_forget() {
    let (mut p, chord, _) = chord_song();
    let a = &mut p.arrangement;
    let doc = |a: &Arrangement| Doc::of(a, 150.0, engine::Params::default()).with_song(SongState::default());
    let mut h = History::new(doc(a));
    let written = notes_of(a, chord);

    fix_all(a);
    assert!(h.commit(doc(a)));
    let fixed = (notes_of(a, chord), a.lanes[0].original.clone());

    let mut gone = a.clone();
    parts::go_back(&mut gone, 0);
    assert!(h.commit(doc(&gone)));
    h.undo(doc(&gone)).unwrap().apply_to(&mut gone);
    assert_eq!((notes_of(&gone, chord), gone.lanes[0].original.clone()), fixed, "undo Go back");

    let mut forgot = gone.clone();
    parts::forget(&mut forgot, 0);
    assert!(h.commit(doc(&forgot)));
    h.undo(doc(&forgot)).unwrap().apply_to(&mut forgot);
    assert_eq!((notes_of(&forgot, chord), forgot.lanes[0].original.clone()), fixed, "undo Forget");

    h.undo(doc(&forgot)).unwrap().apply_to(&mut forgot);
    assert_eq!(notes_of(&forgot, chord), written, "undo the fix");
    assert!(forgot.lanes[0].original.is_none());
}

/// The kept original, the roles and the side are saved and reloaded
/// exactly: save, reopen, save is byte-identical, and going back after a
/// reopen gives the notes as written.
#[test]
fn originals_roles_and_side_round_trip_exactly() {
    let (mut p, chord, _) = chord_song();
    p.side = Side::Studio;
    let a = &mut p.arrangement;
    a.lanes[0].role = Some(Role::Melody);
    a.lanes[2].role = Some(Role::Bass);
    a.lanes[0].pan = 0;
    let written = notes_of(a, chord);
    fix_all(a);
    // Settings changed after the fix: the saved original keeps the old ones.
    a.lanes[0].vol_db = -3.0;
    let text = file::to_string(&p);
    assert!(text.contains("\"original\": {") && text.contains("\"side\": \"studio\"") && text.contains("\"role\": \"melody\""), "{text}");
    let q = file::from_str(&text).unwrap();
    assert!(q.load_report.is_empty());
    assert_eq!(q.side, Side::Studio);
    assert_eq!(q.arrangement.lanes, p.arrangement.lanes, "roles and originals come back as saved");
    assert_eq!(file::to_string(&q), text, "save, reopen, save: byte-identical");
    let mut b = q.arrangement.clone();
    parts::go_back(&mut b, 0).unwrap();
    assert_eq!(notes_of(&b, chord), written);
    assert_eq!(b.lanes[0].vol_db, 0.0);
    // Forgotten, the file has no original again.
    let mut r = q.clone();
    parts::forget(&mut r.arrangement, 0);
    assert!(!file::to_string(&r).contains("\"original\""));
}

/// A hand-edited original is checked like the rest of the file.
#[test]
fn a_damaged_original_is_refused() {
    let (mut p, _, _) = chord_song();
    fix_all(&mut p.arrangement);
    let text = file::to_string(&p);
    let bad = [
        text.replacen("\"fit\": \"last_note_wins\"", "\"fit\": \"magic\"", 1),
        text.replacen("\"original\": {", "\"original\": {\n        \"extra\": 1,", 1),
    ];
    for (i, b) in bad.iter().enumerate() {
        assert_ne!(b, &text, "case {i} changed the text");
        assert!(file::from_str(b).is_err(), "case {i} is refused");
    }
}

/// The part menu's rows use the spec's words (§4).
#[test]
fn the_part_menu_says_the_specs_words() {
    let (mut p, _, _) = chord_song();
    fix_all(&mut p.arrangement);
    let o = p.arrangement.lanes[0].original.clone().unwrap();
    let items = parts::menu_items(0, &o.0.fixed_line());
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).filter(|l| !l.is_empty()).collect();
    assert_eq!(&labels[..3], &["Listen to my original", "Go back to my original", "Forget my original"]);
    assert!(labels[3].starts_with("Fixed: "), "{labels:?}");
    assert_eq!(parts::TAG, "Fixed · original kept");
    // Kept is compared by pointer first, by value otherwise.
    let copy = parts::Kept(Arc::new((*o.0).clone()));
    assert_eq!(copy, o);
}

/// Duplicate Track: the copy keeps its own original, on its own clips; going
/// back on the copy leaves the source as fixed.
#[test]
fn a_duplicated_part_keeps_its_own_original() {
    let (mut p, chord, _) = chord_song();
    let a = &mut p.arrangement;
    let written = notes_of(a, chord);
    fix_all(a);
    let fixed = notes_of(a, chord);
    let at = a.duplicate_track(0).unwrap();
    let copy = a.clips.iter().find(|c| c.lane == at && c.start_ticks == 2 * TICKS_PER_BAR).unwrap().id;
    assert!(parts::is_fixed_clip(a, copy) && parts::is_fixed_clip(a, chord));
    assert_eq!(parts::go_back(a, at), Some(1));
    assert_eq!((notes_of(a, copy), notes_of(a, chord)), (written, fixed));
    assert!(a.lanes[0].original.is_some());
}

// ──────────────── A part with no voice type (d-2026-12-07c-12) ────────────────

/// A "Just music" part has no voice type: saved with no `voice`, reloaded
/// as one, saved the same bytes again; Studio only (no channel, never
/// marked); a v12 file with a part missing its voice is damaged.
#[test]
fn a_part_with_no_voice_type_round_trips_and_is_studio_only() {
    let mut p = Project::new_legacy();
    let a = &mut p.arrangement;
    let i = a.insert_track(8, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x808080));
    a.lanes[i].voiceless = true;
    a.lanes[i].role = Some(Role::Part);
    // A chord and a note far below any range: marks on a voiced part, none here.
    let id = a.add_clip(i, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(1, 0, 480, 60), note(2, 0, 480, 64), note(3, 960, 240, 5)];
    c.next_note_id = 4;
    assert_eq!(a.lanes[i].voice_type(), None);
    let mut voiced = a.clone();
    voiced.lanes[i].voiceless = false;
    let on_it = |k: &ui::checker::adapter::Checked| k.report.findings.iter().filter(|f| ui::checker::adapter::track_of(f.place) == Some(i)).count();
    assert!(on_it(&check_project(&voiced, Target::FamicomVrc6, 0.0, false)) > 0, "setup: the same part with a voice has findings");
    let k = check_project(a, Target::FamicomVrc6, 0.0, false);
    assert!(k.report.findings.iter().all(|f| ui::checker::adapter::track_of(f.place) != Some(i)), "never marked");
    // No channel, ever.
    a.set_channel(i, 1);
    assert_eq!(a.lanes[i].channel, None);

    let text = file::to_string(&p);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(v["tracks"][i].get("voice").is_none() && v["tracks"][0]["voice"] == "pulse", "only the voiceless part has no voice");
    let q = file::from_str(&text).unwrap();
    assert_eq!(q.arrangement.lanes, p.arrangement.lanes);
    assert!(q.arrangement.lanes[i].voiceless && q.arrangement.lanes[i].channel.is_none());
    assert_eq!(file::to_string(&q), text, "save, reopen, save: byte-identical");

    // Refused: no voice in an older file, or no voice on a channel.
    let v12 = text.replacen("\n  \"version\": 13,\n", "\n  \"version\": 12,\n", 1);
    assert!(file::from_str(&v12).is_err());
    let mut w = v.clone();
    w["tracks"][i]["channel"] = "2a03_p2".into();
    w["tracks"][1].as_object_mut().unwrap().remove("channel");
    assert!(file::from_str(&serde_json::to_string(&w).unwrap()).is_err());

    // Choosing a voice gives it one.
    let mut b = q.arrangement.clone();
    assert!(b.set_voice(i, chip::voice::VoiceKind::Pulse));
    assert_eq!(b.lanes[i].voice_type(), Some(chip::voice::VoiceKind::Pulse));
}

/// Every part of every version 12 file has a voice type, and keeps it.
#[test]
fn version_12_parts_all_keep_their_voice() {
    for e in std::fs::read_dir(songs().join("v12")).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_some_and(|x| x == "cartwave") {
            let p = file::load(&path).unwrap();
            assert!(p.arrangement.lanes.iter().all(|l| l.voice_type().is_some()), "{path:?}");
        }
    }
}

// ──────────── Save As before overwriting an older file (d-2026-12-07c-13) ────────────

/// A file from an older format asks for Save As before its first save; a
/// file saved by this build (and a new project) doesn't. The question says
/// where the file came from and what saving would do.
#[test]
fn an_older_file_asks_for_save_as_and_a_current_one_does_not() {
    let dir = std::env::temp_dir().join(format!("cw-sn5-saveas-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let old = dir.join("old.cartwave");
    std::fs::copy(songs().join("v12/demo_band.cartwave"), &old).unwrap();
    let (p, v) = file::load_with_version(&old).unwrap();
    assert_eq!(v, 12);
    assert!(file::asks_save_as(v));
    let new = dir.join("new.cartwave");
    file::save(&p, &new).unwrap();
    let (_, v2) = file::load_with_version(&new).unwrap();
    assert_eq!(v2, file::VERSION);
    assert!(!file::asks_save_as(v2), "after Save As, Save saves normally");
    assert!(!file::asks_save_as(file::VERSION));
    for old_v in 1..file::VERSION {
        assert!(file::asks_save_as(old_v), "version {old_v}");
    }
    let q = file::older_format_question("My song");
    assert!(q.contains("\"My song\"") && q.contains("older version of Cartwave") && q.contains("open only in this version") && q.contains("Save As"), "{q}");
    assert_eq!(file::SAVE_AS_BUTTON, "Save As…");
    let _ = std::fs::remove_dir_all(&dir);
}
