//! SN3, the owner's decisions of d-2026-12-08-3: no part is ever given the
//! role "Part" (a part with no free voice still gets a real role, and its
//! voice reads "Studio only: no free voice"); File ▸ New from MIDI File…
//! uses this import (`voices::new_project`); the old import's "Don't ask
//! again" setting is gone, and an old settings file that still has it loads.

use ui::midi;
use ui::midi_tracks::{self, PlannedPart};
use ui::parts::Role;
use ui::state::Target;
use ui::theme::tokens::Rgba;
use ui::voices::{self, Assignment};
use ui::warn::{self, WarnKind};

/// One track of a Standard MIDI File: name, MIDI channel (0-based; 9 is
/// the drums) and notes (start, length, pitch) in ticks at 96 PPQ.
struct Tr {
    name: &'static str,
    ch: u8,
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

fn smf(tracks: &[Tr]) -> Vec<u8> {
    let mut f = b"MThd".to_vec();
    f.extend(6u32.to_be_bytes());
    f.extend(1u16.to_be_bytes());
    f.extend((tracks.len() as u16).to_be_bytes());
    f.extend(96u16.to_be_bytes());
    for t in tracks {
        let mut ev = vec![0x00, 0xFF, 0x03, t.name.len() as u8];
        ev.extend(t.name.as_bytes());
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

fn line(n: u32, pitches: &[u8]) -> Vec<(u32, u32, u8)> {
    (0..n).map(|i| (i * 96, 96, pitches[i as usize % pitches.len()])).collect()
}

fn chords(n: u32, pitches: &[u8]) -> Vec<(u32, u32, u8)> {
    (0..n).flat_map(|i| pitches.iter().map(move |&p| (i * 96, 96, p))).collect()
}

fn tr(name: &'static str, ch: u8, notes: Vec<(u32, u32, u8)>) -> Tr {
    Tr { name, ch, notes }
}

fn plan(tracks: &[Tr]) -> Vec<PlannedPart> {
    midi_tracks::plan(&midi::parse(&smf(tracks)).expect("the test file parses"))
}

fn row<'a>(a: &'a Assignment, name: &str) -> &'a voices::Row {
    a.rows.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("no part {name}"))
}

/// Screen 6's file: 7 parts (the mockup's names).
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

/// Many melodic parts, some with chords, more than any console has voices.
fn crowded() -> Vec<Tr> {
    vec![
        tr("A", 0, line(40, &[80, 84])),
        tr("B", 1, line(30, &[76, 79])),
        tr("C", 2, line(20, &[72, 74])),
        tr("D", 3, chords(10, &[60, 64, 67])),
        tr("E", 4, line(12, &[62, 65])),
        tr("F", 5, chords(8, &[55, 59])),
        tr("G", 6, line(9, &[57])),
        tr("H", 7, line(6, &[52])),
        tr("Low", 8, line(16, &[33, 36])),
        tr("Drums", 9, line(32, &[36, 38])),
        tr("Snare", 9, line(8, &[38])),
        tr("Third kit", 9, line(4, &[42])),
    ]
}

#[test]
fn no_part_ever_gets_the_role_part() {
    let one = [tr("Solo", 0, line(8, &[72]))];
    let files: [&[Tr]; 3] = [&seven(), &crowded(), &one];
    for file in files {
        let parts = plan(file);
        for console in [Target::None, Target::Nes2A03, Target::FamicomVrc6] {
            let a = Assignment::new(&parts, console, &[]);
            for r in &a.rows {
                assert_ne!(r.role, Role::Part, "{} under {console:?}: {:?}", r.name, a.rows);
            }
            // Under a console, a part with no voice says so in the table's words.
            for i in 0..a.rows.len() {
                if a.rows[i].voice.is_none() && console != Target::None {
                    assert_eq!(a.voice_text(i), "Studio only: no free voice");
                }
            }
            // Its roles also hold with voices already taken by the song's tracks.
            let b = Assignment::new(&parts, console, &[0, 1, 2, 3, 4]);
            assert!(b.rows.iter().all(|r| r.role != Role::Part), "{:?}", b.rows);
        }
    }
}

#[test]
fn piano_chords_and_strings_become_pad_and_read_studio_only_no_free_voice() {
    let a = Assignment::new(&plan(&seven()), Target::Nes2A03, &[]);
    for n in ["Piano chords", "Strings"] {
        let r = row(&a, n);
        assert_eq!((r.role, r.voice), (Role::Pad, None), "{n}: {:?}", a.rows);
        let i = a.rows.iter().position(|x| x.name == n).unwrap();
        assert_eq!(a.voice_text(i), "Studio only: no free voice");
    }
    assert_eq!(voices::STUDIO_ONLY, "Studio only: no free voice");
    let t = ui::views::voice_table::VoiceTable { name: "seven.mid".into(), assign: a };
    assert!(t.lines().contains(&"Strings · 24 · Pad · Studio only: no free voice".to_string()), "{:?}", t.lines());
    assert!(t.lines().iter().all(|l| !l.contains("· Part ·")), "{:?}", t.lines());
}

#[test]
fn a_melodic_part_left_over_without_chords_is_harmony() {
    let file = [
        tr("Top", 0, line(30, &[84, 86])),
        tr("Mid", 1, line(20, &[79, 81])),
        tr("Third", 2, line(10, &[76, 77])),
        tr("Low", 3, line(8, &[36])),
    ];
    let a = Assignment::new(&plan(&file), Target::Nes2A03, &[]);
    assert_eq!(row(&a, "Top").role, Role::Melody);
    assert_eq!(row(&a, "Mid").role, Role::Harmony);
    assert_eq!((row(&a, "Third").role, row(&a, "Third").voice), (Role::Harmony, None), "{:?}", a.rows);
    // Two Harmony rows: each is called by its name in the other rows' menus.
    let third = a.rows.iter().position(|r| r.name == "Third").unwrap();
    let words: Vec<String> = a.choices(third).iter().map(|c| a.words(*c).0).collect();
    assert!(words.contains(&"Take Pulse 2 from Mid".to_string()), "{words:?}");
}

#[test]
fn new_from_midi_makes_a_song_of_the_files_parts_by_the_rule() {
    let parts = plan(&seven());
    let assign = Assignment::new(&parts, Target::Nes2A03, &[]);
    let mut col = |_| Rgba::hex(0x4FA8E0);
    let (p, report) = voices::new_project(&parts, &assign, Some(132.0), &mut col);
    let a = &p.arrangement;
    assert_eq!(p.target, Target::Nes2A03);
    assert_eq!(p.bpm, 132.0);
    // The file's parts alone: no empty tracks of a new project.
    let names: Vec<&str> = a.lanes.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["Lead", "Counter melody", "Bass", "Piano chords", "Strings", "Drum kit", "Kick and snare"]);
    let got: Vec<(Option<Role>, Option<usize>)> = a.lanes.iter().map(|l| (l.role, l.channel)).collect();
    assert_eq!(
        got,
        [
            (Some(Role::Melody), Some(0)),
            (Some(Role::Harmony), Some(1)),
            (Some(Role::Bass), Some(2)),
            (Some(Role::Pad), None),
            (Some(Role::Pad), None),
            (Some(Role::Drums), Some(3)),
            (Some(Role::Samples), Some(4)),
        ]
    );
    // Every note as written, and the loop holds the whole song.
    let notes: usize = a.clips.iter().map(|c| c.notes.len()).sum();
    assert_eq!(notes, parts.iter().map(|p| p.count()).sum::<usize>());
    let end = a.clips.iter().map(|c| c.start_ticks + c.len_ticks).max().unwrap();
    assert!(p.loop_end_ticks >= end && p.loop_end_ticks % ui::state::TICKS_PER_BAR == 0, "{} {end}", p.loop_end_ticks);
    assert!(report.contains("Piano chords (36 notes), Studio only"), "{report}");
    // No tempo in the file: the new project's own.
    let (q, _) = voices::new_project(&parts, &assign, None, &mut col);
    assert_eq!(q.bpm, ui::file::Project::new_empty().bpm);
}

#[test]
fn an_old_settings_file_with_the_midi_import_answer_loads() {
    // A settings file from before SN3: "Don't ask again" ticked on the old
    // MIDI import's question, plus a question that still asks.
    let old = r#"{ "silenced": ["midi-import=unlock", "midi-import=fitarp", "midi-import=fit", "studio-preset=unlock"] }"#;
    let s: ui::file::Settings = serde_json::from_str(old).expect("an old settings file loads");
    assert_eq!(s.silenced.len(), 4, "kept in the file, unused");
    // Settings > Warnings lists only the question that still asks.
    let rows: Vec<String> = warn::rows(&s.silenced).map(|e| warn::describe(e)).collect();
    assert_eq!(rows, ["A Studio sound chosen for a part with a voice: always Make it Studio only"]);
    assert!(WarnKind::ALL.iter().all(|k| k.id() != "midi-import"));
    for k in WarnKind::ALL {
        if k != WarnKind::StudioPreset {
            assert_eq!(warn::remembered(&s.silenced, k), None, "{k:?}");
        }
    }
    // Saved again, it still loads.
    let again: ui::file::Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(again, s);
}
