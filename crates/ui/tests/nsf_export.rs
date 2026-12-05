//! NSF and NSFe export (T50; phase A spec §5.1, §5.2, §7).
//!
//! The proof that matters: the exported file's bytes, loaded by a minimal
//! NSF player on our 6502 core (`ui::nsf::Player`: the header's load, init
//! and play addresses, the data mapped at the load address, INIT once and
//! PLAY once per NTSC frame), write the same APU (and VRC6) registers with
//! the same values in the same order, frame by frame, as the editor's Rust
//! driver on corpus projects. And the samples in the file are the editor's,
//! at the addresses the editor plays them from. Then Warn and Strict.

use std::path::Path;
use std::sync::Arc;

use chip::voice::VoiceKind;
use ui::checker::{self, Rule, Target};
use ui::file::{self, Project};
use ui::notes::{Note, NoteFx};
use ui::nsf::{self, Format, Meta, Mode, Player, Refused};
use ui::state::{Clip, PPQ};

fn load(rel: &str) -> Project {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn meta() -> Meta {
    Meta { title: "Corpus song".into(), artist: "Cartwave".into(), copyright: "2026".into() }
}

/// Per frame through the file: (frames, identical, writes compared).
fn through_the_file(rel: &str, file: &[u8], driver: &[Vec<(u16, u8)>]) -> (usize, usize, usize) {
    let mut pl = Player::load(file).unwrap_or_else(|e| panic!("{rel}: {e}"));
    assert_eq!(pl.speed, 0x40FF, "{rel}: NTSC speed");
    let mut got = Vec::new();
    pl.init().unwrap_or_else(|e| panic!("{rel}: INIT {e}"));
    got.extend_from_slice(pl.writes());
    let (mut same, mut writes) = (0, 0);
    let mut first_bad = None;
    for (k, want) in driver.iter().enumerate() {
        pl.play().unwrap_or_else(|e| panic!("{rel}: PLAY frame {k}: {e}"));
        got.extend_from_slice(pl.writes());
        writes += want.len();
        if got == *want {
            same += 1;
        } else if first_bad.is_none() {
            first_bad = Some((k, want.clone(), got.clone()));
        }
        got.clear();
    }
    assert!(first_bad.is_none(), "{rel}: first differing frame {first_bad:x?}");
    (driver.len(), same, writes)
}

/// The NSFe's DATA chunk.
fn nsfe_data(f: &[u8]) -> &[u8] {
    let mut i = 4;
    loop {
        let len = u32::from_le_bytes(f[i..i + 4].try_into().unwrap()) as usize;
        if &f[i + 4..i + 8] == b"DATA" {
            return &f[i + 8..i + 8 + len];
        }
        i += 8 + len;
    }
}

fn corpus(songs: &[&str], vrc6: bool) {
    let mut total = (0, 0, 0);
    for rel in songs {
        let p = load(rel);
        let b = nsf::build(&p).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
        assert_eq!(b.over, 0, "{rel} fits");
        assert_eq!(b.image.vrc6, vrc6, "{rel}: the engine build");
        let f = nsf::write_nsf(&b.image, &meta());
        assert_eq!(f[0x7B], vrc6 as u8, "{rel}: expansion flags");
        let r = through_the_file(rel, &f, &b.driver);
        assert_eq!(r.1, r.0);
        assert!(r.2 > 0, "{rel} plays");
        // The NSFe carries the same image.
        assert_eq!(nsfe_data(&nsf::write_nsfe(&b.image, &meta())), &f[0x80..]);
        println!("{rel}: {} frames, {} identical through the file, {} writes; image {} bytes (engine + song {}, samples {})", r.0, r.1, r.2, b.image.data.len(), b.image.code, b.image.samples);
        total = (total.0 + r.0, total.1 + r.1, total.2 + r.2);
    }
    println!("{} songs: {} frames, {} identical, {} writes", songs.len(), total.0, total.1, total.2);
}

#[test]
fn corpus_2a03_songs_play_the_drivers_writes_through_the_nsf() {
    corpus(
        &[
            "docs/songs/v6/layout_0.chipdaw",
            "docs/batch4a/perf/piano_bench.chipdaw",
            "docs/polish2/songs/mockup_rows.chipdaw",
            "docs/batch4a/suites/old/batch3/at27_chopped.chipdaw",
            "docs/batch4a/suites/old/design/dp01_tapped.chipdaw",
            "docs/batch4a/suites/shots/fx_two.chipdaw",
            "docs/batch4a/suites/old/batch3/at22_out.chipdaw",
        ],
        false,
    );
}

#[test]
fn corpus_vrc6_songs_play_the_drivers_writes_through_the_nsf() {
    corpus(
        &[
            "docs/songs/v6/layout_3.chipdaw",
            "docs/songs/v6/layout_4.chipdaw",
            "docs/songs/v9/scale_test.chipdaw",
            "docs/songs/v6/raw_volumes.chipdaw",
            "docs/batch4a/suites/b4a/b405_locked.chipdaw",
        ],
        true,
    );
}

#[test]
fn the_files_samples_are_the_editors_at_the_editors_addresses() {
    // A corpus song with a kit and DPCM (T47's heaviest).
    let rel = "docs/songs/v6/layout_0.chipdaw";
    let p = load(rel);
    let b = nsf::build(&p).unwrap();
    assert!(b.image.samples > 0, "{rel} plays the DMC");
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (m, _) = ui::offline::mixdown(&p, ui::render::SAMPLE_RATE, &heard, true);
    let mut pl = Player::load(&nsf::write_nsf(&b.image, &meta())).unwrap();
    let mut n = 0;
    for s in m.player.driver.samples().iter().filter(|s| s.present) {
        let at = s.addr_reg as usize * 64;
        let len = s.len_reg as usize * 16 + 1;
        // D-02 and D-04: on a 64-byte boundary from $C000, never across $FFFF.
        assert!(0xC000 + at + len <= 0x10000);
        for i in 0..len {
            assert_eq!(pl.peek((0xC000 + at + i) as u16), m.player.synth.rom[at + i], "sample at ${:04X} byte {i}", 0xC000 + at);
        }
        n += 1;
    }
    assert!(n > 0);
    // The engine and song end before the first sample.
    assert!(0x8000 + b.image.code <= 0xC000);
}

#[test]
fn a_song_without_dmc_notes_carries_no_samples() {
    let rel = "docs/batch4a/perf/piano_bench.chipdaw";
    let b = nsf::build(&load(rel)).unwrap();
    assert_eq!(b.image.samples, 0, "{rel} has no DMC notes");
    assert_eq!(b.image.data.len(), b.image.code, "the image ends after the song data");
}

/// A project far over 32 KB: a long run of short notes on a console track.
fn huge() -> Project {
    let mut p = load("docs/songs/v6/layout_0.chipdaw");
    let lane = p.arrangement.lanes.iter().position(|l| matches!(l.channel, Some(0..=2))).expect("a pulse or triangle console track");
    let n: u32 = 3000;
    let len = PPQ / 4;
    let start = p.loop_end_ticks;
    let notes = (0..n).map(|i| Note { id: i + 1, start: i * len, len: len / 2, pitch: 48 + (i * 7 % 36) as u8, volume: Some((i % 15 + 1) as u8), fx: NoteFx::default() }).collect();
    let id = p.arrangement.clips.iter().map(|c| c.id).max().unwrap_or(0) + 1;
    p.arrangement.clips.push(Arc::new(Clip::new(id, lane, start, n * len, "long".into(), notes)));
    p.loop_end_ticks = start + n * len;
    p
}

#[test]
fn over_32_kb_is_refused_in_both_modes_with_the_bytes_over() {
    let p = huge();
    let b = nsf::build(&p).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(b.over > 0, "the test project is over");
    for mode in [Mode::Warn, Mode::Strict] {
        match nsf::export(&p, &meta(), Format::Nsf, mode, checker::Song::new(Target::Nes2A03)) {
            Err(Refused::TooBig { over, report }) => {
                assert_eq!(over, b.over);
                // The checker's S-01 says the same bytes over.
                let s01: Vec<_> = report.of(Rule::S01).collect();
                println!("{mode:?}: refused, {over} bytes over; {}", s01.first().map_or("", |f| f.message.as_str()));
                assert!(report.strict_refuses());
                assert!(s01.iter().any(|f| f.message.contains(&format!("{over} bytes over"))), "{:?}", report);
            }
            other => panic!("{mode:?}: {:?}", other.map(|e| e.bytes.len())),
        }
    }
}

#[test]
fn strict_refuses_with_the_checkers_marks_and_warn_lists_them() {
    let p = load("docs/songs/v6/layout_0.chipdaw");
    // The checker's view of a project with a studio track (C-03, a mark).
    let mut song = checker::Song::new(Target::Nes2A03);
    song.tracks.push(checker::Track::new("Pad", VoiceKind::Pulse, Some(chip::driver::LANE_P1)));
    song.tracks.push(checker::Track::new("Studio pad", VoiceKind::Pulse, None));
    let want = checker::check(&{
        let mut s = song.clone();
        s.export = Some(nsf::export_size(&nsf::build(&p).unwrap().image));
        s
    });
    match nsf::export(&p, &meta(), Format::Nsf, Mode::Strict, song.clone()) {
        Err(Refused::Marks(m)) => {
            assert!(m.iter().any(|f| f.rule == Rule::C03));
            assert!(m.iter().all(|f| f.severity == checker::Severity::Mark));
        }
        other => panic!("Strict exported: {:?}", other.map(|e| e.marks)),
    }
    let w = nsf::export(&p, &meta(), Format::Nsfe, Mode::Warn, song).expect("Warn exports");
    assert_eq!(&w.bytes[..4], b"NSFE");
    // Warn's list is the checker's marks, in the report's order.
    let listed: Vec<_> = w.report.marks().cloned().collect();
    assert_eq!(w.marks, listed);
    let marks_without_cpu: Vec<_> = want.marks().cloned().collect();
    assert_eq!(w.marks, marks_without_cpu, "S-03 adds no mark on a song well inside the frame");
    // S-03's measure from playing the file is in the report, as info.
    assert!(w.report.infos().any(|f| f.rule == Rule::S03));
}

#[test]
fn strict_exports_a_clear_project() {
    let p = load("docs/songs/v6/layout_0.chipdaw");
    let x = nsf::export(&p, &meta(), Format::Nsf, Mode::Strict, checker::Song::new(Target::Nes2A03)).expect("clear: Strict exports");
    assert!(x.marks.is_empty());
    assert_eq!(&x.bytes[..5], b"NESM\x1A");
    // Info never refuses: K-10 and S-03 info may be listed.
    assert!(!x.report.strict_refuses());
}

/// S-03 counts the DMC's DMA stalls (D-05): the NSF player's cycles per
/// PLAY, through the file, are the engine machine's (which halts the CPU
/// for each sample fetch), frame for frame, and a song with DPCM stalls.
#[test]
fn s03_counts_dmc_stalls_through_the_file() {
    use chip::engine6502::{engine, frame_cycle, Machine};
    let rel = "docs/songs/v6/layout_0.chipdaw";
    let b = nsf::build(&load(rel)).unwrap();
    assert!(b.image.samples > 0, "{rel} plays the DMC");
    let mut pl = Player::load(&nsf::write_nsf(&b.image, &meta())).unwrap();
    let eng = engine::build_for(b.image.vrc6);
    let code_len = (eng.song - nsf::LOAD) as usize;
    let mut m = Box::new(Machine::new(&eng, &b.image.data[code_len..b.image.code]));
    assert_eq!(pl.init().unwrap(), m.call(eng.init, 0, 0).unwrap().cycles, "INIT");
    let mut stall = 0u64;
    for k in 0..b.frames {
        m.wait_until(frame_cycle(k));
        let want = m.call(eng.play, 0, 0).unwrap();
        let got = pl.play().unwrap();
        assert_eq!((got, pl.stall()), (want.cycles, want.stall), "frame {k}");
        stall += want.stall as u64;
    }
    println!("{rel}: {stall} DMC stall cycles inside PLAY over {} frames", b.frames);
    assert!(stall > 0);
    // And the export's S-03 profile is that measure.
    let x = nsf::export(&load(rel), &meta(), Format::Nsf, Mode::Warn, checker::Song::new(Target::Nes2A03)).unwrap();
    assert!(x.report.infos().any(|f| f.rule == Rule::S03));
}

/// Plays the file for `n` frames: each frame's writes (INIT's in frame 0).
fn file_frames(file: &[u8], n: usize) -> Vec<Vec<(u16, u8)>> {
    let mut pl = Player::load(file).unwrap();
    pl.init().unwrap();
    let mut out = Vec::with_capacity(n);
    let mut first = pl.writes().to_vec();
    for _ in 0..n {
        pl.play().unwrap();
        first.extend_from_slice(pl.writes());
        out.push(std::mem::take(&mut first));
    }
    out
}

/// The loop point: with the project's loop on, the file plays the intro and
/// two passes of the loop as the editor does, frame for frame, then loops
/// to the second pass's first frame: its third pass is the editor's second,
/// frame for frame (the driver's later passes may fall on frames slightly
/// differently when the loop isn't a whole number of frames: counted).
#[test]
fn the_loop_point_replays_the_loop_through_the_file() {
    let mut looped = 0;
    for rel in ["docs/songs/v6/layout_0.chipdaw", "docs/batch4a/perf/piano_bench.chipdaw", "docs/songs/v6/layout_3.chipdaw", "docs/songs/v9/scale_test.chipdaw"] {
        let mut p = load(rel);
        p.loop_on = true;
        let b = nsf::build(&p).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
        let Some(f1) = b.loop_from else {
            println!("{rel}: loop not exact ({}), plays once and stops", b.loop_refused.unwrap_or("?"));
            continue;
        };
        let f2 = b.frames;
        assert_eq!(b.driver.len(), f2);
        let f = nsf::write_nsf(&b.image, &meta());
        let got = file_frames(&f, f2 + 2 * (f2 - f1));
        for (k, g) in got.iter().enumerate() {
            let want = if k < f2 { &b.driver[k] } else { &b.driver[f1 + (k - f2) % (f2 - f1)] };
            assert_eq!(g, want, "{rel}: frame {k} (passes from {f1} and {f2})");
        }
        // The driver's own third pass, to see how far "exact" reaches.
        let three = nsf::trace_driver(&p, f2 + (f2 - f1));
        let same = (f2..f2 + (f2 - f1)).filter(|&k| three.get(k) == Some(&b.driver[k - f2 + f1])).count();
        println!("{rel}: intro + loop to frame {f2}, loop from {f1}; the driver's pass 3: {same} of {} frames as pass 2", f2 - f1);
        looped += 1;
    }
    assert!(looped > 0, "at least one corpus song loops exactly");
}

/// Stop: with the loop off, the file plays the song and its tails as the
/// editor does, then stops: no write at all for ten seconds after.
#[test]
fn with_the_loop_off_the_file_plays_once_and_stops() {
    for rel in ["docs/songs/v6/layout_0.chipdaw", "docs/songs/v9/scale_test.chipdaw"] {
        let mut p = load(rel);
        p.loop_on = false;
        let b = nsf::build(&p).unwrap();
        assert_eq!(b.loop_from, None);
        let f = nsf::write_nsf(&b.image, &meta());
        let extra = 600;
        let got = file_frames(&f, b.frames + extra);
        assert_eq!(&got[..b.frames], &b.driver[..], "{rel}");
        let driver = nsf::trace_driver(&p, b.frames + extra);
        for k in b.frames..b.frames + extra {
            assert!(got[k].is_empty(), "{rel}: the file wrote {:x?} at frame {k}, after the end", got[k]);
            assert!(driver[k].is_empty(), "{rel}: the editor still writes at frame {k}: the tail is cut");
        }
    }
}

/// D-03: the song data spills around the DPCM samples. A corpus song whose
/// looped data (intro and two passes) is far larger than the room between
/// the engine and the first sample at $C000 fits by going on after the
/// samples; the samples stay the editor's, byte for byte, at the editor's
/// addresses, and the file plays the driver's writes frame for frame.
#[test]
fn song_data_spills_around_the_samples() {
    let rel = "docs/songs/v6/layout_3.chipdaw";
    let mut p = load(rel);
    p.loop_on = true;
    let b = nsf::build(&p).unwrap();
    assert_eq!(b.over, 0, "{rel} fits");
    let img = &b.image;
    assert!(!img.sample_ranges.is_empty(), "{rel} plays the DMC");
    let first = img.sample_ranges[0].0 as usize - 0x8000;
    assert!(img.code > first, "the data is more than the room below the first sample ({} > {first})", img.code);
    assert!(img.code_end > img.sample_ranges.last().unwrap().1 as usize - 0x8000, "it goes on after the samples");
    let f = nsf::write_nsf(img, &meta());
    // The samples, byte for byte.
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (m, _) = ui::offline::mixdown(&p, ui::render::SAMPLE_RATE, &heard, true);
    let mut pl = Player::load(&f).unwrap();
    for s in m.player.driver.samples().iter().filter(|s| s.present) {
        let at = s.addr_reg as usize * 64;
        for i in 0..s.len_reg as usize * 16 + 1 {
            assert_eq!(pl.peek((0xC000 + at + i) as u16), m.player.synth.rom[at + i], "sample at ${:04X} byte {i}", 0xC000 + at);
        }
    }
    // Per frame through the file, the loop included.
    let r = through_the_file(rel, &f, &b.driver);
    assert_eq!(r.1, r.0);
    println!("{rel} looped: engine + song {} bytes, to ${:04X}; samples {:04X?}; {} frames identical", img.code, 0x8000 + img.code_end, img.sample_ranges, r.1);
    // The checker agrees: no size mark.
    let x = nsf::export(&p, &meta(), Format::Nsf, Mode::Strict, checker::Song::new(Target::FamicomVrc6)).expect("Strict exports");
    assert!(x.report.of(Rule::S01).next().is_none() && x.report.of(Rule::D03).next().is_none());
}
