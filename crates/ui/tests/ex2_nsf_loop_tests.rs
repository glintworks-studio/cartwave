//! EX2 (the owner's d-2026-12-10-7): a looping NSF plays the whole song once,
//! then loops from the song's end back to the loop's start. Before, with the
//! loop brace on bars 3-4 of a 32-bar song, the file played bars 1-4 and then
//! bars 3-4 again and again: bars 5-32 were never heard (MS1's finding 2).
//! The ROM is the NSF's image (`rom::build`), so it loops the same way.

use std::path::Path;
use std::sync::Arc;

use ui::file::{self, Project};
use ui::notes::{Note, NoteFx};
use ui::state::{Clip, PPQ, TICKS_PER_BAR};

const BARS: u32 = 32;
const FPS: f64 = chip::tables::FRAME_HZ_NTSC;

/// A 32-bar song at 120 BPM (64 s, 2 s a bar) on one console track, a note
/// every bar, each a different pitch, with the loop on bars `from..to`
/// (1-based, `to` included).
fn song(from: u32, to: u32, loop_on: bool) -> Project {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut p = file::load(&root.join("docs/songs/v6/layout_0.chipdaw")).unwrap();
    let lane = p.arrangement.lanes.iter().position(|l| matches!(l.channel, Some(0..=2))).expect("a console track");
    p.arrangement.clips.clear();
    let notes = (0..BARS).map(|i| Note { id: i + 1, start: i * TICKS_PER_BAR, len: PPQ, pitch: 48 + (i % 12) as u8, volume: None, fx: NoteFx::default() }).collect();
    p.arrangement.clips.push(Arc::new(Clip::new(1, lane, 0, BARS * TICKS_PER_BAR, "melody".into(), notes)));
    p.bpm = 120.0;
    p.loop_start_ticks = (from - 1) * TICKS_PER_BAR;
    p.loop_end_ticks = to * TICKS_PER_BAR;
    p.loop_on = loop_on;
    p
}

fn frame_at(seconds: f64) -> usize {
    (seconds * FPS) as usize
}

#[test]
fn a_looping_nsf_plays_the_whole_song_then_loops_from_its_end_to_the_loop_start() {
    let b = ui::nsf::build(&song(3, 4, true)).unwrap();
    assert!(b.image.looping, "it loops ({:?})", b.loop_refused);
    let lf = b.loop_from.expect("the loop's second pass");
    // The first pass ends at the song's end (64 s), not the brace's (8 s).
    assert!(lf.abs_diff(frame_at(64.0)) <= 1, "the file jumps back at frame {lf} ({:.2} s), want 64 s", lf as f64 / FPS);
    // The whole song, then one pass of bars 3-32 (60 s): the NSFe's length.
    assert_eq!(b.image.length_ms, 124_000);

    // Frame for frame, the first pass is the whole song as it plays with the
    // loop off (to just before the jump, where the loop-off song rings out).
    let once = ui::nsf::build(&song(3, 4, false)).unwrap();
    let n = frame_at(63.0);
    let first = (0..n).find(|&k| b.driver[k] != once.driver[k]);
    assert_eq!(first, None, "the looping file leaves the song at frame {first:?} ({:.2} s)", first.unwrap_or(0) as f64 / FPS);

    // After the end it plays from bar 3: the second pass is the song from 4 s on.
    let second = lf + frame_at(10.0);
    let in_song = frame_at(4.0 + 10.0);
    assert_eq!(b.driver[second], b.driver[in_song], "the loop's second pass plays the song from bar 3");
}

#[test]
fn a_brace_reaching_the_song_end_or_past_it_loops_as_before() {
    // Bars 31-32 end with the song; bars 31-34 go 4 s past it (the brace
    // makes the song longer): the loop is the brace's, as it was.
    for (to, end_s) in [(32, 64.0), (34, 68.0)] {
        let b = ui::nsf::build(&song(31, to, true)).unwrap();
        let lf = b.loop_from.expect("it loops");
        assert!(lf.abs_diff(frame_at(end_s)) <= 1, "bars 31-{to}: the jump at {:.2} s, want {end_s} s", lf as f64 / FPS);
        let lp = end_s - 60.0;
        assert_eq!(b.image.length_ms, ((end_s + lp) * 1000.0) as u32, "bars 31-{to}");
    }
}

#[test]
fn the_cartridge_loops_as_the_nsf_does() {
    let p = song(3, 4, true);
    let (nsf, rom) = (ui::nsf::build(&p).unwrap(), ui::rom::build(&p).unwrap());
    assert_eq!((rom.loop_from, rom.frames), (nsf.loop_from, nsf.frames));
    assert_eq!(rom.driver, nsf.driver);
}

#[test]
fn the_dialog_says_the_song_plays_then_the_loop() {
    let c = ui::hw_export::check(&song(3, 4, true), ui::hw_export::Target::Nsf, false);
    assert_eq!(c.loop_line, "Plays the song, then the loop again and again.");
}
