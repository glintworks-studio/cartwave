//! NES ROM export (T51a; phase A spec §5.3, §7).
//!
//! The proof that matters: the ROM's bytes, run on a minimal console on our
//! 6502 core (`ui::rom::Player`: header, mapper, vectors, reset, vblank, NMI),
//! write the same APU (and VRC6) registers with the same values in the same
//! order, frame by frame, as the NSF the T50 way: the shell's own writes and
//! INIT's before the first NMI, then each NMI's writes equal that frame's
//! PLAY. Then limits and the Strict message.

use std::path::Path;

use std::sync::Arc;

use chip::voice::VoiceKind;
use ui::checker::{self, Rule, Target};
use ui::file::{self, Project};
use ui::nsf::{self, Meta, Mode, Player as NsfPlayer, Refused};
use ui::notes::{Note, NoteFx};
use ui::rom::{self, Player};
use ui::state::{Clip, PPQ};

fn load(rel: &str) -> Project {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

type Writes = Vec<(u16, u8)>;

/// The NSF's writes: INIT's, then each of `frames` PLAYs'.
fn nsf_run(img: &nsf::Image, frames: usize) -> (Writes, Vec<Writes>) {
    let f = nsf::write_nsf(img, &Meta::default());
    let mut pl = NsfPlayer::load(&f).unwrap();
    pl.init().unwrap();
    let init = pl.writes().to_vec();
    let mut out = Vec::with_capacity(frames);
    for _ in 0..frames {
        pl.play().unwrap();
        out.push(pl.writes().to_vec());
    }
    (init, out)
}

fn corpus(songs: &[&str], vrc6: bool) {
    let (mut tf, mut tw) = (0, 0);
    for rel in songs {
        let p = load(rel);
        let b = nsf::build(&p).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
        assert_eq!(b.over, 0);
        assert_eq!(b.image.vrc6, vrc6, "{rel}: the engine build");
        let file = rom::write_rom(&b.image).unwrap_or_else(|o| panic!("{rel}: {o} over"));
        assert_eq!(file.len(), 16 + 0x8000 + 0x2000);
        assert_eq!(file[6] >> 4 | file[7] & 0xF0, if vrc6 { 24 } else { 0 }, "{rel}: mapper");
        let mut pl = Player::load(&file).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(pl.mapper, if vrc6 { 24 } else { 0 });
        let frames = b.frames.min(2000);
        let run = pl.run(frames).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(run.frames.len(), frames);
        // Before the first NMI: the shell's writes, then INIT's (the NSF's).
        let (init, nsf_frames) = nsf_run(&b.image, frames);
        let shell = rom::shell_writes(vrc6);
        let sound = |w: &[(u16, u8)]| nsf::sound_writes(w, vrc6);
        assert_eq!(&run.pre[..shell.len()], &shell[..], "{rel}: the shell's own writes");
        assert_eq!(&run.pre[shell.len()..], &sound(&init)[..], "{rel}: INIT's writes");
        let mut writes = 0;
        for k in 0..frames {
            // Frame k of the ROM is the NSF's PLAY k, and (frame 0 with the power-up writes of
            // INIT) the editor's driver's frame k.
            assert_eq!(run.frames[k], sound(&nsf_frames[k]), "{rel}: frame {k} vs the NSF's PLAY");
            let mut got = if k == 0 { run.pre[shell.len()..].to_vec() } else { Vec::new() };
            got.extend(&run.frames[k]);
            assert_eq!(got, b.driver[k], "{rel}: frame {k} vs the driver");
            writes += got.len();
        }
        assert!(writes > 0, "{rel} plays");
        println!("{rel}: {frames} frames identical to the NSF and the driver, {writes} writes; engine+song {} bytes, samples {}", b.image.code, b.image.samples);
        tf += frames;
        tw += writes;
    }
    println!("{} songs: {tf} frames, {tw} writes", songs.len());
}

#[test]
fn corpus_2a03_roms_write_what_the_nsf_writes_per_frame() {
    corpus(
        &[
            "docs/songs/v6/layout_0.chipdaw",
            "docs/batch4a/perf/piano_bench.chipdaw",
            "docs/polish2/songs/mockup_rows.chipdaw",
            "docs/batch4a/suites/old/batch3/at27_chopped.chipdaw",
            "docs/batch4a/suites/shots/fx_two.chipdaw",
        ],
        false,
    );
}

#[test]
fn corpus_vrc6_roms_write_what_the_nsf_writes_per_frame() {
    corpus(
        &[
            "docs/songs/v6/layout_3.chipdaw",
            "docs/songs/v6/layout_4.chipdaw",
            "docs/songs/v9/scale_test.chipdaw",
            "docs/batch4a/suites/b4a/b405_locked.chipdaw",
        ],
        true,
    );
}

#[test]
fn the_roms_samples_are_the_editors_at_the_editors_addresses() {
    let p = load("docs/songs/v6/layout_0.chipdaw");
    let b = nsf::build(&p).unwrap();
    assert!(b.image.samples > 0, "a song with DPCM");
    let f = rom::write_rom(&b.image).unwrap();
    // The PRG from $8000: the image's samples sit at $C000 + 64 A, as in the NSF.
    let base = 0x4000;
    let prg = &f[16..16 + 0x8000];
    assert_eq!(&prg[base + b.image.first_sample..base + b.image.samples], &b.image.data[base + b.image.first_sample..base + b.image.samples]);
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
fn over_32_kb_is_refused_in_strict_and_warn_with_a_clear_message() {
    let p = huge();
    for mode in [Mode::Strict, Mode::Warn] {
        match rom::export(&p, mode, checker::Song::new(Target::Nes2A03)) {
            Err(r @ Refused::TooBig { over, .. }) => {
                let m = rom::refusal_message(&r);
                println!("{mode:?}: {m}");
                // The ROM needs the shell and the vectors on top of the NSF's image.
                assert!(over > 0 && m.contains(&format!("{over} bytes over")) && m.contains("32 KB"), "{m}");
            }
            other => panic!("{mode:?}: {:?}", other.map(|e| e.bytes.len())),
        }
    }
}

#[test]
fn the_rom_needs_room_for_the_shell_and_the_vectors_beyond_the_nsf() {
    let p = load("docs/songs/v6/layout_0.chipdaw");
    let b = nsf::build(&p).unwrap();
    // An image that just fits the NSF but not the ROM.
    let mut img = b.image.clone();
    img.samples = 0;
    img.first_sample = 0;
    img.sample_ranges.clear();
    img.code = 0x8000 - 3;
    img.data = vec![0; img.code];
    img.code_end = img.code;
    assert_eq!(nsf::layout_over(img.code, 0), 0, "the NSF holds it");
    let over = rom::write_rom(&img).unwrap_err();
    assert!(over > 0 && over < 200, "{over}");
}

#[test]
fn strict_exports_a_clear_project_and_warn_lists_the_marks() {
    let p = load("docs/songs/v6/layout_0.chipdaw");
    let x = rom::export(&p, Mode::Strict, checker::Song::new(Target::Nes2A03)).expect("clear: Strict exports");
    assert!(x.marks.is_empty() && !x.report.strict_refuses());
    assert_eq!(&x.bytes[..4], b"NES\x1A");
    assert_eq!(x.bytes.len(), 16 + 0x8000 + 0x2000);
    // S-03's measure includes the NMI's overhead; the figure is in the report as info.
    assert!(x.report.infos().any(|f| f.rule == Rule::S03));
    // A project with a studio track (C-03, a mark): Strict refuses, Warn exports.
    let mut song = checker::Song::new(Target::Nes2A03);
    song.tracks.push(checker::Track::new("Pad", VoiceKind::Pulse, Some(chip::driver::LANE_P1)));
    song.tracks.push(checker::Track::new("Studio pad", VoiceKind::Pulse, None));
    assert!(matches!(rom::export(&p, Mode::Strict, song.clone()), Err(Refused::Marks(m)) if m.iter().any(|f| f.rule == Rule::C03)));
    let w = rom::export(&p, Mode::Warn, song).expect("Warn exports");
    assert!(w.marks.iter().any(|f| f.rule == Rule::C03));
    assert_eq!(&w.bytes[..4], b"NES\x1A");
}
