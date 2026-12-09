//! MS5 (make-a-song friction F5): an ordinary beat on the Drums part (a kick
//! and a hat on the same step) is not "chords". The noise voice plays one
//! drum at a time, so the fix list says so in drum words, as one row for the
//! part, and its default fix keeps the lower drum on each step (the kick and
//! snare over the hat, as NES drum writing does), so no step goes silent.
//! Listen plays that fix; the song changes only on Apply.

use chip::voice::VoiceKind;
use ui::checker::adapter::check_project;
use ui::fixes::{self, Choice, Kind, Row};
use ui::nes_marks;
use ui::notes::Note;
use ui::parts::{Role, Side};
use ui::state::{Arrangement, Target, TICKS_PER_BAR};

// The legacy layout's eight parts each have a voice with the extra chip.
const T: Target = Target::FamicomVrc6;
const BPM: f32 = 120.0;
/// The legacy layout's Drums part (on the noise voice).
const DRUMS: usize = 3;
const MELODY: usize = 0;

// The Punchy Noise Kit's rows: kick below snare below hat.
const KICK: u8 = 44;
const SNARE: u8 = 60;
const HAT: u8 = 76;

fn note(id: u32, start: u32, len: u32, pitch: u8) -> Note {
    Note { id, start, len, pitch, volume: None, fx: Default::default() }
}

/// One bar of an ordinary beat, written as a person draws it in the piano
/// roll: kick on 1 and 3, snare on 2 and 4 (quarters), a hat on every
/// eighth (so a hat sounds with every kick and snare).
fn beat_bar() -> Vec<Note> {
    let mut v = Vec::new();
    let mut id = 1;
    for beat in 0..4u32 {
        v.push(note(id, beat * 960, 480, if beat % 2 == 0 { KICK } else { SNARE }));
        id += 1;
    }
    for e in 0..8u32 {
        v.push(note(id, e * 480, 240, HAT));
        id += 1;
    }
    v
}

/// The beat on the Drums part, `bars` one-bar clips from bar 1.
fn song(bars: u32) -> (Arrangement, Vec<u32>) {
    let mut a = Arrangement::empty();
    assert_eq!(a.lanes[DRUMS].voice, VoiceKind::Noise, "the legacy layout's Drums part is on the noise voice");
    // A new NES project's Drums part has its role (the legacy layout's none).
    a.lanes[DRUMS].role = Some(Role::Drums);
    a.lanes[DRUMS].name = "Drums".into();
    let mut ids = Vec::new();
    for bar in 0..bars {
        let id = a.add_clip(DRUMS, bar * TICKS_PER_BAR, TICKS_PER_BAR);
        let c = a.clip_mut(id).unwrap();
        c.notes = beat_bar();
        c.next_note_id = c.notes.len() as u32 + 1;
        ids.push(id);
    }
    (a, ids)
}

fn rows(a: &Arrangement) -> Vec<Row> {
    fixes::rows(a, &check_project(a, T, 0.0, false))
}

fn drums_row(a: &Arrangement) -> Row {
    let id = a.lanes[DRUMS].id;
    let list = rows(a);
    let mine: Vec<&Row> = list.iter().filter(|r| r.key.0 == id).collect();
    assert_eq!(mine.len(), 1, "one row for the Drums part: {list:#?}");
    mine[0].clone()
}

/// What sounds on each step: (start, pitch) of the notes, in time order.
fn steps(a: &Arrangement, ids: &[u32]) -> Vec<(u32, u8)> {
    let mut v: Vec<(u32, u8)> = ids.iter().flat_map(|&id| {
        let c = a.clip(id).unwrap();
        c.notes.iter().map(move |n| (c.start_ticks + n.start, n.pitch)).collect::<Vec<_>>()
    }).collect();
    v.sort_unstable();
    v
}

/// The beat the fix should leave: the kick or snare on each beat, the hat
/// on the off-beats; every eighth still has its hit.
fn kept_beat(bars: u32) -> Vec<(u32, u8)> {
    let mut v = Vec::new();
    for bar in 0..bars {
        for e in 0..8u32 {
            let p = match e {
                0 | 4 => KICK,
                2 | 6 => SNARE,
                _ => HAT,
            };
            v.push((bar * TICKS_PER_BAR + e * 480, p));
        }
    }
    v
}

/// The row reads in drum words, not chords, and counts as one thing for the
/// part however many steps have two hits.
#[test]
fn a_beat_is_one_row_in_drum_words() {
    let (a, _) = song(8);
    let r = drums_row(&a);
    assert_eq!(r.key.1, Kind::Hits);
    assert_eq!(r.part, "Drums");
    assert_eq!(r.count, 1, "one thing for the part");
    assert_eq!(r.place, "the beat, bars 1 to 8");
    assert_eq!(r.says, "Hits at the same time, like a kick and a hat: the NES plays one drum at a time.");
    for w in r.words() {
        let low = w.to_lowercase();
        assert!(!low.contains("chord") && !low.contains("note"), "drum words only: {w:?}");
    }
    assert_eq!(fixes::title(rows(&a).len()), "1 thing sounds different on the NES");
}

/// The default keeps the lower drum (kick and snare before the hat), with the
/// other way as the second choice; no arpeggio for drums.
#[test]
fn the_default_keeps_the_kick_and_snare() {
    let (a, _) = song(1);
    let r = drums_row(&a);
    assert_eq!(a.lanes[DRUMS].role, Some(Role::Drums));
    assert_eq!(r.choices, vec![Choice::KeepBottom, Choice::KeepTop]);
    assert_eq!(r.chosen(None), Some(Choice::KeepBottom));
    assert_eq!(r.label(Choice::KeepBottom), "Keep the lower drum (the kick and snare before the hat)");
    assert_eq!(r.label(Choice::KeepTop), "Keep the higher drum (the hat)");
    assert_eq!(r.why, "Drums: the kick and snare keep the beat");
    assert_eq!(r.listening(Choice::KeepBottom), "Listening to the fix: Drums keeping the lower drum. Nothing has changed yet.");
    assert_eq!(r.place, "the beat, bar 1");
    assert_eq!(r.applied(Choice::KeepBottom), "Fixed: Drums, the beat, bar 1: kept the lower drum. Your original is kept (right-click the part).");
}

/// Applying the default: one drum per step, the kick or snare where they
/// were written, the hat on the off-beats; no step goes silent, and the
/// row leaves the list.
#[test]
fn applying_the_default_keeps_every_step() {
    let (mut a, ids) = song(4);
    let r = drums_row(&a);
    assert!(fixes::apply(&mut a, &r, Choice::KeepBottom, BPM));
    assert_eq!(steps(&a, &ids), kept_beat(4));
    // Each hit lasts until the next: nothing overlaps.
    for &id in &ids {
        let c = a.clip(id).unwrap();
        for w in c.notes.windows(2) {
            assert!(w[0].start + w[0].len <= w[1].start, "{:?}", c.notes);
        }
    }
    assert!(rows(&a).iter().all(|r| r.key.1 != Kind::Hits), "{:#?}", rows(&a));
    assert!(a.lanes[DRUMS].original.is_some(), "the original is kept");
}

/// Listen plays the same fix on a copy; the song itself is unchanged.
#[test]
fn listen_plays_the_kept_beat_and_changes_nothing() {
    let (a, ids) = song(2);
    let before = steps(&a, &ids);
    let r = drums_row(&a);
    let heard = fixes::preview(&a, &r, r.chosen(None).unwrap(), BPM);
    assert_eq!(steps(&heard, &ids), kept_beat(2));
    assert_eq!(steps(&a, &ids), before);
}

/// The amber tag on the clip says it in drum words too.
#[test]
fn the_clip_tag_is_in_drum_words() {
    let (a, ids) = song(2);
    let c = check_project(&a, T, 0.0, true);
    let m = nes_marks::of(&a, &c, T, Side::Nes);
    let t = m.tags.iter().find(|t| t.lane == DRUMS).expect("a tag on the Drums part");
    assert_eq!((t.clip, t.at), (ids[0], 0));
    assert_eq!(t.text, "Hits at the same time: the NES plays one");
    assert_eq!(t.key.1, Kind::Hits);
}

/// Chords on a melodic part are still chords (unchanged).
#[test]
fn a_melody_chord_is_still_a_chord() {
    let (mut a, _) = song(1);
    let id = a.add_clip(MELODY, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(1, 0, 480, 60), note(2, 0, 480, 64)];
    c.next_note_id = 3;
    let list = rows(&a);
    let kinds: Vec<Kind> = list.iter().map(|r| r.key.1).collect();
    assert_eq!(kinds, vec![Kind::Chord, Kind::Hits], "{list:#?}");
    assert_eq!(list[0].label(Choice::KeepTop), "Keep the top note");
}

/// Apply all fixes the beat with its default too.
#[test]
fn apply_all_keeps_the_beat() {
    let (mut a, ids) = song(2);
    let list = rows(&a);
    assert_eq!(fixes::apply_all(&mut a, &list, &|_| None, BPM), 1);
    assert_eq!(steps(&a, &ids), kept_beat(2));
}
