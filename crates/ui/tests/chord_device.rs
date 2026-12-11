//! DC6: the Chord device through the app's real MIDI chain
//! (`devices::midi::rewrite`, the editor's, the checker's and the exports'
//! one rewrite).
//!
//! - On a console track a Chord's chords are one N-01 mark on the Chord (a
//!   studio feature), and the console channel plays the written notes; a
//!   studio track plays the whole chord.
//! - A song with a Chord on its tracks plays, checks and exports (NSF, NSFe,
//!   ROM) exactly as the same song with each chord written out.

use std::sync::Arc;
use ui::automation::AutoOwner;
use ui::checker::adapter::{self, check_project};
use ui::checker::{Fit, Place, Rule, Severity};
use ui::devices::chord::{self, on_param, shift_param, LEVEL, SHIFTS};
use ui::devices::events::{apply, DeviceEvent};
use ui::devices::{midi, Kind, MidiKind};
use ui::file::{self, Project};
use ui::hw_export;
use ui::state::{Arrangement, Target};

const CHORD: Kind = Kind::Midi(MidiKind::Chord);
const T: Target = Target::FamicomVrc6;

fn songs() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs")
}

/// The format-13 demo songs, by the names docs/songs/v13/HASHES.txt lists.
fn v13() -> Vec<(String, Project)> {
    let text = std::fs::read_to_string(songs().join("v13/HASHES.txt")).unwrap();
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("(\"")?.split('"').next().map(str::to_string))
        .map(|name| {
            let p = file::from_str(&std::fs::read_to_string(songs().join("v13").join(format!("{name}.{}", file::EXTENSION))).unwrap()).unwrap();
            (name, p)
        })
        .collect()
}

fn note(id: u32, start: u32, len: u32, pitch: u8) -> ui::notes::Note {
    ui::notes::Note { id, start, len, pitch, volume: None, fx: Default::default() }
}

/// Pulse 1 (track 0, on its console channel) with two notes, and a Chord
/// (+4, +7) on it; the Chord's id.
fn console_with_chord() -> (Arrangement, u32, u32) {
    let mut a = Arrangement::empty();
    let clip = a.add_clip(0, 0, 3840);
    let c = a.clip_mut(clip).unwrap();
    c.notes = vec![note(1, 0, 240, 60), note(2, 480, 240, 62)];
    c.next_note_id = 3;
    let id = add_chord(&mut a, 0, &[4.0, 7.0], 100.0);
    (a, clip, id)
}

/// Adds a Chord to track `ix` by the app's device edits: the first shifts
/// on at `shifts`, Level `level`; its id.
fn add_chord(a: &mut Arrangement, ix: usize, shifts: &[f32], level: f32) -> u32 {
    let t = AutoOwner::Track(a.lanes[ix].id);
    assert!(apply(a, &DeviceEvent::Add { owner: t, kind: CHORD, at: None }));
    let id = a.lanes[ix].devices.midi.last().unwrap().id;
    // `apply` is false for a value the device already has (a default).
    let mut set = |param, value| {
        apply(a, &DeviceEvent::SetParam { owner: t, id, param, value });
    };
    for (s, &v) in shifts.iter().enumerate() {
        set(on_param(s), 1.0);
        set(shift_param(s), v);
    }
    set(LEVEL, level);
    id
}

/// The exit: a chord on a console track is one N-01 mark on the Chord, a
/// studio mark with the last-note-wins fit; no written note is marked; the
/// fix list has the Chord's row. Switched off: no mark.
#[test]
fn a_chord_on_a_console_track_is_one_n01_mark_on_the_chord() {
    let (mut a, clip, id) = console_with_chord();
    assert!(a.lanes[0].channel.is_some(), "a console track");
    let k = check_project(&a, T, 0.0, false);
    let m: Vec<_> = k.report.of(Rule::N01).collect();
    assert_eq!(m.len(), 1, "{:?}", k.report);
    assert_eq!((m[0].place, m[0].studio, m[0].severity, m[0].fit), (Place::Device { track: 0, device: 0 }, true, Severity::Mark, Some(Fit::LastNoteWins)));
    assert_eq!(m[0].message, format!("\"{}\": the Chord makes chords, and the NES plays one note at a time on a part.", a.lanes[0].name));
    assert!(k.device_at_marked(0, 0));
    assert!(k.marked_notes(clip).is_empty(), "no written note is marked");
    let rows = ui::fixes::rows(&a, &k);
    assert!(rows.iter().any(|r| r.lane == Some(0) && r.says.starts_with("The Chord effect makes chords.")), "{rows:?}");
    let t = AutoOwner::Track(a.lanes[0].id);
    assert!(a.set_device_on(t, id, false));
    assert!(check_project(&a, T, 0.0, false).report.of(Rule::N01).next().is_none());
}

/// Level 0 % adds no notes (d-2026-12-10-36), so a console track's Chord
/// at 0 % has no N-01 mark and plays as written.
#[test]
fn a_chord_at_level_zero_adds_nothing_and_is_not_marked() {
    let (mut a, _, id) = console_with_chord();
    let t = AutoOwner::Track(a.lanes[0].id);
    assert!(apply(&mut a, &DeviceEvent::SetParam { owner: t, id, param: LEVEL, value: 0.0 }));
    assert!(check_project(&a, T, 0.0, false).report.of(Rule::N01).next().is_none());
    let mut plain = a.clone();
    assert!(plain.set_device_on(t, id, false));
    assert_eq!(a.song_snapshot(T, 1), plain.song_snapshot(T, 1), "as written");
}

/// The editor: the console channel plays the written notes (it keeps the
/// last note given on one start, and the Chord gives the written note
/// last); the same track as a studio track plays the whole chord.
#[test]
fn the_console_plays_the_written_notes_and_a_studio_track_the_chord() {
    let (mut a, _, _) = console_with_chord();
    let c = a.console(&a.lanes[0], T).expect("on its channel");
    let snap = a.song_snapshot(T, 1);
    let console: Vec<(u32, u8)> = snap.lanes[c].iter().map(|n| (n.start, n.pitch)).collect();
    assert_eq!(console, [(0, 60), (480, 62)]);
    a.lanes[0].channel = None;
    assert!(a.console(&a.lanes[0], T).is_none());
    let snap = a.song_snapshot(T, 2);
    let id = a.lanes[0].id;
    let studio: Vec<(u32, u32, u8)> = snap.studio.iter().find(|s| s.id == id).unwrap().notes.iter().map(|n| (n.start, n.end, n.pitch)).collect();
    assert_eq!(studio, [(0, 240, 60), (0, 240, 64), (0, 240, 67), (480, 720, 62), (480, 720, 66), (480, 720, 69)]);
}

/// `p` with each chord written out as a Chord with `shifts` at `level`
/// makes it: before each written note, its added notes (new ids).
fn baked(p: &Project, shifts: &[f32], level: f32) -> Project {
    let mut q = p.clone();
    let mut s = [None; SHIFTS];
    for (slot, &v) in s.iter_mut().zip(shifts) {
        *slot = Some(v as i32);
    }
    let tracks: Vec<u8> = q.arrangement.lanes.iter().map(|l| l.params[chip::driver::ParamId::Volume as usize].clamp(0, 15) as u8).collect();
    for c in q.arrangement.clips.iter_mut() {
        let c = Arc::make_mut(c);
        let mut next = c.next_note_id;
        let mut out = Vec::new();
        for n in &c.notes {
            let (pitches, k) = chord::added(n.pitch, &s);
            for &pitch in &pitches[..k] {
                let volume = if level >= 100.0 { n.volume } else { Some((f32::from(n.volume.unwrap_or(tracks[c.lane])) * level / 100.0).round() as u8) };
                out.push(ui::notes::Note { id: next, pitch, volume, ..*n });
                next += 1;
            }
            out.push(*n);
        }
        c.notes = out;
        c.next_note_id = next;
    }
    q
}

/// Editor = checker = NSF: on every format-13 song, a Chord on every track
/// (a major triad at full level, then a wide voicing at 60 %) plays (the
/// engine's snapshot), checks (the checker's notes and raw findings) and
/// exports (NSF, NSFe, ROM bytes, or the same refusal) exactly as the song
/// with its chords written out.
#[test]
fn a_song_with_chord_plays_checks_and_exports_as_its_chords_written_out() {
    let rows = v13();
    assert_eq!(rows.len(), 8);
    let mut bad = Vec::new();
    for (shifts, level) in [(&[4.0, 7.0][..], 100.0), (&[-12.0, 7.0, 12.0, 16.0, 19.0, 24.0][..], 60.0)] {
        for (name, p) in &rows {
            let mut q = p.clone();
            for ix in 0..q.arrangement.lanes.len() {
                add_chord(&mut q.arrangement, ix, shifts, level);
            }
            assert!(q.arrangement.lanes.iter().all(midi::active), "{name}: setup");
            let r = baked(p, shifts, level);
            let target = p.target;
            if q.arrangement.song_snapshot(target, 7) != r.arrangement.song_snapshot(target, 7) {
                bad.push(format!("{name} {shifts:?}: the editor's snapshot differs"));
            }
            for t in Target::ALL {
                let (sq, _) = adapter::song_of(&q.arrangement, t, p.master_db, true);
                let (sr, _) = adapter::song_of(&r.arrangement, t, p.master_db, true);
                if sq != sr {
                    bad.push(format!("{name} {shifts:?}: the checker's song differs under {t:?}"));
                }
                if ui::checker::check(&sq) != ui::checker::check(&sr) {
                    bad.push(format!("{name} {shifts:?}: the checker's findings differ under {t:?}"));
                }
            }
            for t in [hw_export::Target::Nsf, hw_export::Target::Nsfe, hw_export::Target::Rom] {
                let meta = hw_export::meta_for("Song");
                let (x, y) = (hw_export::export(&q, t, false, &meta).map(|x| x.bytes), hw_export::export(&r, t, false, &meta).map(|x| x.bytes));
                if x != y {
                    bad.push(format!("{name} {shifts:?}: the {t:?} export differs ({:?} vs {:?})", x.as_ref().map(Vec::len), y.as_ref().map(Vec::len)));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
