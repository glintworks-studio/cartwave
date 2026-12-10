//! The MIDI import (`voices::project_from_midi`, File ▸ New from MIDI File…'s
//! path) on generated files and the showcase tune. Moved here from
//! `tests/import.rs` and `midi.rs` when the old arranger (`midi::arrange`) was
//! removed (RT1): the same files, now through the import the app uses. The
//! old arranger reduced chords to one note and folded notes into a channel's
//! range; the import keeps every note as written (VISION "Importing MIDI").

mod common;
use common::*;
use ui::file::Project;
use ui::midi;
use ui::parts::Role;
use ui::state::Target;
use ui::voices::project_from_midi;

/// The notes of track `name`, in song ticks: (start, length, pitch).
fn notes(p: &Project, name: &str) -> Vec<(u32, u32, u8)> {
    let lane = p.arrangement.lanes.iter().position(|l| l.name == name).unwrap_or_else(|| panic!("no track {name}: {:?}", names(p)));
    let mut v: Vec<_> = p
        .arrangement
        .clips
        .iter()
        .filter(|c| c.lane == lane)
        .flat_map(|c| c.notes.iter().map(move |n| (c.start_ticks + n.start, n.len, n.pitch)))
        .collect();
    v.sort();
    v
}

fn names(p: &Project) -> Vec<String> {
    p.arrangement.lanes.iter().map(|l| l.name.clone()).collect()
}

/// (role, console channel) of track `name`.
fn voice(p: &Project, name: &str) -> (Option<Role>, Option<usize>) {
    let l = p.arrangement.lanes.iter().find(|l| l.name == name).unwrap();
    (l.role, l.channel)
}

fn import(bytes: &[u8], console: Target) -> (Project, String) {
    project_from_midi(&midi::parse(bytes).unwrap(), console).expect("notes")
}

#[test]
fn midi_format_0_splits_channels_into_parts() {
    let ev = [vec![(0, tempo(120.0))], melody(0, &[(0, 480, 72), (0, 480, 74)]), melody(1, &[(0, 960, 48)])].concat();
    let (p, _) = import(&smf(0, 480, &[trk(&ev)]), Target::Nes2A03);
    // Two parts: the lower one is the bass (triangle), the other the melody.
    // One track: the deltas run on, so channel 2 starts after channel 1's notes.
    assert_eq!(names(&p), ["Track 1 ch 1", "Track 1 ch 2"]);
    assert_eq!(notes(&p, "Track 1 ch 2"), [(1920, 1920, 48)]);
    assert_eq!(voice(&p, "Track 1 ch 2"), (Some(Role::Bass), Some(2)));
    assert_eq!(notes(&p, "Track 1 ch 1"), [(0, 960, 72), (960, 960, 74)]);
    assert_eq!(voice(&p, "Track 1 ch 1"), (Some(Role::Melody), Some(0)));
    assert_eq!(p.bpm.round(), 120.0);
}

#[test]
fn midi_format_1_tempo_changes_keep_the_first_and_say_so() {
    let t0 = trk(&[(0, tempo(100.0)), (480, tempo(160.0)), (480, tempo(80.0))]);
    let song = midi::parse(&smf(1, 480, &[t0, trk(&melody(0, &[(0, 480, 60)]))])).unwrap();
    assert_eq!(song.tempo_events, 3);
    let (p, report) = project_from_midi(&song, Target::Nes2A03).unwrap();
    assert_eq!(p.bpm.round(), 100.0);
    assert!(report.contains("2 tempo changes ignored"), "{report}");
}

#[test]
fn midi_running_status_and_velocity_zero_note_offs() {
    let t = vec![0, 0x90, 60, 100, 0x60, 60, 0, 0, 62, 100, 0x60, 62, 0, 0, 0xFF, 0x2F, 0];
    let (p, _) = import(&smf(1, 96, &[t]), Target::Nes2A03);
    assert_eq!(notes(&p, "Track 1 ch 1"), [(0, 960, 60), (960, 960, 62)]);
}

#[test]
fn midi_many_tracks_fill_the_voices_and_the_rest_are_studio_only() {
    let tracks: Vec<_> = (0..12u8)
        .map(|t| trk(&[vec![(0, name(&format!("Part {t}")))], melody(t % 9, &[(0, 480, 60 + t)])].concat()))
        .collect();
    let file = smf(1, 480, &tracks);
    for (console, voices) in [(Target::FamicomVrc6, 6), (Target::Nes2A03, 3)] {
        let (p, report) = import(&file, console);
        assert_eq!(p.arrangement.lanes.len(), 12, "every part is a track");
        let mut used: Vec<usize> = p.arrangement.lanes.iter().filter_map(|l| l.channel).collect();
        used.sort();
        let want: &[usize] = if voices == 6 { &[0, 1, 2, 5, 6, 7] } else { &[0, 1, 2] };
        assert_eq!(used, want, "{console:?}");
        assert_eq!(report.matches("Studio only").count(), 12 - voices, "{console:?}: {report}");
    }
}

#[test]
fn midi_chords_and_overlaps_come_in_as_written() {
    let ev = [
        (0, vec![0x90, 60, 100]),
        (0, vec![0x90, 64, 100]),
        (0, vec![0x90, 67, 100]),
        (240, vec![0x90, 72, 100]),
        (240, vec![0x80, 60, 0]),
        (0, vec![0x80, 64, 0]),
        (0, vec![0x80, 67, 0]),
        (240, vec![0x80, 72, 0]),
    ];
    let (p, _) = import(&smf(1, 480, &[trk(&ev)]), Target::Nes2A03);
    assert_eq!(notes(&p, "Track 1 ch 1"), [(0, 960, 60), (0, 960, 64), (0, 960, 67), (480, 960, 72)]);
}

#[test]
fn midi_notes_out_of_a_channels_range_come_in_as_written() {
    // Pulse 1 can't go below A1 (33); 12 is C0, 127 is G9.
    let (p, _) = import(&smf(1, 480, &[trk(&melody(0, &[(0, 240, 12), (0, 240, 127), (0, 240, 60)]))]), Target::Nes2A03);
    let pitches: Vec<u8> = notes(&p, "Track 1 ch 1").iter().map(|n| n.2).collect();
    assert_eq!(pitches, [12, 127, 60]);
}

#[test]
fn midi_zero_length_notes_play_for_one_tick() {
    let (p, _) = import(&smf(1, 480, &[trk(&melody(9, &[(0, 0, 36), (480, 0, 38)]))]), Target::Nes2A03);
    let n = notes(&p, "Drums");
    assert_eq!(n.len(), 2, "drum triggers with no length survive: {n:?}");
    assert!(n.iter().all(|n| n.1 >= 1), "{n:?}");
}

#[test]
fn midi_drums_go_to_the_kit_and_a_dpcm_track_to_the_samples() {
    let drums = trk(&[vec![(0, name("Kit"))], melody(9, &[(0, 120, 36), (120, 120, 38), (120, 120, 42), (120, 120, 49)])].concat());
    let dpcm = trk(&[vec![(0, name("DPCM hits"))], melody(2, &[(0, 240, 36), (0, 240, 40)])].concat());
    let (p, _) = import(&smf(1, 480, &[drums, dpcm]), Target::Nes2A03);
    let kit: Vec<u8> = notes(&p, "Kit").iter().map(|n| n.2).collect();
    assert_eq!(kit, [40, 56, 72, 92], "kick, snare, hat, cymbal rows");
    assert_eq!(voice(&p, "Kit"), (Some(Role::Drums), Some(3)));
    let s: Vec<u8> = notes(&p, "DPCM hits").iter().map(|n| n.2).collect();
    assert_eq!(s, [36, 40], "Kick row and User 1 row");
    assert_eq!(voice(&p, "DPCM hits"), (Some(Role::Samples), Some(4)), "the DPCM track isn't a melody");
}

#[test]
fn midi_truncated_and_corrupt_files_are_clear_errors() {
    let good = smf(1, 480, &[trk(&melody(0, &[(0, 480, 60), (0, 480, 62)]))]);
    for cut in [3, 10, 14, 20, good.len() - 3] {
        let e = midi::parse(&good[..cut]).map(|_| ()).unwrap_err();
        assert!(e.contains("ends early") || e.contains("MThd"), "{cut}: {e}");
    }
    assert!(midi::parse(b"RIFF....").unwrap_err().contains("Not a MIDI file"));
    let mut fmt2 = good.clone();
    fmt2[9] = 2;
    assert!(midi::parse(&fmt2).unwrap_err().contains("format 2"));
    let mut smpte = good.clone();
    smpte[12] = 0xE7;
    assert!(midi::parse(&smpte).unwrap_err().contains("SMPTE"));
}

/// Was `midi.rs`'s own test: a chord then a lone note (running status), GM
/// drums, the file's tempo.
#[test]
fn chords_drums_and_the_tempo_read() {
    // Tempo 500000 us (120 BPM); a C-E-G chord then a lone D (running status).
    let t0 = vec![0, 0xFF, 0x51, 3, 0x07, 0xA1, 0x20, 0, 0xFF, 0x2F, 0];
    let t1 = vec![
        0, 0x90, 60, 100, 0, 64, 100, 0, 67, 100, // chord at 0
        0x83, 0x60, 0x80, 60, 0, 0, 64, 0, 0, 67, 0, // off at 480
        0, 0x90, 62, 64, 0x83, 0x60, 62, 0, // D 480..960 (running status, vel 0 = off)
        0, 0xFF, 0x2F, 0,
    ];
    let t2 = vec![0, 0x99, 36, 120, 0x60, 0x89, 36, 0, 0, 0x99, 38, 100, 0x60, 0x89, 38, 0, 0, 0xFF, 0x2F, 0];
    let mut f = b"MThd".to_vec();
    f.extend(6u32.to_be_bytes());
    f.extend(1u16.to_be_bytes());
    f.extend(3u16.to_be_bytes());
    f.extend(480u16.to_be_bytes());
    for t in [t0, t1, t2] {
        f.extend(b"MTrk");
        f.extend((t.len() as u32).to_be_bytes());
        f.extend(t);
    }
    let song = midi::parse(&f).unwrap();
    assert_eq!(song.bpm.map(|b| b.round()), Some(120.0));
    let (p, _) = project_from_midi(&song, Target::Nes2A03).unwrap();
    assert_eq!(names(&p), ["Track 2 ch 1", "Drums"]);
    assert_eq!(notes(&p, "Track 2 ch 1"), [(0, 960, 60), (0, 960, 64), (0, 960, 67), (960, 960, 62)]);
    assert_eq!(notes(&p, "Drums").iter().map(|n| n.2).collect::<Vec<_>>(), [40, 56]);
    assert_eq!(p.loop_end_ticks, ui::state::TICKS_PER_BAR);
}

#[test]
fn the_showcase_tune_imports_every_note() {
    let song = midi::parse(&std::fs::read("../../docs/songs/showcase.mid").unwrap()).unwrap();
    let (p, report) = project_from_midi(&song, Target::FamicomVrc6).unwrap();
    let all: usize = song.parts().iter().map(|p| p.2.len()).sum();
    let got: usize = p.arrangement.clips.iter().map(|c| c.notes.len()).sum();
    assert_eq!(got, all, "every note as written");
    assert_eq!(notes(&p, "Lead").len(), 45, "{report}");
    // The role rule (`voices::roles`) makes the busiest high part, Arpeggio, the
    // Melody on Pulse 1; Lead is Harmony on Pulse 2 (the old arranger put Lead on Pulse 1).
    assert_eq!(voice(&p, "Arpeggio"), (Some(Role::Melody), Some(0)), "{report}");
    assert_eq!(voice(&p, "Lead"), (Some(Role::Harmony), Some(1)), "{report}");
    assert!(p.arrangement.lanes.iter().all(|l| l.channel.is_some()), "every part has a voice under the VRC6: {report}");
    assert!(!report.contains("ignored") && !report.contains("dropped"), "nothing left out: {report}");
}

#[test]
fn a_file_with_no_notes_makes_no_song() {
    let song = midi::parse(&smf(1, 480, &[trk(&[(0, tempo(90.0))])])).unwrap();
    assert!(project_from_midi(&song, Target::Nes2A03).is_none());
}
