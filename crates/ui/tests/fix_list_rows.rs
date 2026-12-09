//! SN4 (Studio | NES spec §4): the fix list's rows. One row per kind of thing
//! per part, §4's sentence for each rule, the defaults by role, Apply and
//! Apply all as one undo step each, a preview that never changes the song,
//! and no checker ID in any word.

use ui::checker::adapter::{check_project, Checked};
use ui::checker::{Finding, Place, Report, Rule, Severity};
use ui::fixes::{self, Choice, Kind, Row};
use ui::history::{Doc, History, SongState};
use ui::notes::Note;
use ui::parts::Role;
use ui::state::{Arrangement, Target, TICKS_PER_BAR};

const BPM: f32 = 150.0;
const T: Target = Target::FamicomVrc6;
// The legacy layout's tracks: Melody, Harmony, Bass (by role since PO1).
const P1: usize = 0;
const P2: usize = 1;
const TRI: usize = 2;

fn note(id: u32, start: u32, len: u32, pitch: u8) -> Note {
    Note { id, start, len, pitch, volume: None, fx: Default::default() }
}

/// A clip on `lane` at bar `bar` (from 0) with `notes`.
fn clip(a: &mut Arrangement, lane: usize, bar: u32, notes: Vec<Note>) -> u32 {
    let id = a.add_clip(lane, bar * TICKS_PER_BAR, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.next_note_id = notes.iter().map(|n| n.id + 1).max().unwrap_or(1);
    c.notes = notes;
    id
}

/// C, E, G together for a quarter bar.
fn triad(at: u32) -> Vec<Note> {
    vec![note(1, at, 480, 60), note(2, at, 480, 64), note(3, at, 480, 67)]
}

fn rows(a: &Arrangement) -> Vec<Row> {
    fixes::rows(a, &check_project(a, T, 0.0, false))
}

fn row(a: &Arrangement, lane: usize, kind: Kind) -> Row {
    let id = a.lanes[lane].id;
    rows(a).into_iter().find(|r| r.key == (id, kind)).unwrap_or_else(|| panic!("a {kind:?} row on track {lane}: {:?}", rows(a)))
}

fn pitches(a: &Arrangement, id: u32) -> Vec<(u32, u32, u8)> {
    a.clip(id).unwrap().notes.iter().map(|n| (n.start, n.len, n.pitch)).collect()
}

// ───────────────────────────── Rows ─────────────────────────────

/// Eight chords in one part are one row ("8 chords, bars 1 to 8"); a
/// too-low note and a fader on other parts are rows of their own.
#[test]
fn rows_are_grouped_by_kind_per_part() {
    let mut a = Arrangement::empty();
    for bar in 0..8 {
        clip(&mut a, P1, bar, triad(0));
    }
    clip(&mut a, TRI, 0, vec![note(1, 0, 480, 20)]);
    a.lanes[P2].vol_db = -6.0;
    let list = rows(&a);
    let kinds: Vec<Kind> = list.iter().map(|r| r.key.1).collect();
    assert_eq!(kinds, vec![Kind::Chord, Kind::Fader, Kind::TooLow], "{list:#?}");
    let chords = &list[0];
    assert_eq!((chords.part.as_str(), chords.place.as_str()), ("Melody", "8 chords, bars 1 to 8"));
    assert_eq!(chords.says, "Chords. The NES plays one note at a time on a part.");
    assert_eq!(chords.count, 8);
    assert_eq!(chords.span, (0, 8 * TICKS_PER_BAR), "Listen loops over the chords' bars");
    assert_eq!(fixes::title(list.len()), "3 things sound different on the NES");
    assert_eq!(fixes::apply_all_label(fixes::appliable(&list)), "Apply all 3");
}

// ───────────────────────────── §4's sentences, rule by rule ─────────────────────────────

/// N-01: one chord of three notes.
#[test]
fn a_chord_says_how_many_notes_and_what_the_nes_does() {
    let mut a = Arrangement::empty();
    clip(&mut a, P1, 2, triad(0));
    let r = row(&a, P1, Kind::Chord);
    assert_eq!(r.says, "A chord of 3 notes. The NES plays one note at a time on a part.");
    assert_eq!(r.place, "bar 3");
    let labels: Vec<String> = r.choices.iter().map(|c| r.label(*c)).collect();
    for want in ["Keep the top note", "Keep the bottom note", "Play it as a fast arpeggio (the notes take turns)"] {
        assert!(labels.iter().any(|l| l == want), "{want} in {labels:?}");
    }
}

/// N-03 (and N-02, N-05): the real limit, in note names.
#[test]
fn a_too_low_note_says_the_real_limit() {
    let mut a = Arrangement::empty();
    clip(&mut a, TRI, 0, vec![note(1, 0, 480, 20)]);
    let r = row(&a, TRI, Kind::TooLow);
    assert_eq!(r.says, "Too low for the triangle: the NES can't play below A0.");
    assert_eq!(r.choices, vec![Choice::UpOctave, Choice::LeaveOut]);
    assert_eq!((r.label(Choice::UpOctave).as_str(), r.label(Choice::LeaveOut).as_str()), ("Move it up an octave", "Leave it out"));
}

/// K-06: Unison is a wide sound.
#[test]
fn a_wide_sound_says_how_many_voices() {
    let mut a = Arrangement::empty();
    clip(&mut a, P1, 0, vec![note(1, 0, 480, 60)]);
    a.lanes[P1].unison.voices = 3;
    a.lanes[P1].unison.detune = 10;
    let r = row(&a, P1, Kind::Wide);
    assert_eq!(r.says, "A wide sound (3 voices per note). The NES plays one voice.");
    assert_eq!((r.place.as_str(), r.label(Choice::OneVoice).as_str()), ("the sound", "Play one voice"));
    assert_eq!(rows(&a).len(), 1, "Unison and Detune are one row");
}

/// K-08: the fader, and the pan.
#[test]
fn a_fader_and_a_pan_say_what_the_nes_plays() {
    let mut a = Arrangement::empty();
    a.lanes[P1].vol_db = -6.0;
    a.lanes[P1].pan = -20;
    assert_eq!(row(&a, P1, Kind::Fader).says, "Turned down to \u{2212}6 dB: the NES plays this voice at its own level.");
    assert_eq!(row(&a, P1, Kind::Pan).says, "Panned left: the NES plays in the middle.");
    assert_eq!(row(&a, P1, Kind::Fader).label(Choice::ZeroDb), "Set it to 0 dB");
    assert_eq!(row(&a, P1, Kind::Pan).label(Choice::Middle), "Set it to the middle");
}

/// C-02: a part with no free voice.
#[test]
fn a_part_with_no_free_voice_says_it_is_left_out() {
    let mut a = Arrangement::empty();
    let extra = a.lanes[P1].clone();
    a.lanes.push(ui::state::Lane { id: 99, name: "Lead 3".into(), channel: None, ..extra });
    let r = row(&a, a.lanes.len() - 1, Kind::NoVoice);
    assert_eq!(r.says, "No free voice: the NES leaves this part out.");
    assert_eq!(r.part, "Lead 3");
}

/// A report the adapter can't produce without an export (S-01) or with
/// samples placed by hand (D-02): the finding as the checker writes it.
fn checked_with(f: Finding) -> Checked {
    Checked::new(Report { findings: vec![f] }, vec![Vec::new(); 8])
}

/// S-01, S-02: too big, by how much.
#[test]
fn too_big_says_by_how_many_bytes() {
    let a = Arrangement::empty();
    let f = Finding { rule: Rule::S01, severity: Severity::Mark, studio: false, place: Place::Project, message: "Engine, song and samples take 33972 bytes; the NSF holds 32768: 1204 bytes over.".into(), fit: None };
    let list = fixes::rows(&a, &checked_with(f));
    assert_eq!(list[0].says, "Too big for an NES file: 1,204 bytes over.");
    assert!(list[0].choices.is_empty(), "nothing to choose in the list");
}

/// D-02: a sample too long.
#[test]
fn a_long_sample_says_it_doesnt_fit() {
    let a = Arrangement::empty();
    let f = Finding { rule: Rule::D02, severity: Severity::Mark, studio: false, place: Place::Sample(0), message: "Sample \"Kick\" is 5000 bytes; the DMC plays 16 × L + 1 bytes, at most 4,081.".into(), fit: None };
    let list = fixes::rows(&a, &checked_with(f));
    assert_eq!(list[0].says, "This sample is too long for the NES's sample memory.");
}

/// The checker's IDs never show: no word of any row looks like "N-01".
#[test]
fn no_row_shows_a_checker_id() {
    let mut a = Arrangement::empty();
    clip(&mut a, P1, 0, triad(0));
    clip(&mut a, TRI, 0, vec![note(1, 0, 480, 20)]);
    a.lanes[P2].vol_db = -6.0;
    a.lanes[P2].pan = 10;
    a.lanes[P1].unison.voices = 2;
    let words: Vec<String> = rows(&a).iter().flat_map(|r| r.words()).collect();
    assert!(words.len() > 10);
    for w in &words {
        assert!(!has_id(w), "{w:?} shows a checker ID");
    }
}

/// "N-01", "K-08", "S-03" …
pub fn has_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(4).any(|w| b"CNKDST".contains(&w[0]) && w[1] == b'-' && w[2].is_ascii_digit() && w[3].is_ascii_digit())
}

// ───────────────────────────── Defaults by role ─────────────────────────────

fn chord_row_as(role: Option<Role>, name: &str) -> Row {
    let mut a = Arrangement::empty();
    clip(&mut a, P1, 0, triad(0));
    a.lanes[P1].role = role;
    a.lanes[P1].name = name.into();
    row(&a, P1, Kind::Chord)
}

#[test]
fn a_melody_keeps_the_top_note() {
    for (role, name) in [(Role::Melody, "Melody"), (Role::Lead2, "Lead 2")] {
        let r = chord_row_as(Some(role), name);
        assert_eq!((r.choices[0], r.why.as_str()), (Choice::KeepTop, format!("{name}: the top note carries the tune").as_str()));
    }
}

#[test]
fn a_bass_keeps_the_bottom_note() {
    let r = chord_row_as(Some(Role::Bass), "Bass");
    assert_eq!((r.choices[0], r.why.as_str()), (Choice::KeepBottom, "Bass: the lowest note keeps the line"));
}

#[test]
fn harmony_and_pads_play_arpeggios() {
    for (role, name) in [(Some(Role::Harmony), "Harmony"), (Some(Role::Pad), "Pad"), (None, "Piano chords")] {
        let r = chord_row_as(role, name);
        assert_eq!(r.choices[0], Choice::Arpeggio, "{name}");
    }
    assert_eq!(chord_row_as(Some(Role::Harmony), "Harmony").why, "Harmony: an arpeggio keeps every note");
}

#[test]
fn anything_else_keeps_the_top_note() {
    for (role, name) in [(None, "Pulse 1"), (Some(Role::Brass), "Brass"), (Some(Role::Part), "Part")] {
        assert_eq!(chord_row_as(role, name).choices[0], Choice::KeepTop, "{name}");
    }
}

// ───────────────────────────── Applying ─────────────────────────────

/// Each chord choice does what it says, and the row leaves the list.
#[test]
fn the_chord_choices_do_what_they_say() {
    for (c, want) in [(Choice::KeepTop, vec![(0, 480, 67)]), (Choice::KeepBottom, vec![(0, 480, 60)])] {
        let mut a = Arrangement::empty();
        let id = clip(&mut a, P1, 0, triad(0));
        let r = row(&a, P1, Kind::Chord);
        assert!(fixes::apply(&mut a, &r, c, BPM));
        assert_eq!(pitches(&a, id), want, "{c:?}");
        assert!(rows(&a).iter().all(|x| x.key != r.key), "an applied row leaves the list");
        assert!(a.lanes[P1].original.is_some(), "the original is kept");
    }
    // The arpeggio: one note per frame, low to high, around and around.
    let mut a = Arrangement::empty();
    let id = clip(&mut a, P1, 0, triad(0));
    let r = row(&a, P1, Kind::Chord);
    assert!(fixes::apply(&mut a, &r, Choice::Arpeggio, BPM));
    let got = pitches(&a, id);
    let step = ui::midi_tracks::ticks_per_frame(BPM);
    assert_eq!(&got[..4], &[(0, step, 60), (step, step, 64), (2 * step, step, 67), (3 * step, step, 60)]);
    assert_eq!(got.iter().map(|n| n.1).sum::<u32>(), 480, "the chord's length, taken in turns");
    assert!(rows(&a).iter().all(|x| x.key != r.key));
}

/// Move it up an octave: the note comes into range; Leave it out: it goes.
#[test]
fn range_choices_move_or_leave_out() {
    let mut a = Arrangement::empty();
    let id = clip(&mut a, TRI, 0, vec![note(1, 0, 480, 20), note(2, 480, 480, 50)]);
    let r = row(&a, TRI, Kind::TooLow);
    let mut up = a.clone();
    assert!(fixes::apply(&mut up, &r, Choice::UpOctave, BPM));
    assert_eq!(pitches(&up, id), vec![(0, 480, 32), (480, 480, 50)]);
    assert!(rows(&up).is_empty());
    assert!(fixes::apply(&mut a, &r, Choice::LeaveOut, BPM));
    assert_eq!(pitches(&a, id), vec![(480, 480, 50)]);
}

/// The settings choices.
#[test]
fn settings_choices_set_the_part() {
    let mut a = Arrangement::empty();
    a.lanes[P1].unison.voices = 3;
    a.lanes[P1].vol_db = -6.0;
    a.lanes[P1].pan = 12;
    for (k, c) in [(Kind::Wide, Choice::OneVoice), (Kind::Fader, Choice::ZeroDb), (Kind::Pan, Choice::Middle)] {
        let r = row(&a, P1, k);
        assert!(fixes::apply(&mut a, &r, c, BPM));
    }
    assert_eq!((a.lanes[P1].unison.voices, a.lanes[P1].vol_db, a.lanes[P1].pan), (1, 0.0, 0));
    assert!(rows(&a).is_empty());
    let o = a.lanes[P1].original.clone().expect("kept");
    assert_eq!((o.0.settings.unison.voices, o.0.settings.vol_db, o.0.settings.pan), (3, -6.0, 12), "the settings as written");
}

/// A song with a chord, a too-low note, a wide sound and a fader.
fn busy() -> Arrangement {
    let mut a = Arrangement::empty();
    clip(&mut a, P1, 0, triad(0));
    clip(&mut a, TRI, 1, vec![note(1, 0, 480, 20)]);
    a.lanes[P2].unison.voices = 2;
    a.lanes[P2].vol_db = -6.0;
    a
}

fn doc(a: &Arrangement) -> Doc {
    Doc::of(a, BPM, engine::Params::default()).with_song(SongState::default())
}

/// Apply is one undo step; Apply all is one undo step.
#[test]
fn apply_and_apply_all_are_one_undo_step_each() {
    let mut a = busy();
    let before = a.clone();
    let mut h = History::new(doc(&a));
    let r = row(&a, P1, Kind::Chord);
    assert!(fixes::apply(&mut a, &r, r.choices[0], BPM));
    assert!(h.commit(doc(&a)));
    let one = a.clone();
    let list = rows(&a);
    assert_eq!(list.len(), 3);
    assert_eq!(fixes::apply_all(&mut a, &list, &|_| None, BPM), 3);
    assert!(rows(&a).is_empty(), "every row applied: {:?}", rows(&a));
    assert!(h.commit(doc(&a)));
    h.undo(doc(&a)).unwrap().apply_to(&mut a);
    assert_eq!(a, one, "one undo step takes back Apply all");
    h.undo(doc(&a)).unwrap().apply_to(&mut a);
    assert_eq!(a, before, "one undo step takes back Apply");
}

/// Apply all uses each row's choice in the panel, else its default.
#[test]
fn apply_all_uses_the_picked_choices() {
    let mut a = busy();
    let list = rows(&a);
    let leave = |r: &Row| (r.key.1 == Kind::TooLow).then_some(Choice::LeaveOut);
    fixes::apply_all(&mut a, &list, &leave, BPM);
    let tri = a.clips.iter().find(|c| c.lane == TRI).unwrap();
    assert!(tri.notes.is_empty(), "the too-low note was left out, as picked");
    let p1 = a.clips.iter().find(|c| c.lane == P1).unwrap();
    assert_eq!(p1.notes.len(), 1, "the chord kept its top note (the default)");
}

/// Listen's preview: the song's hash before and after is the same, and the
/// preview has the fix.
#[test]
fn the_preview_never_changes_the_song() {
    let a = busy();
    let (key, saved) = (a.content_key(T), a.clone());
    for r in rows(&a) {
        for &c in &r.choices {
            let p = fixes::preview(&a, &r, c, BPM);
            assert_ne!(p, a, "{c:?} changes the preview");
            assert!(p.lanes.iter().all(|l| l.original.is_none()), "a preview keeps nothing");
        }
    }
    assert_eq!(a.content_key(T), key, "the song's hash");
    assert_eq!(a, saved);
}

/// Status words: Listen's and Apply's.
#[test]
fn the_status_says_what_is_heard_and_what_was_done() {
    let mut a = Arrangement::empty();
    clip(&mut a, P1, 2, triad(0));
    a.lanes[P1].name = "Harmony".into();
    a.lanes[P1].role = Some(Role::Harmony);
    let r = row(&a, P1, Kind::Chord);
    assert_eq!(r.listening(Choice::Arpeggio), "Listening to the fix: Harmony as fast arpeggios. Nothing has changed yet.");
    a.lanes[P1].name = "Melody".into();
    let r = row(&a, P1, Kind::Chord);
    assert_eq!(r.applied(Choice::KeepTop), "Fixed: Melody, bar 3: kept the top note. Your original is kept (right-click the part).");
}
