//! MS1 (make-a-song friction F1): a person loops a short section while
//! working, then exports. "Whole song" is the song, from the start to the
//! end of its last clip (plus the release tail), whatever the loop brace
//! says; the dialog's defaults write one WAV of it, nothing more. An NSF
//! with the loop off plays the whole song; with the loop on it plays as the
//! editor does (the song to the loop's end, then the loop again and again).

use std::path::Path;
use std::sync::Arc;

use ui::file::{self, Project};
use ui::game_export::{self as gx, Range};
use ui::notes::{Note, NoteFx};
use ui::state::{Clip, PPQ, TICKS_PER_BAR};
use ui::views::export_dialog::ExportDialog;

const BARS: u32 = 32;

/// A 32-bar song at 120 BPM (64 s) on one console track, a note every bar,
/// with the loop brace on bars 3-4 (a person working on that section).
fn song(loop_on: bool) -> Project {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut p = file::load(&root.join("docs/songs/v6/layout_0.chipdaw")).unwrap();
    let lane = p.arrangement.lanes.iter().position(|l| matches!(l.channel, Some(0..=2))).expect("a console track");
    p.arrangement.clips.clear();
    let notes = (0..BARS).map(|i| Note { id: i + 1, start: i * TICKS_PER_BAR, len: PPQ, pitch: 48 + (i % 12) as u8, volume: None, fx: NoteFx::default() }).collect();
    p.arrangement.clips.push(Arc::new(Clip::new(1, lane, 0, BARS * TICKS_PER_BAR, "melody".into(), notes)));
    p.bpm = 120.0;
    p.loop_start_ticks = 2 * TICKS_PER_BAR;
    p.loop_end_ticks = 4 * TICKS_PER_BAR;
    p.loop_on = loop_on;
    p
}

fn seconds(frames: usize, rate: u32) -> f64 {
    frames as f64 / rate as f64
}

#[test]
fn whole_song_runs_to_the_last_clip_whatever_the_loop() {
    for loop_on in [true, false] {
        let p = song(loop_on);
        let (_, l) = gx::render(&p, 48_000, 0, Range::Song, 1, None).unwrap();
        let s = seconds(l.total, 48_000);
        assert!((s - (64.0 + gx::TAIL_SECONDS)).abs() < 0.01, "loop {loop_on}: Whole song is {s:.2} s, want 66 s");
    }
}

#[test]
fn the_loop_range_is_still_the_loop() {
    let p = song(true);
    let (_, l) = gx::render(&p, 48_000, 0, Range::Loop, 2, None).unwrap();
    let (a, b) = l.loop_.unwrap();
    assert_eq!((seconds(a, 48_000), seconds(b - a, 48_000)), (8.0, 4.0), "intro + first pass, then the 2-bar loop");
}

#[test]
fn the_dialogs_defaults_write_one_wav_of_the_whole_song() {
    let d = ExportDialog::new(false);
    let o = d.options();
    assert_eq!(o.range, Range::Song, "the default range");
    assert!(!o.split && !o.json, "intro/loop files and the JSON only when asked for");
    let dir = std::env::temp_dir().join(format!("cartwave-ms1-{}", std::process::id()));
    let r = gx::export(&song(true), &o, &dir, "my-first-song", &gx::Control::default()).unwrap();
    let names: Vec<String> = r.files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["my-first-song.wav"]);
    let (x, rate, _, smpl) = gx::read_wav(&std::fs::read(&r.files[0]).unwrap()).unwrap();
    assert_eq!(smpl, None, "no loop points in a whole-song WAV");
    let s = x.len() as f64 / rate as f64; // mono: the NES side
    let _ = std::fs::remove_dir_all(&dir);
    assert!((s - 66.0).abs() < 0.01, "the WAV is {s:.2} s");
}

#[test]
fn an_nsf_with_the_loop_off_plays_the_whole_song() {
    let b = ui::nsf::build(&song(false)).unwrap();
    assert!(!b.image.looping);
    assert_eq!(b.image.length_ms, 64_000, "the song's length");
    let fps = chip::tables::FRAME_HZ_NTSC;
    assert!(b.frames as f64 >= 64.0 * fps, "{} frames compiled: {:.2} s", b.frames, b.frames as f64 / fps);
}

#[test]
fn an_nsf_with_the_loop_on_loops_the_brace_as_the_editor_plays() {
    let b = ui::nsf::build(&song(true)).unwrap();
    assert!(b.image.looping && b.loop_from.is_some(), "it loops");
    // EX2 (d-2026-12-10-7): the whole song (64 s), then a second pass from
    // the loop's start to the song's end (60 s): the length the NSFe gives
    // before its fade. Before EX2: the intro to the loop end (8 s) and a
    // second pass of the brace (4 s), 12,000 ms.
    assert_eq!(b.image.length_ms, 124_000);
}
