//! SN3 (Studio | NES spec §3): voices are assigned automatically; more parts
//! than voices. Six MIDI files, written here byte by byte: fewer, equal and
//! more parts than the NES's voices, two drum parts, a file with no bass, and
//! one with chords (every note comes in as written).

use ui::midi;
use ui::midi_tracks::{self, PlannedPart, Target as Where};
use ui::parts::Role;
use ui::state::{Arrangement, Target};
use ui::theme::tokens::Rgba;
use ui::voices::{self, Assignment, Choice};

/// One track of a Standard MIDI File: its name, MIDI channel (0-based: 9 is
/// channel 10, the drums), an optional program, and notes (start, length,
/// pitch) in beats of 96 ticks... as ticks.
struct Tr {
    name: &'static str,
    ch: u8,
    program: Option<u8>,
    notes: Vec<(u32, u32, u8)>,
}

fn var(mut v: u32) -> Vec<u8> {
    let mut out = vec![(v & 0x7F) as u8];
    v >>= 7;
    while v > 0 {
        out.insert(0, (v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out
}

/// A format 1 file at 96 PPQ.
fn smf(tracks: &[Tr]) -> Vec<u8> {
    let mut f = b"MThd".to_vec();
    f.extend(6u32.to_be_bytes());
    f.extend(1u16.to_be_bytes());
    f.extend((tracks.len() as u16).to_be_bytes());
    f.extend(96u16.to_be_bytes());
    for t in tracks {
        let mut ev = vec![0x00, 0xFF, 0x03, t.name.len() as u8];
        ev.extend(t.name.as_bytes());
        if let Some(p) = t.program {
            ev.extend([0x00, 0xC0 | t.ch, p]);
        }
        // Note on / off events in time order (offs first at a shared tick).
        let mut evs: Vec<(u32, bool, u8)> = Vec::new();
        for &(s, l, p) in &t.notes {
            evs.push((s, true, p));
            evs.push((s + l, false, p));
        }
        evs.sort_by_key(|e| (e.0, e.1));
        let mut now = 0;
        for (tick, on, p) in evs {
            ev.extend(var(tick - now));
            now = tick;
            ev.extend([if on { 0x90 } else { 0x80 } | t.ch, p, if on { 100 } else { 0 }]);
        }
        ev.extend([0x00, 0xFF, 0x2F, 0x00]);
        f.extend(b"MTrk");
        f.extend((ev.len() as u32).to_be_bytes());
        f.extend(ev);
    }
    f
}

/// `n` notes of one beat each, cycling through `pitches`.
fn line(n: u32, pitches: &[u8]) -> Vec<(u32, u32, u8)> {
    (0..n).map(|i| (i * 96, 96, pitches[i as usize % pitches.len()])).collect()
}

/// A chord of `pitches` every beat, `n` times.
fn chords(n: u32, pitches: &[u8]) -> Vec<(u32, u32, u8)> {
    (0..n).flat_map(|i| pitches.iter().map(move |&p| (i * 96, 96, p))).collect()
}

fn tr(name: &'static str, ch: u8, notes: Vec<(u32, u32, u8)>) -> Tr {
    Tr { name, ch, program: None, notes }
}

fn plan(tracks: &[Tr]) -> Vec<PlannedPart> {
    midi_tracks::plan(&midi::parse(&smf(tracks)).expect("the test file parses"))
}

/// (name, role, voice) for each part.
fn table(a: &Assignment) -> Vec<(String, Role, Option<&'static str>)> {
    a.rows.iter().map(|r| (r.name.clone(), r.role, r.voice.map(voices::voice_name))).collect()
}

fn row<'a>(a: &'a Assignment, name: &str) -> &'a voices::Row {
    a.rows.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("no part {name}"))
}

/// The screen 6 file: 7 parts (the mockup's names).
fn seven() -> Vec<Tr> {
    vec![
        tr("Lead", 0, line(40, &[76, 79, 81, 84])),
        tr("Counter melody", 1, line(30, &[67, 69, 72, 64])),
        tr("Bass", 2, line(24, &[36, 43, 38, 41])),
        tr("Piano chords", 3, chords(12, &[60, 64, 67])),
        tr("Strings", 4, chords(6, &[55, 59, 62, 65])),
        tr("Drum kit", 9, line(64, &[36, 38, 42, 42])),
        tr("Kick and snare", 9, line(16, &[36, 38])),
    ]
}

#[test]
fn fewer_parts_than_voices_arrive_with_no_question() {
    let parts = plan(&[tr("Tune", 0, line(16, &[72, 74, 76, 79])), tr("Low", 1, line(8, &[40, 43]))]);
    let a = Assignment::new(&parts, Target::Nes2A03, &[]);
    assert_eq!(table(&a), vec![("Tune".into(), Role::Melody, Some("Pulse 1")), ("Low".into(), Role::Bass, Some("Triangle"))]);
    assert!(!a.asks(), "every part has a voice: no table");
}

#[test]
fn as_many_parts_as_voices_each_get_their_role_and_voice() {
    let file = [
        tr("Lead", 0, line(40, &[76, 79, 81, 84])),
        tr("Counter melody", 1, line(30, &[67, 69, 72, 64])),
        tr("Bass", 2, line(24, &[36, 43, 38, 41])),
        tr("Drum kit", 9, line(64, &[36, 38, 42, 42])),
        tr("Kick and snare", 9, line(16, &[36, 38])),
    ];
    let a = Assignment::new(&plan(&file), Target::Nes2A03, &[]);
    assert_eq!(
        table(&a),
        vec![
            ("Lead".into(), Role::Melody, Some("Pulse 1")),
            ("Counter melody".into(), Role::Harmony, Some("Pulse 2")),
            ("Bass".into(), Role::Bass, Some("Triangle")),
            ("Drum kit".into(), Role::Drums, Some("Noise")),
            ("Kick and snare".into(), Role::Samples, Some("Samples")),
        ]
    );
    assert!(!a.asks());
    assert_eq!(a.voice_count(), 5);
}

#[test]
fn more_parts_than_voices_leave_the_rest_studio_only_and_ask() {
    let parts = plan(&seven());
    let a = Assignment::new(&parts, Target::Nes2A03, &[]);
    assert_eq!(row(&a, "Lead").voice, Some(0));
    assert_eq!(row(&a, "Counter melody").voice, Some(1));
    assert_eq!(row(&a, "Bass").voice, Some(2));
    assert_eq!(row(&a, "Drum kit").voice, Some(3));
    assert_eq!(row(&a, "Kick and snare").voice, Some(4));
    for n in ["Piano chords", "Strings"] {
        assert_eq!((row(&a, n).role, row(&a, n).voice), (Role::Pad, None), "{n}: a chord part left over is the Pad (never Part: d-2026-12-08-3), Studio only");
    }
    assert!(a.asks(), "parts with no voice: the table asks");
    assert_eq!(a.summary(), "This file has 7 parts; the NES has 5 voices. Each part gets the voice that suits it best.");
    assert_eq!(a.voice_text(3), voices::STUDIO_ONLY);

    // The menu: Studio only, then Take for each pulse another part has.
    let piano = a.rows.iter().position(|r| r.name == "Piano chords").unwrap();
    let ch = a.choices(piano);
    assert_eq!(ch[0], Choice::StudioOnly);
    let words: Vec<(String, String)> = ch.iter().map(|c| a.words(*c)).collect();
    assert_eq!(words[0], ("Studio only: no free voice".into(), "You hear it in Studio; the NES leaves it out.".into()));
    assert!(words.contains(&("Take Pulse 2 from Harmony".into(), "Harmony becomes Studio only.".into())), "{words:?}");
    assert!(words.contains(&("Take Pulse 1 from Melody".into(), "Melody becomes Studio only.".into())), "{words:?}");
    assert_eq!(ch.len(), 3, "no Share (the owner, d-2026-12-06-2): {words:?}");

    // Take Pulse 2 from Harmony: Harmony becomes Studio only.
    let mut b = a.clone();
    let take = *ch.iter().find(|c| matches!(c, Choice::Take { voice: 1, .. })).unwrap();
    b.choose(piano, take);
    assert_eq!(row(&b, "Piano chords").voice, Some(1));
    assert_eq!(row(&b, "Counter melody").voice, None);
    // …and back: Studio only frees nothing else.
    b.choose(piano, Choice::StudioOnly);
    assert_eq!(row(&b, "Piano chords").voice, None);
    assert_eq!(row(&b, "Lead").voice, Some(0));

    // With the extra chip the same file fits: Lead 2 and Pad (the most chords).
    let v = Assignment::new(&parts, Target::FamicomVrc6, &[]);
    assert!(!v.asks(), "{:?}", table(&v));
    assert_eq!((row(&v, "Piano chords").role, row(&v, "Piano chords").voice), (Role::Lead2, Some(5)), "{:?}", table(&v));
    assert_eq!((row(&v, "Strings").role, row(&v, "Strings").voice), (Role::Pad, Some(6)), "{:?}", table(&v));
}

#[test]
fn a_voice_goes_to_the_part_with_the_most_notes() {
    // Pulse 1 is already played by a track of the song: the Melody takes
    // the free Pulse 2 before the Harmony does (roles in order).
    let file = [
        tr("A", 0, line(10, &[80, 82])),
        tr("B", 1, line(30, &[79, 81])),
        tr("Low", 2, line(8, &[36])),
    ];
    let a = Assignment::new(&plan(&file), Target::Nes2A03, &[0]);
    assert_eq!(row(&a, "B").role, Role::Melody);
    assert_eq!(row(&a, "B").voice, Some(1), "{:?}", table(&a));
    assert_eq!(row(&a, "A").voice, None, "{:?}", table(&a));
    // Two Samples parts: the one with more notes gets the voice.
    let drums = [tr("Drum kit", 9, line(8, &[42])), tr("Kick", 9, line(4, &[36])), tr("Snare", 9, line(12, &[38]))];
    let d = Assignment::new(&plan(&drums), Target::Nes2A03, &[]);
    assert_eq!(row(&d, "Kick").role, Role::Samples);
    assert_eq!(row(&d, "Snare").voice, Some(4), "{:?}", table(&d));
    assert_eq!(row(&d, "Kick").voice, None, "{:?}", table(&d));
    let kick = d.rows.iter().position(|r| r.name == "Kick").unwrap();
    assert_eq!(d.words(d.choices(kick)[1]).0, "Take Samples from Snare", "two Samples parts are called by name");
}

#[test]
fn two_drum_parts_are_drums_and_samples() {
    let file = [tr("Tune", 0, line(16, &[72])), tr("Drums A", 9, line(32, &[42, 38])), tr("Drums B", 9, line(8, &[36])), Tr { name: "Wood", ch: 3, program: Some(115), notes: line(4, &[60]) }];
    let parts = plan(&file);
    assert!(parts.iter().filter(|p| p.drum).count() == 3, "each drum part on its own, the percussion program too");
    let a = Assignment::new(&parts, Target::Nes2A03, &[]);
    assert_eq!(row(&a, "Drums A").role, Role::Drums);
    assert_eq!(row(&a, "Drums A").voice, Some(3));
    assert_eq!(row(&a, "Drums B").role, Role::Samples);
    assert_eq!(row(&a, "Wood").role, Role::Samples);
    assert_eq!(row(&a, "Drums B").voice, Some(4), "8 notes beat 4");
    assert_eq!(row(&a, "Wood").voice, None);
    assert_eq!(row(&a, "Tune").role, Role::Melody);
    // A percussion program's notes come in as written (no drum-key mapping).
    assert_eq!(parts.iter().find(|p| p.name == "Wood").unwrap().notes[0].2, 60);
    assert!(!voices::is_percussion_program(114), "steel drums are tuned");
}

#[test]
fn a_file_with_no_bass_leaves_the_triangle_free() {
    let file = [tr("Whistle", 0, line(20, &[79, 81, 83])), tr("Beat", 9, line(16, &[36, 42]))];
    let a = Assignment::new(&plan(&file), Target::Nes2A03, &[]);
    assert_eq!(table(&a), vec![("Whistle".into(), Role::Melody, Some("Pulse 1")), ("Beat".into(), Role::Drums, Some("Noise"))]);
    assert!(a.rows.iter().all(|r| r.role != Role::Bass && r.voice != Some(2)));
    assert!(!a.asks());
}

#[test]
fn every_note_comes_in_as_written_chords_kept() {
    let file = [tr("Keys", 0, chords(4, &[60, 64, 67])), tr("Low", 1, line(4, &[24]))];
    let parts = plan(&file);
    let assign = Assignment::new(&parts, Target::Nes2A03, &[]);
    let mut a = Arrangement::new_project();
    let n = a.lanes.len();
    let mut col = |_| Rgba::hex(0x4FA8E0);
    let (report, lanes) = voices::import(&mut a, &parts, &assign, 0, Where::End, &mut col);
    assert_eq!(lanes, vec![n, n + 1]);
    let keys = a.clips.iter().find(|c| c.lane == n).unwrap();
    assert_eq!(keys.notes.len(), 12, "4 chords of 3: nothing reduced");
    let mut got: Vec<(u32, u8)> = keys.notes.iter().map(|x| (x.start, x.pitch)).collect();
    got.sort();
    assert_eq!(&got[..3], &[(0, 60), (0, 64), (0, 67)], "the chord as written");
    let low = a.clips.iter().find(|c| c.lane == n + 1).unwrap();
    assert!(low.notes.iter().all(|x| x.pitch == 24), "out of the triangle's range, still as written (marked, never folded)");
    // Roles and voices are on the tracks (SN5's format 13 fields).
    assert_eq!((a.lanes[n].role, a.lanes[n].channel), (Some(Role::Melody), Some(0)));
    assert_eq!((a.lanes[n + 1].role, a.lanes[n + 1].channel), (Some(Role::Bass), Some(2)));
    assert!(report.contains("Keys (12 notes) on Pulse 1"), "{report}");
}

#[test]
fn studio_only_parts_are_tracks_with_no_voice_and_survive_a_save() {
    let parts = plan(&seven());
    let mut assign = Assignment::new(&parts, Target::Nes2A03, &[]);
    let piano = assign.rows.iter().position(|r| r.name == "Piano chords").unwrap();
    let take = assign.choices(piano).into_iter().find(|c| matches!(c, Choice::Take { voice: 1, .. })).unwrap();
    assign.choose(piano, take);
    let mut p = ui::file::Project::new_empty();
    p.target = Target::Nes2A03;
    let mut col = |_| Rgba::hex(0x4FA8E0);
    let (_, lanes) = voices::import(&mut p.arrangement, &parts, &assign, 0, Where::End, &mut col);
    let a = &p.arrangement;
    let by = |n: &str| lanes.iter().map(|&l| &a.lanes[l]).find(|l| l.name == n).unwrap();
    assert_eq!(by("Piano chords").channel, Some(1));
    assert_eq!(by("Counter melody").channel, None, "Harmony gave its voice: Studio only");
    assert_eq!(by("Counter melody").role, Some(Role::Harmony));
    assert_eq!(by("Strings").channel, None);
    // Saved and opened again: roles and voices as imported (no new format).
    let back = ui::file::from_str(&ui::file::to_string(&p)).expect("reopens");
    let got: Vec<(String, Option<Role>, Option<usize>)> = back.arrangement.lanes.iter().map(|l| (l.name.clone(), l.role, l.channel)).collect();
    let want: Vec<(String, Option<Role>, Option<usize>)> = a.lanes.iter().map(|l| (l.name.clone(), l.role, l.channel)).collect();
    assert_eq!(got, want);
}

#[test]
fn no_console_no_voices_no_question() {
    let parts = plan(&seven());
    let a = Assignment::new(&parts, Target::None, &[]);
    assert!(a.rows.iter().all(|r| r.voice.is_none()));
    assert!(!a.asks(), "a Just music project has no NES side to ask about");
    assert_eq!(row(&a, "Lead").role, Role::Melody, "roles still come from the rule");
}

#[test]
fn the_table_reports_its_rows_and_title() {
    let assign = Assignment::new(&plan(&seven()), Target::Nes2A03, &[]);
    let t = ui::views::voice_table::VoiceTable { name: "my-song.mid".into(), assign };
    assert_eq!(t.title(), "Import a MIDI file: my-song.mid");
    let lines = t.lines();
    assert_eq!(lines[0], "Lead · 40 · Melody · Pulse 1");
    assert_eq!(lines[3], "Piano chords · 36 · Pad · Studio only: no free voice");
    assert_eq!(lines.len(), 7);
}
