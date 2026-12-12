//! MIDI meter in and out (MT6, batch 5 spec §2.6, Q7 a, d-2026-12-10-22):
//! the reader collects time signature events (0x58) into the file's meter
//! map; a new song from a MIDI file takes that map (its whole-bar trim and
//! its loop count the file's bars); an import into an open song keeps the
//! song's map and the status line says what of the file's wasn't used; the
//! export writes the song's map. A 4/4 song with no changes exports the
//! same bytes as before.

mod common;
use common::*;
use ui::file::Project;
use ui::midi::{self, Unused};
use ui::midi_export::{self, Notes};
use ui::midi_tracks::{left_out, left_out_in, plan_in, with_left_out};
use ui::state::meter::Change;
use ui::state::{MeterMap, Sig, Target, MAX_SONG_BARS, MAX_SONG_TICKS};
use ui::voices::project_from_midi;

/// A time signature event: `num` over 2^`pow`, 24 clocks, 8 32nds.
fn ts(num: u8, pow: u8) -> Vec<u8> {
    vec![0xFF, 0x58, 0x04, num, pow, 24, 8]
}

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

fn change(tick: u32, n: u8, d: u8) -> Change {
    Change { tick, sig: sig(n, d) }
}

/// A one-note melody track on channel 0 at 96 PPQ: a note every quarter
/// for `n` quarters.
fn quarters(n: u32) -> Vec<(u32, Vec<u8>)> {
    let steps: Vec<(u32, u32, u8)> = (0..n).map(|i| (0, 96, 60 + (i % 12) as u8)).collect();
    melody(0, &steps)
}

/// At 96 PPQ: track 0 holds `meter` (delta, event) and a 120 BPM tempo;
/// track 1 the melody.
fn file_with(meter: &[(u32, Vec<u8>)], notes: u32) -> Vec<u8> {
    let mut t0 = vec![(0, tempo(120.0))];
    t0.extend(meter.iter().cloned());
    smf(1, 96, &[trk(&t0), trk(&quarters(notes))])
}

// ───────────────────────── Reading ─────────────────────────

#[test]
fn a_file_with_no_time_signature_is_4_4() {
    let song = midi::parse(&file_with(&[], 8)).unwrap();
    assert!(song.time_signatures.is_empty());
    assert!(song.meter().is_four_four());
    assert!(song.unused().is_empty());
}

#[test]
fn one_time_signature_at_tick_0_is_the_songs() {
    let song = midi::parse(&file_with(&[(0, ts(3, 2))], 8)).unwrap();
    assert_eq!(song.time_signatures, [(0, 3, 2)]);
    assert_eq!(song.meter(), MeterMap::new(sig(3, 4), vec![]));
}

#[test]
fn three_events_on_two_tracks_make_the_map_with_its_short_bar() {
    // 96 PPQ: 3/4 at 0; 7/8 at quarter 12 (bar 5); 4/4 on the melody's track
    // at quarter 21.5 (inside the 7/8's third bar: a short bar).
    let t0 = trk(&[(0, tempo(120.0)), (0, ts(3, 2)), (12 * 96, ts(7, 3))]);
    let mut t1 = quarters(4);
    t1.insert(0, (0, name("Tune")));
    t1.push((21 * 96 + 48 - 4 * 96, ts(4, 2)));
    let song = midi::parse(&smf(1, 96, &[t0, trk(&t1)])).unwrap();
    // In song ticks (960 PPQ), track by track.
    assert_eq!(song.time_signatures, [(0, 3, 2), (12 * 960, 7, 3), (21 * 960 + 480, 4, 2)]);
    let m = song.meter();
    assert_eq!(m, MeterMap::new(sig(3, 4), vec![change(11520, 7, 8), change(20640, 4, 4)]));
    assert_eq!(m.bar_at(11520).number, 5);
    let short = m.short_bars();
    assert_eq!(short.len(), 1);
    assert_eq!((short[0].number, short[0].len), (7, 2400));
    assert_eq!(m.bar_at(20640).number, 8);
}

#[test]
fn of_two_at_one_tick_the_later_in_the_file_wins() {
    // In one track, and across tracks (the later track's).
    let t0 = trk(&[(0, ts(3, 2)), (0, ts(5, 2)), (960, ts(6, 3))]);
    let t1 = trk(&[(960, ts(7, 3))]);
    let song = midi::parse(&smf(1, 96, &[t0, t1])).unwrap();
    assert_eq!(song.meter(), MeterMap::new(sig(5, 4), vec![change(9600, 7, 8)]));
}

#[test]
fn an_unsupported_denominator_is_left_out() {
    // 7/32 at tick 0 and 3/4 later: the song stays 4/4 until the 3/4.
    let song = midi::parse(&file_with(&[(0, ts(7, 5)), (4 * 96, ts(3, 2))], 8)).unwrap();
    assert_eq!(song.meter(), MeterMap::new(Sig::FOUR_FOUR, vec![change(3840, 3, 4)]));
    assert_eq!(song.unused(), [Unused::Signature(7, 5)]);
    // A numerator of 0 is no signature either; a huge power is said as one.
    let song = midi::parse(&file_with(&[(0, ts(0, 2)), (0, ts(3, 200))], 4)).unwrap();
    assert!(song.meter().is_four_four());
    assert_eq!(song.unused(), [Unused::Signature(0, 2), Unused::Signature(3, 200)]);
    assert_eq!(Unused::text(3, 200), "3/2^200");
    assert_eq!(Unused::text(7, 5), "7/32");
}

#[test]
fn a_change_past_the_end_of_a_song_is_left_out() {
    let past = MAX_SONG_TICKS / 10 + 96; // at 96 PPQ: past the end in song ticks
    let song = midi::parse(&file_with(&[(0, ts(3, 2)), (past, ts(4, 2))], 4)).unwrap();
    assert_eq!(song.meter(), MeterMap::new(sig(3, 4), vec![]));
    assert_eq!(song.unused(), [Unused::PastEnd]);
}

// ───────────────────────── New from MIDI File ─────────────────────────

#[test]
fn a_new_song_takes_the_files_meter_and_counts_its_bars() {
    // 3/4: 7 quarters end inside bar 3 (ticks 5760..8640).
    let song = midi::parse(&file_with(&[(0, ts(3, 2))], 7)).unwrap();
    let (p, report) = project_from_midi(&song, Target::Nes2A03).unwrap();
    assert_eq!(p.arrangement.meter, MeterMap::new(sig(3, 4), vec![]));
    let c = &p.arrangement.clips[0];
    // The clip and the loop end on the 3/4 bar line after the last note
    // (before MT6: the 4/4 one, 2 × 3840 = 7680).
    assert_eq!((c.start_ticks, c.len_ticks), (0, 3 * 2880));
    assert_eq!(p.loop_end_ticks, 3 * 2880);
    assert!(!report.contains("time signature"), "{report}");
}

#[test]
fn a_4_4_file_makes_the_same_song_as_before() {
    for meter in [vec![(0, ts(4, 2))], vec![]] {
        let song = midi::parse(&file_with(&meter, 7)).unwrap();
        let (p, _) = project_from_midi(&song, Target::Nes2A03).unwrap();
        assert!(p.arrangement.meter.is_four_four());
        let c = &p.arrangement.clips[0];
        assert_eq!((c.start_ticks, c.len_ticks), (0, 2 * 3840));
        assert_eq!(p.loop_end_ticks, 2 * 3840);
    }
}

// ───────────────────────── The status line ─────────────────────────

fn parsed(meter: &[(u32, Vec<u8>)]) -> midi::MidiSong {
    midi::parse(&file_with(meter, 8)).unwrap()
}

#[test]
fn an_import_into_a_song_names_the_files_meter_it_did_not_use() {
    let four = MeterMap::default();
    let three = MeterMap::new(sig(3, 4), vec![]);
    let cases: [(midi::MidiSong, &MeterMap, &str); 8] = [
        (parsed(&[(0, ts(3, 2))]), &four, "the file's 3/4 wasn't used: the song keeps its time signature"),
        (parsed(&[(0, ts(3, 2)), (4 * 96, ts(7, 3))]), &four, "the file's 3/4 and 1 change weren't used: the song keeps its time signature"),
        (parsed(&[(0, ts(3, 2)), (4 * 96, ts(7, 3)), (96, ts(4, 2))]), &four, "the file's 3/4 and 2 changes weren't used: the song keeps its time signature"),
        (parsed(&[(4 * 96, ts(7, 3))]), &four, "the file's time signature change wasn't used: the song keeps its time signature"),
        (parsed(&[(4 * 96, ts(7, 3)), (96, ts(3, 2))]), &four, "the file's 2 time signature changes weren't used: the song keeps its time signature"),
        // The same meter, or none stated: nothing to say.
        (parsed(&[(0, ts(3, 2))]), &three, ""),
        (parsed(&[(0, ts(4, 2))]), &four, ""),
        (parsed(&[]), &three, ""),
    ];
    for (song, into, want) in cases {
        assert_eq!(left_out_in(&song, Some(into)), want, "{:?} into {into:?}", song.time_signatures);
    }
    // The old call is an import into a 4/4 song.
    assert_eq!(left_out(&parsed(&[(0, ts(6, 3))]), false), "the file's 6/8 wasn't used: the song keeps its time signature");
}

#[test]
fn a_new_song_says_only_what_no_song_can_hold() {
    assert_eq!(left_out_in(&parsed(&[(0, ts(3, 2))]), None), "");
    assert_eq!(left_out(&parsed(&[(0, ts(3, 2))]), true), "");
    assert_eq!(left_out_in(&parsed(&[(0, ts(7, 5))]), None), "1 time signature (7/32) wasn't used");
    assert_eq!(left_out_in(&parsed(&[(0, ts(7, 5)), (96, ts(3, 6))]), None), "2 time signatures (7/32, 3/64) weren't used");
    let past = MAX_SONG_TICKS / 10 + 96;
    assert_eq!(left_out_in(&parsed(&[(past, ts(3, 2))]), None), format!("1 time signature change past bar {MAX_SONG_BARS}, the end of a song, dropped"));
}

#[test]
fn the_import_words_come_after_the_tempo_words_and_before_the_notes() {
    // 2 tempo changes, a 3/4 into a 4/4 song, a 7/32.
    let t0 = trk(&[(0, tempo(100.0)), (0, ts(3, 2)), (96, tempo(140.0)), (96, tempo(90.0)), (0, ts(7, 5))]);
    let song = midi::parse(&smf(1, 96, &[t0, trk(&quarters(4))])).unwrap();
    assert_eq!(
        left_out_in(&song, Some(&MeterMap::default())),
        "2 tempo changes ignored (the song keeps its own tempo); the file's 3/4 wasn't used: the song keeps its time signature; 1 time signature (7/32) wasn't used"
    );
    assert_eq!(with_left_out("Tune (4 notes)".into(), "the file's 3/4 wasn't used: the song keeps its time signature"), "Tune (4 notes); the file's 3/4 wasn't used: the song keeps its time signature");
}

#[test]
fn an_import_trims_in_the_songs_bars() {
    // The file says 3/4; the song is 4/4: the part's bars are the song's.
    let song = parsed(&[(0, ts(3, 2))]);
    let four = plan_in(&song, &MeterMap::default());
    assert_eq!((four[0].first, four[0].len), (0, 2 * 3840));
    let three = plan_in(&song, &song.meter());
    assert_eq!((three[0].first, three[0].len), (0, 3 * 2880));
}

// ───────────────────────── Writing ─────────────────────────

/// Track 0's bytes (after "MTrk" and its length).
fn conductor(file: &[u8]) -> &[u8] {
    assert_eq!(&file[14..18], b"MTrk");
    let len = u32::from_be_bytes(file[18..22].try_into().unwrap()) as usize;
    &file[22..22 + len]
}

#[test]
fn a_4_4_song_writes_the_same_track_0_as_before() {
    // Before MT6 track 0 was always: 4/4 at 0, then the tempo, then the end.
    let mut p = Project::new_empty();
    p.bpm = 120.0;
    let want = [0x00, 0xFF, 0x58, 0x04, 0x04, 0x02, 24, 8, 0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20, 0x00, 0xFF, 0x2F, 0x00];
    for which in [Notes::Written, Notes::NesPlays] {
        assert_eq!(conductor(&midi_export::write(&p, which)), want);
    }
}

#[test]
fn a_song_with_changes_writes_its_signature_and_one_event_per_change() {
    let mut p = Project::new_empty();
    p.bpm = 120.0;
    p.arrangement.meter = MeterMap::new(sig(3, 4), vec![change(11520, 7, 8), change(20640, 4, 4), change(24480, 5, 16)]);
    #[rustfmt::skip]
    let want = [
        0x00, 0xFF, 0x58, 0x04, 3, 2, 24, 8,
        0x00, 0xFF, 0x51, 0x03, 0x07, 0xA1, 0x20,
        0xDA, 0x00, 0xFF, 0x58, 0x04, 7, 3, 24, 8,           // +11520
        0xC7, 0x20, 0xFF, 0x58, 0x04, 4, 2, 24, 8,           // +9120
        0x9E, 0x00, 0xFF, 0x58, 0x04, 5, 4, 24, 8,           // +3840
        0x00, 0xFF, 0x2F, 0x00,
    ];
    for which in [Notes::Written, Notes::NesPlays] {
        assert_eq!(conductor(&midi_export::write(&p, which)), want);
    }
}

// ───────────────────────── The round trip ─────────────────────────

/// A clip as the round trip compares it: lane, start, length, and its notes
/// (start, length, pitch).
type SeenClip = (usize, u32, u32, Vec<(u32, u32, u8)>);

fn clips(p: &Project) -> Vec<SeenClip> {
    let mut v: Vec<_> = p.arrangement.clips.iter().map(|c| (c.lane, c.start_ticks, c.len_ticks, c.notes.iter().map(|n| (n.start, n.len, n.pitch)).collect())).collect();
    v.sort_by_key(|c| (c.0, c.1));
    v
}

#[test]
fn round_trip_a_song_with_meter_changes_gives_the_same_map_parts_and_notes() {
    // 3/4; 7/8 at bar 5; 4/4 mid-bar 7 (a short bar); 6/8 at bar 9. A note every quarter for 40 quarters.
    let t0 = trk(&[(0, tempo(132.0)), (0, ts(3, 2)), (12 * 96, ts(7, 3)), (9 * 96 + 48, ts(4, 2)), (4 * 96, ts(6, 3))]);
    let mut t1 = quarters(40);
    t1.insert(0, (0, name("Tune")));
    let song = midi::parse(&smf(1, 96, &[t0, trk(&t1)])).unwrap();
    let (p, _) = project_from_midi(&song, Target::Nes2A03).unwrap();
    let map = MeterMap::new(sig(3, 4), vec![change(11520, 7, 8), change(20640, 4, 4), change(24480, 6, 8)]);
    assert_eq!(p.arrangement.meter, map);
    assert_eq!(p.arrangement.meter.short_bars().len(), 1);
    for console in [Target::Nes2A03, Target::FamicomVrc6, Target::None] {
        let bytes = midi_export::write(&p, Notes::Written);
        let (q, report) = project_from_midi(&midi::parse(&bytes).unwrap(), console).unwrap();
        assert_eq!(q.arrangement.meter, map, "{console:?}");
        assert_eq!(clips(&q), clips(&p), "{console:?}");
        assert_eq!(q.loop_end_ticks, p.loop_end_ticks);
        assert!(!report.contains("time signature"), "{report}");
    }
    // "The notes the NES plays" carries the same map.
    let nes = midi::parse(&midi_export::write(&p, Notes::NesPlays)).unwrap();
    assert_eq!(nes.meter(), map);
}
