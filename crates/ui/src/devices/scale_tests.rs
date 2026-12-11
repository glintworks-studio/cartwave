//! The Scale device (DC7): its table is the shared list, Snap is
//! `scales::nearest`, Degrees re-keys, drum rows pass, one note in, one out.

use super::*;
use crate::checker::Note;
use crate::devices::{Kind, MidiKind};
use crate::scales::{ALL, CHROMATIC, MAJOR, MINOR};

const SCALE_KIND: Kind = Kind::Midi(MidiKind::Scale);

fn device(root: usize, scale: usize, m: Mode) -> Device {
    let mut d = Device::new(1, SCALE_KIND);
    assert!(d.set(ROOT, root as f32) || root == 0);
    assert!(d.set(SCALE, scale as f32) || scale == 0);
    assert!(d.set(MODE, if m == Mode::Degrees { 1.0 } else { 0.0 }) || m == Mode::Snap);
    d
}

#[test]
fn the_table_is_the_shared_list() {
    assert_eq!(SCALE_KIND.param_index("root"), Some(ROOT));
    assert_eq!(SCALE_KIND.param_index("scale"), Some(SCALE));
    assert_eq!(SCALE_KIND.param_index("mode"), Some(MODE));
    assert_eq!(SCALES.len(), 14);
    for (c, s) in SCALES.iter().zip(&ALL) {
        assert_eq!((c.key, c.name), (s.key, s.name));
    }
    let roots: Vec<&str> = ROOTS.iter().map(|r| r.key).collect();
    assert_eq!(roots, ["c", "c#", "d", "d#", "e", "f", "f#", "g", "g#", "a", "a#", "b"], "DC1's file keys kept");
    // DC1's twelve keep their places (saved by key, but the index is the
    // value a device holds).
    let dc1 = ["major", "minor", "dorian", "phrygian", "lydian", "mixolydian", "locrian", "harmonic_minor", "melodic_minor", "major_pentatonic", "minor_pentatonic", "blues"];
    for (i, k) in dc1.iter().enumerate() {
        assert_eq!(SCALES[i].key, *k);
    }
    // Defaults: C, Major, Snap.
    let d = Device::new(1, SCALE_KIND);
    assert_eq!(key(&d), scales::Key::new(0, &ALL[MAJOR]));
    assert_eq!(mode(&d), Mode::Snap);
}

#[test]
fn snap_is_nearest_for_every_root_scale_and_pitch() {
    for r in 0..12 {
        for (s, sc) in ALL.iter().enumerate() {
            let d = device(r, s, Mode::Snap);
            let k = key(&d);
            assert_eq!(k, scales::Key::new(r as u8, sc));
            for p in 0..=127u8 {
                assert_eq!(play(k, mode(&d), p), scales::nearest(k, p));
            }
        }
    }
}

/// Degrees: white keys from C are degrees; worked cases.
#[test]
fn degrees_rekeys_white_keys() {
    let k = |r: u8, s: usize| scales::Key::new(r, &ALL[s]);
    // C major in C major: the white keys stay; a black key reads as the
    // white key below it (a tie).
    for p in 0..=127u8 {
        let want = scales::nearest(k(0, MAJOR), p);
        assert_eq!(degrees(k(0, MAJOR), p), want, "{p}");
    }
    // C D E F G A B (C4 …) in A Minor: A B C D E F G, from A4 (root above C
    // in the same octave).
    let white = [60u8, 62, 64, 65, 67, 69, 71];
    let a_minor: Vec<u8> = white.iter().map(|&p| degrees(k(9, MINOR), p)).collect();
    assert_eq!(a_minor, [69, 71, 72, 74, 76, 77, 79]);
    // In D Dorian: D E F G A B C.
    let d_dorian: Vec<u8> = white.iter().map(|&p| degrees(k(2, 2), p)).collect();
    assert_eq!(d_dorian, [62, 64, 65, 67, 69, 71, 72]);
    // In C Lydian: F (degree 4) becomes F#.
    assert_eq!(degrees(k(0, 4), 65), 66);
    // A five-note scale: the major degree's interval, snapped (C major
    // pentatonic: F → E, B → C above).
    let pent: Vec<u8> = white.iter().map(|&p| degrees(k(0, 9), p)).collect();
    assert_eq!(pent, [60, 62, 64, 64, 67, 69, 72]);
    // Chromatic: the white keys moved by the root.
    let g_chrom: Vec<u8> = white.iter().map(|&p| degrees(k(7, CHROMATIC), p)).collect();
    assert_eq!(g_chrom, [67, 69, 71, 72, 74, 76, 78]);
    // Every key, every pitch: the result is in the key and within 0-127; an
    // octave up in (well inside the range) is an octave up out.
    for r in 0..12u8 {
        for s in 0..ALL.len() {
            let kk = k(r, s);
            for p in 0..=127u8 {
                let o = degrees(kk, p);
                assert!(o <= 127 && scales::contains(kk, o), "{} {p} → {o}", kk.name());
                if (12..=90).contains(&p) {
                    assert_eq!(degrees(kk, p + 12), o + 12, "{} {p}", kk.name());
                }
            }
        }
    }
    // The top: B9 doesn't exist; G9 (127) in B major is degree 4 of octave
    // 10 → F#10 would be 150: drops to F#9 (126).
    assert_eq!(degrees(k(11, MAJOR), 127), 126);
}

fn notes() -> Vec<ChainNote> {
    (0..=127u8)
        .enumerate()
        .map(|(i, p)| {
            let mut n = Note::new(i as u64 * 10, 7, p);
            n.volume = Some((i % 16) as u8);
            ChainNote { note: n, source: i, made_by: if i % 5 == 0 { Some(9) } else { None } }
        })
        .collect()
}

/// One note in, one note out: only the pitch changes; the source, the
/// maker, the time, the length and the volume stay.
#[test]
fn one_note_in_one_note_out() {
    let lane = crate::state::Arrangement::new_project().lanes[0].clone();
    assert!(!drum_rows(&lane));
    for m in [Mode::Snap, Mode::Degrees] {
        let d = device(9, MINOR, m);
        let before = notes();
        let after = run(&d, Some(&lane), before.clone());
        assert_eq!(after.len(), before.len());
        for (a, b) in after.iter().zip(&before) {
            assert_eq!((a.source, a.made_by, a.note.start, a.note.len, a.note.volume, a.note.sample), (b.source, b.made_by, b.note.start, b.note.len, b.note.volume, b.note.sample));
            assert_eq!(a.note.pitch, play(key(&d), m, b.note.pitch));
        }
        assert!(after.iter().zip(&before).any(|(a, b)| a.note.pitch != b.note.pitch), "it does move notes");
    }
}

/// Noise and DPCM parts: their rows are drums and samples, not notes.
#[test]
fn drum_and_sample_rows_pass_through() {
    // The legacy eight locked lanes: one noise, one DPCM; and a new
    // project's studio Noise track.
    let a = crate::state::Arrangement::empty();
    let b = crate::state::Arrangement::new_project();
    let drums: Vec<&Lane> = a.lanes.iter().chain(&b.lanes).filter(|l| matches!(RowKind::for_lane(l.layout_chan().0), RowKind::Noise | RowKind::Dpcm)).collect();
    assert_eq!(drums.len(), 3, "noise and DPCM locked, a studio Noise track");
    let pitched = a.lanes.iter().chain(&b.lanes).filter(|l| !drum_rows(l)).count();
    assert_eq!(pitched, 6 + 3);
    for l in drums {
        assert!(drum_rows(l));
        let d = device(9, MINOR, Mode::Snap);
        assert_eq!(run(&d, Some(l), notes()), notes(), "{}", l.name);
    }
}
