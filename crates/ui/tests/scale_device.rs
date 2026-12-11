//! DC7: the Scale device through the app's real MIDI chain. One note in, one
//! note out, each moved to `scales::nearest` (Snap) for every root, scale
//! and pitch; and a song with a Scale on its tracks plays, checks and
//! exports (NSF, NSFe, ROM) exactly as the same song with those notes
//! written already moved.

use std::sync::Arc;
use ui::automation::AutoOwner;
use ui::checker::adapter;
use ui::checker::Note;
use ui::devices::events::{apply, DeviceEvent};
use ui::devices::scale::{self, Mode};
use ui::devices::{midi, Kind, MidiKind};
use ui::file::{self, Project};
use ui::scales::{self, Key, ALL};
use ui::state::{Arrangement, Target};
use ui::hw_export;

const SCALE: Kind = Kind::Midi(MidiKind::Scale);

fn songs() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs")
}

/// The format-13 demo songs (locked and studio tracks, automation, tempo,
/// VRC6), by the names docs/songs/v13/HASHES.txt lists.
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

/// Adds a Scale in `root`, scale `s`, mode `m` to every track of `a` (by
/// the app's device edits); its ids, per track.
fn add_scale(a: &mut Arrangement, root: usize, s: usize, m: Mode) -> Vec<u32> {
    let mut ids = Vec::new();
    for id in a.lanes.iter().map(|l| l.id).collect::<Vec<_>>() {
        let t = AutoOwner::Track(id);
        assert!(apply(a, &DeviceEvent::Add { owner: t, kind: SCALE, at: None }));
        let d = a.lanes.iter().find(|l| l.id == id).unwrap().devices.midi.last().unwrap().id;
        for (key, v) in [("root", root as f32), ("scale", s as f32), ("mode", if m == Mode::Degrees { 1.0 } else { 0.0 })] {
            let param = SCALE.param_index(key).unwrap();
            apply(a, &DeviceEvent::SetParam { owner: t, id: d, param, value: v });
        }
        ids.push(d);
    }
    ids
}

/// The exit check: every root × scale × pitch 0-127 through the app's
/// chain (`midi::rewrite`, the editor's, the checker's and the exports'
/// one rewrite) on a pitched track: one note out per note in, at
/// `scales::nearest`, nothing else changed.
#[test]
fn every_root_scale_and_pitch_goes_to_nearest_one_note_in_one_out() {
    let base = Arrangement::new_project();
    let ix = 0;
    assert!(!scale::drum_rows(&base.lanes[ix]));
    let written: Vec<Note> = (0..=127u8)
        .map(|p| {
            let mut n = Note::new(p as u64 * 240, 120, p);
            n.volume = Some(p % 16);
            n
        })
        .collect();
    let mut combos = 0;
    for root in 0..12 {
        for (s, sc) in ALL.iter().enumerate() {
            let mut a = base.clone();
            let t = AutoOwner::Track(a.lanes[ix].id);
            let id = a.add_device(t, SCALE, None).unwrap();
            a.set_device_param(t, id, SCALE.param_index("root").unwrap(), root as f32);
            a.set_device_param(t, id, SCALE.param_index("scale").unwrap(), s as f32);
            let out = midi::rewrite(&a, ix, &written);
            assert_eq!(out.len(), written.len(), "one note in, one out");
            let k = Key::new(root as u8, sc);
            for (i, (o, w)) in out.iter().zip(&written).enumerate() {
                assert_eq!(o.source, i);
                assert_eq!(o.made_by, None, "a moved note is still its written note");
                assert_eq!(Note { pitch: w.pitch, ..o.note }, *w, "only the pitch changes");
                assert_eq!(o.note.pitch, scales::nearest(k, w.pitch), "{} pitch {}", k.name(), w.pitch);
            }
            combos += 1;
        }
    }
    assert_eq!(combos, 12 * 14);
}

/// A Scale switched off is skipped; two Scales run in chain order (the
/// second one's key wins for a note the first one left in neither key).
#[test]
fn off_is_skipped_and_two_scales_chain() {
    let mut a = Arrangement::new_project();
    let t = AutoOwner::Track(a.lanes[0].id);
    let written: Vec<Note> = (40..90u8).map(|p| Note::new(p as u64 * 240, 120, p)).collect();
    let first = a.add_device(t, SCALE, None).unwrap();
    a.set_device_param(t, first, SCALE.param_index("scale").unwrap(), scales::MINOR as f32);
    let second = a.add_device(t, SCALE, None).unwrap();
    a.set_device_param(t, second, SCALE.param_index("scale").unwrap(), 9.0); // C Major Pentatonic
    let both = midi::rewrite(&a, 0, &written);
    let (cm, cp) = (Key::new(0, &ALL[scales::MINOR]), Key::new(0, &ALL[9]));
    for (o, w) in both.iter().zip(&written) {
        assert_eq!(o.note.pitch, scales::nearest(cp, scales::nearest(cm, w.pitch)));
    }
    assert!(a.set_device_on(t, second, false));
    let first_only = midi::rewrite(&a, 0, &written);
    for (o, w) in first_only.iter().zip(&written) {
        assert_eq!(o.note.pitch, scales::nearest(cm, w.pitch));
    }
}

/// `p` with each clip's notes moved as a Scale in `k`, mode `m`, moves them
/// (drum and sample tracks untouched): the song written already in the key.
fn baked(p: &Project, k: Key, m: Mode) -> Project {
    let mut q = p.clone();
    let drums: Vec<bool> = q.arrangement.lanes.iter().map(scale::drum_rows).collect();
    for c in q.arrangement.clips.iter_mut() {
        if drums[c.lane] {
            continue;
        }
        let c = Arc::make_mut(c);
        for n in c.notes.iter_mut() {
            n.pitch = scale::play(k, m, n.pitch);
        }
    }
    q
}

/// Editor = NSF = checker: on every format-13 song, a Scale on every track
/// (A Minor Snap, then D Dorian Degrees) plays (the engine's snapshot),
/// checks (the checker's notes and marks) and exports (NSF, NSFe, ROM
/// bytes, or the same refusal) exactly as the song written in that key.
#[test]
fn a_song_with_scale_plays_checks_and_exports_its_notes_moved() {
    let rows = v13();
    assert_eq!(rows.len(), 8);
    let mut bad = Vec::new();
    let mut moved_songs = 0;
    for (root, s, m) in [(9usize, scales::MINOR, Mode::Snap), (2, 2, Mode::Degrees)] {
        let k = Key::new(root as u8, &ALL[s]);
        for (name, p) in &rows {
            let mut q = p.clone();
            add_scale(&mut q.arrangement, root, s, m);
            assert!(q.arrangement.lanes.iter().all(midi::active), "{name}: setup");
            let r = baked(p, k, m);
            if r.arrangement.song_snapshot(p.target, 7) != p.arrangement.song_snapshot(p.target, 7) {
                moved_songs += 1;
            }
            let target = p.target;
            if q.arrangement.song_snapshot(target, 7) != r.arrangement.song_snapshot(target, 7) {
                bad.push(format!("{name} {}: the editor's snapshot differs", k.name()));
            }
            for t in Target::ALL {
                // The checker judges the chain's output (its own
                // `midi_effects` stays empty: the notes already are it).
                let (sq, nq) = adapter::song_of(&q.arrangement, t, p.master_db, true);
                let (sr, nr) = adapter::song_of(&r.arrangement, t, p.master_db, true);
                if sq != sr || nq != nr {
                    bad.push(format!("{name} {}: the checker's song differs under {t:?}", k.name()));
                }
                if ui::checker::check(&sq) != ui::checker::check(&sr) {
                    bad.push(format!("{name} {}: the checker's marks differ under {t:?}", k.name()));
                }
            }
            for t in [hw_export::Target::Nsf, hw_export::Target::Nsfe, hw_export::Target::Rom] {
                let meta = hw_export::meta_for("Song");
                let (x, y) = (hw_export::export(&q, t, false, &meta).map(|x| x.bytes), hw_export::export(&r, t, false, &meta).map(|x| x.bytes));
                if x != y {
                    bad.push(format!("{name} {}: the {t:?} export differs ({:?} vs {:?})", k.name(), x.as_ref().map(Vec::len), y.as_ref().map(Vec::len)));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(moved_songs >= 8, "the keys do move notes in most songs ({moved_songs} of 16)");
}
