//! Chord (DC6): the note rewrite on its own, through the app's MIDI chain
//! (`devices::midi::rewrite`, the one the editor, the checker and the
//! exports read).

use super::*;
use crate::automation::{AutoOwner, Envelope, Pt};
use crate::checker::Note;
use crate::devices::{midi, Kind, MidiKind};
use crate::params::DeviceParamId;
use crate::state::Arrangement;

const CHORD: Kind = Kind::Midi(MidiKind::Chord);

/// A new project with a Chord on track 0; the track's owner and the
/// device's id.
fn with_chord(shifts: &[(usize, f32)]) -> (Arrangement, AutoOwner, u32) {
    let mut a = Arrangement::new_project();
    let t = AutoOwner::Track(a.lanes[0].id);
    let id = a.add_device(t, CHORD, None).unwrap();
    for &(s, v) in shifts {
        assert!(a.set_device_param(t, id, on_param(s), 1.0));
        a.set_device_param(t, id, shift_param(s), v); // false when already `v` (0)
    }
    (a, t, id)
}

fn notes() -> Vec<Note> {
    [(0u64, 60u8, Some(12u8)), (480, 64, None), (960, 67, Some(15))]
        .iter()
        .map(|&(start, p, v)| {
            let mut n = Note::new(start, 240, p);
            n.volume = v;
            n
        })
        .collect()
}

#[test]
fn the_table_is_six_shifts_and_level() {
    let p = CHORD.params();
    assert_eq!(p.len(), 2 * SHIFTS + 1);
    for s in 0..SHIFTS {
        assert_eq!(p[on_param(s)].key, format!("shift_{}_on", s + 1));
        assert_eq!(p[shift_param(s)].key, format!("shift_{}", s + 1));
    }
    assert_eq!(p[LEVEL].key, "level");
}

/// A new Chord (every shift off) changes nothing: the written notes, in
/// their order, none made by the device.
#[test]
fn a_new_chord_changes_nothing() {
    let (a, ..) = with_chord(&[]);
    let w = notes();
    let out = midi::rewrite(&a, 0, &w);
    assert_eq!(out.len(), w.len());
    for (i, (o, n)) in out.iter().zip(&w).enumerate() {
        assert_eq!((o.note, o.source, o.made_by), (*n, i, None));
    }
}

/// +4 and +7: a major triad on every note. The added notes come first at
/// the note's start, then the written note itself (so a console channel,
/// which keeps the last note on one start, plays what was written); each
/// added note names its written note and the Chord, with the same start,
/// length and (at Level 100 %) volume.
#[test]
fn plus_four_and_seven_make_a_major_triad_on_every_note() {
    let (a, _, id) = with_chord(&[(0, 4.0), (1, 7.0)]);
    let w = notes();
    let out = midi::rewrite(&a, 0, &w);
    assert_eq!(out.len(), 3 * w.len());
    for (i, n) in w.iter().enumerate() {
        let three = &out[3 * i..3 * i + 3];
        let pitches: Vec<u8> = three.iter().map(|c| c.note.pitch).collect();
        assert_eq!(pitches, [n.pitch + 4, n.pitch + 7, n.pitch]);
        for c in three {
            assert_eq!(c.source, i);
            assert_eq!(Note { pitch: n.pitch, ..c.note }, *n, "only the pitch differs");
        }
        assert_eq!([three[0].made_by, three[1].made_by, three[2].made_by], [Some(id), Some(id), None]);
    }
}

/// Negative shifts, all six on, shift order kept.
#[test]
fn six_shifts_in_shift_order_down_and_up() {
    let (a, ..) = with_chord(&[(0, -12.0), (1, 3.0), (2, -5.0), (3, 10.0), (4, 36.0), (5, -36.0)]);
    let out = midi::rewrite(&a, 0, &[Note::new(0, 100, 60)]);
    let pitches: Vec<u8> = out.iter().map(|c| c.note.pitch).collect();
    assert_eq!(pitches, [48, 63, 55, 70, 96, 24, 60]);
}

/// A pitch sounds once: a shift on 0 (the note itself) and a second shift
/// on a pitch another already plays add nothing (Live: the second is
/// deactivated). A shift that is off adds nothing.
#[test]
fn a_pitch_sounds_once_and_an_off_shift_adds_nothing() {
    let (mut a, t, id) = with_chord(&[(0, 7.0), (1, 0.0), (2, 7.0), (3, 12.0)]);
    let w = [Note::new(0, 100, 60)];
    let pitches = |a: &Arrangement| midi::rewrite(a, 0, &w).iter().map(|c| c.note.pitch).collect::<Vec<_>>();
    assert_eq!(pitches(&a), [67, 72, 60]);
    assert!(a.set_device_param(t, id, on_param(3), 0.0));
    assert_eq!(pitches(&a), [67, 60]);
    // A value on a shift that is off is kept, never played.
    assert!(a.set_device_param(t, id, shift_param(4), 5.0));
    assert_eq!(pitches(&a), [67, 60]);
}

/// A pitch outside MIDI's 0-127 is not played (the written note is).
#[test]
fn pitches_outside_0_to_127_are_left_out() {
    let (a, ..) = with_chord(&[(0, 12.0), (1, -12.0)]);
    let out = midi::rewrite(&a, 0, &[Note::new(0, 100, 120), Note::new(100, 100, 5), Note::new(200, 100, 115)]);
    let pitches: Vec<u8> = out.iter().map(|c| c.note.pitch).collect();
    assert_eq!(pitches, [108, 120, 17, 5, 127, 103, 115]);
}

/// Level sets the added notes' volume relative to the written note's
/// (rounded, 0-15); a note with no volume of its own starts from the
/// track's Volume control. The written note keeps its own. At 100 % the
/// added notes keep the volume exactly as written (`None` stays `None`).
#[test]
fn level_scales_the_added_notes_only() {
    let (mut a, t, id) = with_chord(&[(0, 4.0)]);
    let w = notes();
    let vols = |a: &Arrangement| midi::rewrite(a, 0, &w).iter().map(|c| c.note.volume).collect::<Vec<_>>();
    assert_eq!(vols(&a), [Some(12), Some(12), None, None, Some(15), Some(15)]);
    assert!(a.set_device_param(t, id, LEVEL, 50.0));
    let track = a.lanes[0].params[chip::driver::ParamId::Volume as usize];
    let half_track = ((track.clamp(0, 15) as f32) * 0.5).round() as u8;
    assert_eq!(vols(&a), [Some(6), Some(12), Some(half_track), None, Some(8), Some(15)]);
    assert!(a.set_device_param(t, id, LEVEL, 1.0));
    assert_eq!(vols(&a), [Some(0), Some(12), Some(0), None, Some(0), Some(15)], "1 %: added, rounded to 0");
}

/// Level 0 % (what the card shows as "0 %": under 0.5) adds no notes
/// (d-2026-12-10-36): the written notes as they are, none made by the
/// Chord; also when Level's envelope reaches 0 at a note.
#[test]
fn level_zero_adds_no_notes() {
    let (mut a, t, id) = with_chord(&[(0, 4.0), (1, 7.0)]);
    let w = notes();
    for level in [0.0, 0.4] {
        assert!(a.set_device_param(t, id, LEVEL, level));
        let out = midi::rewrite(&a, 0, &w);
        let got: Vec<_> = out.iter().map(|c| (c.note, c.source, c.made_by)).collect();
        let want: Vec<_> = w.iter().enumerate().map(|(i, n)| (*n, i, None)).collect();
        assert_eq!(got, want, "Level {level}");
    }
    assert!(a.set_device_param(t, id, LEVEL, 100.0));
    // Level automated: 100 % until tick 480, 0 % from there.
    let key = (t, DeviceParamId { kind: CHORD, device: id, param: Some(LEVEL) }.id().to_string());
    *a.automation.edit(&key) = Envelope::new(vec![Pt::new(0, 100.0), Pt::new(479, 100.0), Pt::new(480, 0.0)]);
    let made: Vec<u64> = midi::rewrite(&a, 0, &w).iter().filter(|c| c.made_by.is_some()).map(|c| c.note.start).collect();
    assert_eq!(made, [0, 0], "only the first note, before Level reaches 0");
}

/// Automation is read at each note's start and held (device-chain spec
/// §3, §6): a shift's envelope changes the chord from that note on, and
/// Device On automated off adds nothing at the notes it covers.
#[test]
fn automation_is_read_at_each_notes_start() {
    let (mut a, t, id) = with_chord(&[(0, 4.0)]);
    let key = |param| (t, DeviceParamId { kind: CHORD, device: id, param }.id().to_string());
    let env = |pts: &[(u32, f32)]| Envelope::new(pts.iter().map(|&(t, v)| Pt::new(t, v)).collect());
    // Shift 1: +4 until tick 480, +3 from there.
    *a.automation.edit(&key(Some(shift_param(0)))) = env(&[(0, 4.0), (479, 4.0), (480, 3.0)]);
    let w = notes();
    let firsts = |a: &Arrangement| {
        let out = midi::rewrite(a, 0, &w);
        out.iter().filter(|c| c.made_by.is_some()).map(|c| c.note.pitch).collect::<Vec<_>>()
    };
    assert_eq!(firsts(&a), [64, 67, 70]);
    // Device On off from tick 900: the third note gets no chord.
    *a.automation.edit(&key(None)) = env(&[(0, 1.0), (899, 1.0), (900, 0.0)]);
    assert_eq!(firsts(&a), [64, 67]);
}

/// Chord then Scale: the Scale moves the added notes too (chain order);
/// Scale then Chord: the chord is built on the moved note.
#[test]
fn it_runs_in_chain_order() {
    let (mut a, t, _) = with_chord(&[(0, 4.0)]);
    let scale = a.add_device(t, Kind::Midi(MidiKind::Scale), None).unwrap();
    a.set_device_param(t, scale, 1, crate::scales::MINOR as f32); // C minor
    let w = [Note::new(0, 100, 60)];
    let pitches = |a: &Arrangement| midi::rewrite(a, 0, &w).iter().map(|c| c.note.pitch).collect::<Vec<_>>();
    // E (64) is not in C minor: the nearer pitch, the lower on a tie: Eb.
    assert_eq!(pitches(&a), [63, 60]);
    // The same two the other way round: C stays C, then +4 is E.
    let mut b = Arrangement::new_project();
    let tb = AutoOwner::Track(b.lanes[0].id);
    let s = b.add_device(tb, Kind::Midi(MidiKind::Scale), None).unwrap();
    b.set_device_param(tb, s, 1, crate::scales::MINOR as f32);
    let c = b.add_device(tb, CHORD, None).unwrap();
    b.set_device_param(tb, c, on_param(0), 1.0);
    b.set_device_param(tb, c, shift_param(0), 4.0);
    assert_eq!(pitches(&b), [64, 60]);
}
