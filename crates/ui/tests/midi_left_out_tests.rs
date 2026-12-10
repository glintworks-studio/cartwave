//! What a MIDI import leaves out, in the status line's words (RT2, owner
//! decision d-2026-12-10-11): the tempo changes after the first (a song has
//! one tempo) and the notes past bar `MAX_SONG_BARS`, the end of a song. File ▸
//! New from MIDI File… and File ▸ Import ▸ MIDI File… (and a drop) both say it.

mod common;
use common::*;
use ui::midi;
use ui::midi_tracks::left_out;
use ui::state::Target;

/// A file whose notes all fit, with one tempo.
fn plain() -> Vec<u8> {
    smf(1, 480, &[trk(&[(0, tempo(120.0))]), trk(&melody(0, &[(0, 480, 60)]))])
}

/// Three tempo events, and one note 40 maximal deltas (~10^11 ticks) later.
fn lossy() -> Vec<u8> {
    let t0 = trk(&[(0, tempo(100.0)), (480, tempo(160.0)), (480, tempo(80.0))]);
    let mut ev: Vec<(u32, Vec<u8>)> = vec![(0, vec![0x90, 60, 100]), (96, vec![0x80, 60, 0])];
    for _ in 0..40 {
        ev.push((0x0FFF_FFFF, vec![0xB0, 7, 100]));
    }
    ev.push((0, vec![0x90, 62, 100]));
    ev.push((96, vec![0x80, 62, 0]));
    smf(1, 96, &[t0, trk(&ev)])
}

#[test]
fn nothing_left_out_says_nothing() {
    let song = midi::parse(&plain()).unwrap();
    assert_eq!(left_out(&song, true), "");
    assert_eq!(left_out(&song, false), "");
    let (_, report) = ui::voices::project_from_midi(&song, Target::Nes2A03).unwrap();
    assert!(!report.contains("ignored") && !report.contains("dropped"), "{report}");
}

#[test]
fn a_new_song_says_its_tempo_changes_and_dropped_notes() {
    let song = midi::parse(&lossy()).unwrap();
    assert_eq!(
        left_out(&song, true),
        "2 tempo changes ignored (the song keeps the first tempo); 1 note past bar 9999, the end of a song, dropped"
    );
    let (p, report) = ui::voices::project_from_midi(&song, Target::Nes2A03).unwrap();
    assert!(report.ends_with(&left_out(&song, true)), "{report}");
    assert_eq!(p.arrangement.clips.iter().map(|c| c.notes.len()).sum::<usize>(), 1);
}

#[test]
fn an_import_into_a_song_says_the_song_keeps_its_tempo() {
    let song = midi::parse(&lossy()).unwrap();
    assert_eq!(
        left_out(&song, false),
        "2 tempo changes ignored (the song keeps its own tempo); 1 note past bar 9999, the end of a song, dropped"
    );
}

#[test]
fn one_tempo_change_and_many_notes_read_right() {
    let t0 = trk(&[(0, tempo(100.0)), (480, tempo(160.0))]);
    let song = midi::parse(&smf(1, 480, &[t0, trk(&melody(0, &[(0, 480, 60)]))])).unwrap();
    assert_eq!(left_out(&song, true), "1 tempo change ignored (the song keeps the first tempo)");
}
