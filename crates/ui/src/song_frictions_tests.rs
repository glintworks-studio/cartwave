//! MS6 (Run 20, the make-a-song frictions): new clips are named after their
//! part (F11), Ctrl+D on a bar of notes lands on the next bar (F18), the
//! export's result line has no engineer's fragment (F13), the getting-started
//! card sits under the lanes (F14), and a reopened beat is told in drum
//! words (the fix list's, MS5).

use crate::state::{PPQ, TICKS_PER_BAR};

const SIXTEENTH: u32 = PPQ / 4;

// F11
fn lane_named(a: &crate::state::Arrangement, name: &str) -> usize {
    a.lanes.iter().position(|l| l.name == name).unwrap_or_else(|| panic!("no {name} part"))
}

#[test]
fn a_new_clip_is_named_after_its_part() {
    use crate::new_project::{arrangement, Choice};
    let mut a = arrangement(Choice::Nes);
    for part in ["Melody", "Bass", "Drums"] {
        let lane = lane_named(&a, part);
        let id = a.add_clip(lane, 0, TICKS_PER_BAR);
        assert_eq!(a.clip(id).unwrap().name, part, "a new clip on {part}");
    }
    // A second clip on the same part: the same name, as Live shows the
    // track's name on each.
    let melody = lane_named(&a, "Melody");
    let id = a.add_clip(melody, 8 * TICKS_PER_BAR, TICKS_PER_BAR);
    assert_eq!(a.clip(id).unwrap().name, "Melody");
    // A part with no name: the voice's short name, never an empty clip name.
    a.lanes[melody].name = "  ".into();
    let id = a.add_clip(melody, 16 * TICKS_PER_BAR, TICKS_PER_BAR);
    assert_eq!(a.clip(id).unwrap().name, a.lanes[melody].short);
}

// F18
use crate::notes::{self, duplicate_len, duplicate_right, Note, RowKind};

/// Step 3.4's bar: kick on 1 and 3, snare on 2 and 4, hats on the eighths,
/// each a sixteenth long as Draw Mode writes them on the 1/16 grid: the last
/// hat ends at tick 3600, a sixteenth before bar 2.
fn beat() -> Vec<Note> {
    let mut v = Vec::new();
    let mut next = 1;
    for b in [0, 2] {
        notes::add(&mut v, &mut next, b * PPQ, SIXTEENTH, 36);
    }
    for b in [1, 3] {
        notes::add(&mut v, &mut next, b * PPQ, SIXTEENTH, 38);
    }
    for e in 0..8 {
        notes::add(&mut v, &mut next, e * PPQ / 2, SIXTEENTH, 42);
    }
    v
}

#[test]
fn ctrl_d_on_a_bar_of_drums_lands_on_the_next_bar() {
    let _poly = notes::rule_scope(true);
    let kind = RowKind::for_lane(3);
    let mut v = beat();
    assert_eq!(v.iter().map(|n| n.end()).max(), Some(TICKS_PER_BAR - SIXTEENTH), "the bar's last hit ends a sixteenth early");
    let mut next = v.len() as u32 + 1;
    let mut sel: Vec<u32> = v.iter().map(|n| n.id).collect();
    // Ctrl+A, then Ctrl+D three times (step 3.4): each copy a bar later.
    for bar in 1..4u32 {
        sel = duplicate_right(&mut v, &mut next, &sel, kind);
        let first = v.iter().filter(|n| sel.contains(&n.id)).map(|n| n.start).min();
        assert_eq!(first, Some(bar * TICKS_PER_BAR), "copy {bar} starts on bar {}", bar + 1);
    }
    assert_eq!(v.len(), 48, "12 hits a bar over 4 bars");
    for b in 0..4 {
        let in_bar = v.iter().filter(|n| n.start / TICKS_PER_BAR == b).count();
        assert_eq!(in_bar, 12, "bar {}", b + 1);
    }
}

#[test]
fn the_duplicated_range_is_a_musical_length() {
    // A sixteenth, an eighth, a beat, half a bar, a bar, then whole bars.
    assert_eq!(duplicate_len(1), SIXTEENTH);
    assert_eq!(duplicate_len(SIXTEENTH), SIXTEENTH);
    assert_eq!(duplicate_len(PPQ / 2), PPQ / 2, "two sixteenths repeat after themselves");
    assert_eq!(duplicate_len(3 * SIXTEENTH), PPQ);
    assert_eq!(duplicate_len(PPQ + 1), 2 * PPQ);
    assert_eq!(duplicate_len(TICKS_PER_BAR - SIXTEENTH), TICKS_PER_BAR);
    assert_eq!(duplicate_len(TICKS_PER_BAR), TICKS_PER_BAR);
    assert_eq!(duplicate_len(TICKS_PER_BAR + 1), 2 * TICKS_PER_BAR);
    assert_eq!(duplicate_len(3 * TICKS_PER_BAR - PPQ), 3 * TICKS_PER_BAR, "three bars stay three bars");
}

#[test]
fn ctrl_d_on_a_melody_bar_ending_mid_beat_lands_on_the_next_bar() {
    // Bar 2 of a melody: quarter notes, the last one an eighth long.
    let kind = RowKind::for_lane(0);
    let mut v = Vec::new();
    let mut next = 1;
    for (i, len) in [PPQ, PPQ, PPQ, PPQ / 2].into_iter().enumerate() {
        notes::add(&mut v, &mut next, TICKS_PER_BAR + i as u32 * PPQ, len, 60 + i as u8);
    }
    let ids: Vec<u32> = v.iter().map(|n| n.id).collect();
    let new = duplicate_right(&mut v, &mut next, &ids, kind);
    let first = v.iter().filter(|n| new.contains(&n.id)).map(|n| n.start).min();
    assert_eq!(first, Some(2 * TICKS_PER_BAR));
}

// F13
#[test]
fn the_export_line_says_nothing_about_the_default_level() {
    use crate::game_export::{loudness_gain, Loudness};
    let mix = vec![0.25f32; 4800];
    let (gain, note) = loudness_gain(&mix, 48_000, Loudness::Authentic).unwrap();
    assert_eq!(gain, 1.0);
    assert!(note.is_empty(), "the chip's own level needs no words: {note:?}");
    let (_, note) = loudness_gain(&mix, 48_000, Loudness::Peak { dbfs: -1.0 }).unwrap();
    assert!(note.starts_with("Peak level set to -1.0 dBFS") && note.ends_with('.'), "a sentence: {note:?}");
    let (_, note) = loudness_gain(&[0.0f32; 48_000], 48_000, Loudness::Lufs { lufs: -16.0, ceiling_dbtp: -1.0 }).unwrap();
    assert_eq!(note, "The song is silent: its level is unchanged.");
}

// F14
#[test]
fn the_guide_sits_under_the_lanes() {
    use crate::views::arrangement::guide_pos;
    let area = (0.0, 100.0, 1200.0, 800.0);
    let card = (600.0, 188.0);
    // Five 72 px lanes end at 460: the card starts a gap under them.
    let (x, y) = guide_pos(area, 460.0, card, 24.0);
    assert_eq!((x, y), (300.0, 484.0));
    assert!(y >= 460.0, "it covers no lane");
    // No room under the lanes: it sits on the area's bottom edge.
    let (_, y) = guide_pos(area, 700.0, card, 24.0);
    assert_eq!(y, 800.0 - 24.0 - 188.0);
    // An area shorter than the card: from its top, never above it.
    let (_, y) = guide_pos((0.0, 100.0, 1200.0, 200.0), 300.0, card, 24.0);
    assert_eq!(y, 100.0);
    // Lanes scrolled away above the area: under its top.
    let (_, y) = guide_pos(area, 40.0, card, 24.0);
    assert_eq!(y, 124.0);
}

// REOPEN
/// An NES song with a beat on Drums: kick and hat together on 1 and 3.
fn beat_project() -> crate::file::Project {
    use chip::voice::VoiceKind;
    use crate::new_project::{arrangement, Choice};
    use crate::state::Target;
    let mut p = crate::file::Project::new_legacy();
    p.target = Target::Nes2A03;
    p.arrangement = arrangement(Choice::Nes);
    let a = &mut p.arrangement;
    let drums = lane_named(a, "Drums");
    assert_eq!(a.lanes[drums].voice, VoiceKind::Noise);
    let id = a.add_clip(drums, 0, TICKS_PER_BAR);
    let _poly = notes::rule_scope(true);
    let c = a.clip_mut(id).unwrap();
    let mut next = c.next_note_id;
    for b in [0, 2] {
        notes::add(&mut c.notes, &mut next, b * PPQ, SIXTEENTH, 36);
        notes::add(&mut c.notes, &mut next, b * PPQ, SIXTEENTH, 42);
    }
    c.next_note_id = next;
    p
}

#[test]
fn a_reopened_beat_is_told_in_drum_words() {
    use crate::reopen::{message, Kept};
    let p = beat_project();
    let k = Kept::of_project(&p);
    assert_eq!((k.chords, k.hits), (0, 1), "one beat with hits together, no chords: {k:?}");
    let m = message("song.cartwave", &k);
    assert_eq!(m, "Opened song.cartwave. Nothing was changed: 1 beat with hits at the same time (the NES plays one) is kept and marked.");
    assert!(!m.contains("chord"));
}
