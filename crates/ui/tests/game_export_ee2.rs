//! EE2 (batch 6 spec §5.1, §5.2 "GE2"; owner d-2026-12-10-23 5, 6): Export ▸
//! For a game. The proof that matters: placed anywhere (as a game's linker
//! places it), the exported music plays the same APU and VRC6 writes,
//! frame by frame, as the NSF export of the same song; several songs share
//! one player; the DPCM samples move with their own segment; and the files'
//! text, assembled by ca65 and linked by ld65, gives exactly the bytes we
//! place in Rust (when cc65 is on PATH; otherwise those checks say so and
//! pass without checking, as EE1's do).

use std::path::{Path, PathBuf};
use std::process::Command;

use chip::engine6502::compile::Reloc;
use ui::export::game_songs::{self, Game, GameLayout, GameMusic, Linked, GAME_TODAY};
use ui::export::{game_files, game_music, game_song_data, write_game, GameInput};
use ui::file::{self, Project};
use ui::nsf::{self, Meta, Player};

const SONGS_2A03: [&str; 7] = [
    "docs/songs/v6/layout_0.chipdaw",
    "docs/batch4a/perf/piano_bench.chipdaw",
    "docs/polish2/songs/mockup_rows.chipdaw",
    "docs/batch4a/suites/old/batch3/at27_chopped.chipdaw",
    "docs/batch4a/suites/old/design/dp01_tapped.chipdaw",
    "docs/batch4a/suites/shots/fx_two.chipdaw",
    "docs/batch4a/suites/old/batch3/at22_out.chipdaw",
];
const SONGS_VRC6: [&str; 5] = [
    "docs/songs/v6/layout_3.chipdaw",
    "docs/songs/v6/layout_4.chipdaw",
    "docs/songs/v9/scale_test.chipdaw",
    "docs/songs/v6/raw_volumes.chipdaw",
    "docs/batch4a/suites/b4a/b405_locked.chipdaw",
];

/// Moved everywhere: code at $9000, zero page at $80, RAM at $0600,
/// samples from $D000.
const GAME_MOVED: GameLayout = GameLayout { org: 0x9000, zp: 0x80, ram: 0x0600, dmc: 0xD000 };

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(rel: &str) -> Project {
    file::load(&root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn input(rel: &str) -> GameInput {
    GameInput { name: Path::new(rel).file_stem().unwrap().to_str().unwrap().to_string(), project: load(rel) }
}

/// The NSF export of `p`, played by the NSF player for `frames` frames:
/// each frame's writes (frame 0 with INIT's).
fn nsf_frames(rel: &str, p: &Project, frames: usize) -> Vec<Vec<(u16, u8)>> {
    let b = nsf::build(p).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
    assert_eq!(b.over, 0, "{rel} fits an NSF");
    let f = nsf::write_nsf(&b.image, &Meta { title: "t".into(), artist: String::new(), copyright: String::new() });
    let mut pl = Player::load(&f).unwrap();
    pl.init().unwrap();
    let mut first = pl.writes().to_vec();
    (0..frames)
        .map(|k| {
            pl.play().unwrap_or_else(|e| panic!("{rel}: NSF frame {k}: {e}"));
            let mut w = std::mem::take(&mut first);
            w.extend_from_slice(pl.writes());
            w
        })
        .collect()
}

/// The editor's $4012 values (the sample's address) for song `k`, mapped to
/// where the export put each sample: the only writes that may differ.
fn dpcm_map(m: &GameMusic, l: &Linked, k: usize) -> Vec<(u8, u8)> {
    let samp = chip::engine6502::engine::Header::new(m.vrc6).samp as usize;
    let g = &m.songs[k];
    g.samples
        .iter()
        .enumerate()
        .filter_map(|(slot, s)| s.map(|n| (g.data[samp + 3 * slot + 1], ((l.dpcm_at[n] - game_songs::DMC_BASE) >> 6) as u8)))
        .collect()
}

/// What `cw_start` writes before the player's INIT: `cw_stop`'s silence.
fn silence(m: &GameMusic) -> Vec<(u16, u8)> {
    let mut v = vec![(0x4015, 0)];
    v.extend(game_songs::silence_regs(m.vrc6).iter().map(|&r| (r, 0)));
    v
}

/// The NSF's frame `f` as the export must write it: $4012 mapped to where
/// the export put the sample; frame 0 led by `cw_stop`'s silence, with
/// `after_init` after INIT's five power-up writes.
fn expected(m: &GameMusic, map: &[(u8, u8)], f: usize, w: &[(u16, u8)], after_init: &[(u16, u8)]) -> Vec<(u16, u8)> {
    let mut w: Vec<(u16, u8)> = w.iter().map(|&(a, v)| if a == 0x4012 { (a, map.iter().find(|x| x.0 == v).map_or(v, |x| x.1)) } else { (a, v) }).collect();
    if f == 0 {
        for (i, x) in after_init.iter().enumerate() {
            w.insert(5 + i, *x);
        }
        let mut s = silence(m);
        s.extend(w);
        w = s;
    }
    w
}

/// Song `k` of `m` placed at `at` plays `want` (the NSF's writes) frame for
/// frame, $4012 mapped; returns the frames compared and the writes.
/// `after_init`: a 2A03 song in a VRC6 export, whose INIT also writes the
/// extra chip's power-up $9003 = $00.
fn same_as_nsf(what: &str, m: &GameMusic, at: GameLayout, k: usize, want: &[Vec<(u16, u8)>], after_init: &[(u16, u8)]) -> (usize, usize) {
    let l = game_songs::link(m, at).unwrap_or_else(|e| panic!("{what}: link {e}"));
    let (got, _) = game_songs::play(&l, k as u8, want.len()).unwrap_or_else(|e| panic!("{what}: {e}"));
    let map = dpcm_map(m, &l, k);
    let mut writes = 0;
    for (f, (g, w)) in got.iter().zip(want).enumerate() {
        let w = expected(m, &map, f, w, after_init);
        assert_eq!(g, &w, "{what}: frame {f} differs");
        writes += w.len();
    }
    (got.len(), writes)
}

/// The frames to compare: the compiled ones, and two seconds more (the
/// loop's next pass, or the silence after the end).
fn frames_of(m: &GameMusic, k: usize) -> usize {
    m.songs[k].facts.frames + 120
}

/// Each song alone, and the songs together as far as they fit 32 KB with
/// their samples: per frame, the export plays what the NSF plays.
fn group(songs: &[&str], vrc6: bool) {
    let (mut frames, mut writes) = (0, 0);
    for rel in songs {
        let m = game_music(&[input(rel)], false).unwrap_or_else(|e| panic!("{rel}: {e}"));
        assert_eq!(m.vrc6, vrc6, "{rel}: the build");
        let want = nsf_frames(rel, &load(rel), frames_of(&m, 0));
        for at in [GAME_TODAY, GAME_MOVED] {
            let r = same_as_nsf(&format!("{rel} alone at ${:04X}", at.org), &m, at, 0, &want, &[]);
            frames += r.0;
            writes += r.1;
        }
        println!("{rel}: {} bytes, {} frames, cycles per frame {} average, {} peak", m.songs[0].data.len(), m.songs[0].facts.frames, m.songs[0].facts.avg_cycles, m.songs[0].facts.peak_cycles);
    }
    // Together: greedily, as many as fit one layout.
    let mut i = 0;
    let mut exports = 0;
    while i < songs.len() {
        let mut j = i + 1;
        while j < songs.len() {
            let ins: Vec<GameInput> = songs[i..=j].iter().map(|r| input(r)).collect();
            let m = game_music(&ins, false).unwrap();
            if game_songs::link(&m, GAME_MOVED).is_err() {
                break;
            }
            j += 1;
        }
        if j - i > 1 {
            let ins: Vec<GameInput> = songs[i..j].iter().map(|r| input(r)).collect();
            let m = game_music(&ins, false).unwrap();
            assert!(m.several());
            for (k, rel) in songs[i..j].iter().enumerate() {
                let want = nsf_frames(rel, &load(rel), frames_of(&m, k));
                for at in [GAME_TODAY, GAME_MOVED] {
                    if game_songs::link(&m, at).is_err() {
                        continue;
                    }
                    let r = same_as_nsf(&format!("{rel} as song {k} of {}", j - i), &m, at, k, &want, &[]);
                    frames += r.0;
                    writes += r.1;
                }
            }
            println!("together: songs {i}..{j}, {} samples", m.samples.len());
            exports += 1;
        }
        i = j;
    }
    println!("{} songs: {frames} frames identical to the NSF, {writes} writes; {exports} multi-song export(s)", songs.len());
    assert!(exports > 0, "at least one export with several songs");
}

#[test]
fn corpus_2a03_songs_play_the_nsfs_writes_alone_and_together() {
    group(&SONGS_2A03, false);
}

#[test]
fn corpus_vrc6_songs_play_the_nsfs_writes_alone_and_together() {
    group(&SONGS_VRC6, true);
}

#[test]
fn a_2a03_song_in_a_vrc6_export_adds_only_the_vrc6_power_up() {
    let (a, v) = (SONGS_2A03[3], SONGS_VRC6[2]);
    let m = game_music(&[input(v), input(a)], false).unwrap();
    assert!(m.vrc6);
    let want = nsf_frames(a, &load(a), frames_of(&m, 1));
    let r = same_as_nsf("2A03 song in a VRC6 export", &m, GAME_MOVED, 1, &want, &[(0x9003, 0)]);
    assert!(r.1 > 0);
}

/// Applies `relocs` to data compiled at `from` to place it at `to`.
fn rebased(data: &[u8], relocs: &[Reloc], to: u16) -> Vec<u8> {
    let mut d = data.to_vec();
    for r in relocs {
        let v = (to as i32 + r.to) as u16;
        d[r.lo as usize] = v as u8;
        d[r.hi as usize] = (v >> 8) as u8;
    }
    d
}

/// Every pointer is listed: the data compiled at one address, its pointers
/// rewritten, is the data compiled at another (each byte of a pointer moves
/// there: $1111 apart). And with its own build the bytes are
/// `compile_loop`'s. Its own proof: one pointer left out is caught.
#[test]
fn every_pointer_in_the_song_data_is_listed() {
    let mut checked = 0;
    for rel in SONGS_2A03.iter().chain(&SONGS_VRC6) {
        let p = load(rel);
        let (a, ra) = game_song_data(&p, 0x4000, None, true).unwrap();
        let (b, rb) = game_song_data(&p, 0x5111, None, true).unwrap();
        let (plain, _) = game_song_data(&p, 0x4000, None, false).unwrap();
        assert_eq!(a, plain, "{rel}: the bytes are compile_loop's");
        assert_eq!(ra.len(), rb.len(), "{rel}");
        assert!(!ra.is_empty(), "{rel} has pointers");
        assert_eq!(rebased(&a, &ra, 0x5111), b, "{rel}: a pointer not listed");
        // The planted fault: leave one pointer out, anywhere in the list.
        for drop in [0, ra.len() / 2, ra.len() - 1] {
            let mut short = ra.clone();
            short.remove(drop);
            assert_ne!(rebased(&a, &short, 0x5111), b, "{rel}: dropping pointer {drop} went unseen");
        }
        checked += ra.len();
    }
    println!("{checked} pointers checked");
}

#[test]
fn the_files_say_how_to_use_them() {
    let m = game_music(&[input(SONGS_2A03[0]), input(SONGS_2A03[3])], false).unwrap();
    let files = game_files(&m);
    let names: Vec<&str> = files.iter().map(|f| f.0).collect();
    assert_eq!(names, ["cartwave.inc", "cartwave_player.s", "cartwave_songs.s", "cartwave_samples.s", "example.cfg", "README.txt"]);
    let text = |n: &str| files.iter().find(|f| f.0 == n).unwrap().1.clone();
    let inc = text("cartwave.inc");
    let readme = text("README.txt");
    assert!(inc.contains("CW_SONGS = 2") && inc.contains("CW_SONG_LAYOUT_0 = 0") && inc.contains("CW_SONG_AT27_CHOPPED = 1"), "{inc}");
    assert!(!text("cartwave_samples.s").contains("Copyright"), "the samples are the user's: no copyright line of ours");
    assert!(readme.contains("3. This notice may not be removed"), "the README carries the whole zlib text");
    for f in ["cartwave_songs.s", "cartwave_player.s", "cartwave.inc"] {
        let t = text(f);
        assert!(t.contains("SPDX-License-Identifier: Zlib") && t.contains("Copyright (c) 2026 Jeffrey Scott Frederick"), "{f}: the license");
        assert!(!t.contains("Glintworks"), "{f}");
    }
    let songs = text("cartwave_songs.s");
    assert!(songs.contains("\ncw_hdr_ram: .res ") && songs.contains("cw_start_1:") && songs.contains("\ncw_busy: .res 1"), "several songs: PLAY's part of the header in RAM, the flag");
    assert!(songs.contains("cw_dmc_table:") && songs.contains("cw_song = cw_dmc_table - "), "several songs share one DMC table");
    assert!(inc.contains(".import cw_start, cw_update\n") && !inc.contains("cw_init\n") && !inc.contains("import cw_init"), "the game imports only cw_start and cw_update: {inc}");
    assert!(readme.contains("never the player's cw_init"), "games never call cw_init");
    assert!(songs.contains("<((cw_dpcm_0 - $C000) >> 6)"), "the samples' addresses are labels");
    assert!(!songs.lines().any(|l| l.contains(".word $")), "no pointer as a number");
    assert!(readme.contains("jsr cw_start") && readme.contains("zlib") && readme.contains("nesdev.org/wiki/DMA"), "{readme}");
    assert!(!readme.contains("not measured"), "the cycles are measured: {readme}");
    // One song: no RAM copy, cw_start goes straight to the player.
    let one = game_music(&[input(SONGS_2A03[3])], false).unwrap();
    let s1 = game_songs::songs_source(&one);
    assert!(s1.contains("cw_song:\ncw_hdr:\ncw_song_0:") && s1.contains("        jsr cw_init\n") && !s1.contains("cw_song: .res"));
    assert_eq!(game_songs::samples_source(&one).contains("nothing to link"), one.samples.is_empty());
    // Written to a folder.
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("game_export_ee2").join("written");
    let _ = std::fs::remove_dir_all(&dir);
    let w = write_game(&m, &dir).unwrap();
    assert_eq!(w.len(), 6);
    assert_eq!(std::fs::read_to_string(dir.join("cartwave.inc")).unwrap(), inc);
}

#[test]
fn songs_for_another_build_or_too_strict_are_refused_with_words() {
    // Don't export, with something that sounds different (layout_0's VRC6
    // parts in a 2A03 song: the checker's marks): refused, named.
    let p = load(SONGS_2A03[0]);
    let c = ui::hw_export::check(&p, ui::hw_export::Target::Nsf, true);
    assert!(c.marks > 0, "layout_0 has marks");
    let ins = [input(SONGS_2A03[0]), input(SONGS_2A03[6])];
    let why = game_music(&ins, true).unwrap_err();
    assert!(why.starts_with("layout_0: "), "{why}");
    assert!(game_music(&ins, false).is_ok(), "Export the NES version exports it");
    assert_eq!(game_music(&[], false).unwrap_err(), "No song to export.");
}

// ---------------------------------------------------------------------------
// ca65 and ld65 (cc65): the files' text gives exactly the bytes we place.
// ---------------------------------------------------------------------------

fn have_cc65() -> bool {
    let ok = |t: &str| Command::new(t).arg("--version").output().is_ok_and(|o| o.status.success());
    if ok("ca65") && ok("ld65") {
        return true;
    }
    eprintln!("SKIPPED: ca65/ld65 (cc65) not found on PATH; the exported files were not assembled. Install cc65 to run this check.");
    false
}

fn run(dir: &Path, tool: &str, args: &[&str]) {
    let out = Command::new(tool).current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{tool} {args:?} failed:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// Assembles the export's files and links them at `at` into $8000-$FFFF.
fn assembled(name: &str, m: &GameMusic, at: GameLayout) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("game_export_ee2").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    write_game(m, &dir).unwrap();
    let l = game_songs::link(m, at).unwrap();
    let pre = if at.org > 0x8000 { format!("  PRE: start = $8000, size = ${:04X}, type = ro, file = %O, fill = yes;\n", at.org - 0x8000) } else { String::new() };
    let cfg = format!(
        "MEMORY {{\n  ZP: start = ${:02X}, size = $10, type = rw, file = \"\";\n  RAM: start = ${:04X}, size = $400, type = rw, file = \"\";\n{pre}  PRG: start = ${:04X}, size = ${:04X}, type = ro, file = %O, fill = yes;\n}}\nSEGMENTS {{\n  ZEROPAGE: load = ZP, type = zp;\n  BSS: load = RAM, type = bss;\n  CARTWAVE: load = PRG, type = ro;\n  DMC: load = PRG, type = ro, start = ${:04X}, optional = yes;\n}}\n",
        at.zp,
        at.ram,
        at.org,
        0x10000 - at.org as usize,
        l.dmc
    );
    std::fs::write(dir.join("test.cfg"), cfg).unwrap();
    for f in ["cartwave_player", "cartwave_songs", "cartwave_samples"] {
        run(&dir, "ca65", &[&format!("{f}.s"), "-o", &format!("{f}.o")]);
    }
    run(&dir, "ld65", &["-C", "test.cfg", "-o", "out.bin", "cartwave_player.o", "cartwave_songs.o", "cartwave_samples.o"]);
    // The example layout links too, with a game's own (empty) parts.
    std::fs::write(dir.join("game.s"), ".segment \"HEADER\"\n.byte \"NES\",$1A,2,1,0,0,0,0,0,0,0,0,0,0\n.segment \"VECTORS\"\n.word 0,0,0\n").unwrap();
    run(&dir, "ca65", &["game.s", "-o", "game.o"]);
    run(&dir, "ld65", &["-C", "example.cfg", "-o", "game.nes", "game.o", "cartwave_player.o", "cartwave_songs.o", "cartwave_samples.o"]);
    std::fs::read(dir.join("out.bin")).unwrap()
}

#[test]
fn ca65_and_ld65_give_the_bytes_we_place() {
    if !have_cc65() {
        return;
    }
    let groups: [(&str, Vec<&str>); 3] = [("2a03-two", vec![SONGS_2A03[0], SONGS_2A03[3]]), ("2a03-one", vec![SONGS_2A03[4]]), ("vrc6-two", vec![SONGS_VRC6[3], SONGS_VRC6[4]])];
    for (name, songs) in groups {
        let m = game_music(&songs.iter().map(|r| input(r)).collect::<Vec<_>>(), false).unwrap();
        for (lname, at) in [("today", GAME_TODAY), ("moved", GAME_MOVED)] {
            let got = assembled(&format!("{name}-{lname}"), &m, at);
            let want = game_songs::link(&m, at).unwrap();
            assert_eq!(got.len(), 0x8000, "{name} {lname}: $8000-$FFFF");
            let diff = got.iter().zip(&want.rom).position(|(a, b)| a != b);
            assert_eq!(diff.map(|d| 0x8000 + d), None, "{name} {lname}: the first differing address");
            eprintln!("{name} at {lname}: ca65/ld65 gave the {} bytes we place exactly (player, {} song(s), {} sample(s))", want.end - at.org, m.songs.len(), m.samples.len());
        }
    }
}

/// The ca65 check's own proof: a planted wrong byte in the songs file is caught.
#[test]
fn a_planted_fault_in_the_songs_file_is_caught() {
    if !have_cc65() {
        return;
    }
    let m = game_music(&[input(SONGS_2A03[0]), input(SONGS_2A03[3])], false).unwrap();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("game_export_ee2").join("planted");
    let _ = std::fs::remove_dir_all(&dir);
    write_game(&m, &dir).unwrap();
    let src = std::fs::read_to_string(dir.join("cartwave_songs.s")).unwrap();
    let bad = src.replacen("        .word cw_song_1+", "        .word cw_song_0+", 1);
    assert_ne!(src, bad);
    std::fs::write(dir.join("cartwave_songs.s"), bad).unwrap();
    for f in ["cartwave_player", "cartwave_songs", "cartwave_samples"] {
        run(&dir, "ca65", &[&format!("{f}.s"), "-o", &format!("{f}.o")]);
    }
    let cfg = "MEMORY {\n  ZP: start = $00, size = $10, type = rw, file = \"\";\n  RAM: start = $0300, size = $400, type = rw, file = \"\";\n  PRG: start = $8000, size = $4000, type = ro, file = %O, fill = yes;\n  DPCM: start = $C000, size = $4000, type = ro, file = %O, fill = yes;\n}\nSEGMENTS {\n  ZEROPAGE: load = ZP, type = zp;\n  BSS: load = RAM, type = bss;\n  CARTWAVE: load = PRG, type = ro;\n  DMC: load = DPCM, type = ro, align = 64;\n}\n";
    std::fs::write(dir.join("test.cfg"), cfg).unwrap();
    run(&dir, "ld65", &["-C", "test.cfg", "-o", "out.bin", "cartwave_player.o", "cartwave_songs.o", "cartwave_samples.o"]);
    let got = std::fs::read(dir.join("out.bin")).unwrap();
    assert_ne!(got, game_songs::link(&m, GAME_TODAY).unwrap().rom, "the planted pointer went unseen");
}

/// Every project file in the repository the NSF export takes: each song
/// exported alone, placed at the moved layout, plays the NSF's writes frame
/// for frame; and again as one of several songs (up to three of one build
/// in an export, as many as fit), each started on the machine the song
/// before it played on. By default a seeded sample (a few files, two VRC6
/// songs that make one multi-song export); `EE2_ALL=1` takes them all (the
/// nightly full lane):
///   EE2_ALL=1 cargo test --release -p ui --test game_export_ee2 corpus_ -- --nocapture
#[test]
fn corpus_plays_the_nsfs_writes() {
    let all = std::env::var("EE2_ALL").is_ok_and(|v| v == "1");
    let mut files = Vec::new();
    let mut stack = vec![root().join("docs")];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "chipdaw" || x == "cartwave") {
                files.push(p);
            }
        }
    }
    files.sort();
    if !all {
        files = sample(&files, 4);
        for rel in [SONGS_VRC6[3], SONGS_VRC6[4]] {
            files.push(root().join(rel));
        }
    }
    let (mut songs, mut skipped, mut frames, mut writes) = (0, 0, 0usize, 0usize);
    let mut kept: Vec<(String, Project, bool)> = Vec::new();
    let (mut sum_avg, mut max_peak) = (0u64, 0u32);
    for f in &files {
        let rel = f.strip_prefix(root()).unwrap().display().to_string();
        let Ok(p) = file::load(f) else {
            skipped += 1;
            continue;
        };
        let ok = nsf::build(&p).is_ok_and(|b| b.over == 0);
        if !ok || p.target == ui::target::Target::None {
            skipped += 1;
            continue;
        }
        let m = match game_music(&[GameInput { name: "song".into(), project: p.clone() }], false) {
            Ok(m) => m,
            Err(e) => {
                println!("SKIP {rel}: {e}");
                skipped += 1;
                continue;
            }
        };
        let want = nsf_frames(&rel, &p, frames_of(&m, 0));
        let r = same_as_nsf(&rel, &m, GAME_MOVED, 0, &want, &[]);
        frames += r.0;
        writes += r.1;
        songs += 1;
        sum_avg += m.songs[0].facts.avg_cycles as u64;
        max_peak = max_peak.max(m.songs[0].facts.peak_cycles);
        kept.push((rel, p, m.vrc6));
    }
    // Several songs: consecutive ones of one build, three at a time (or two).
    let (mut together, mut exports, mut tframes) = (0usize, 0usize, 0usize);
    let mut i = 0;
    while i < kept.len() {
        let mut done = false;
        for len in [3, 2] {
            let group: Vec<&(String, Project, bool)> = kept[i..].iter().take(len).collect();
            if group.len() < 2 || group.iter().any(|g| g.2 != group[0].2) {
                continue;
            }
            let ins: Vec<GameInput> = group.iter().map(|g| GameInput { name: Path::new(&g.0).file_stem().unwrap().to_str().unwrap().to_string(), project: g.1.clone() }).collect();
            let Ok(m) = game_music(&ins, false) else { continue };
            let Ok(l) = game_songs::link(&m, GAME_MOVED) else { continue };
            // One machine: each song started after the one before has played.
            let mut g = Game::new(&l, 0xFF);
            for (k, gi) in group.iter().enumerate() {
                let n = frames_of(&m, k);
                let want = nsf_frames(&gi.0, &gi.1, n);
                let map = dpcm_map(&m, &l, k);
                let (mut first, _) = g.start(k as u8, None).unwrap();
                for (f, w) in want.iter().enumerate() {
                    let (mut got, _) = g.frame().unwrap();
                    if f == 0 {
                        first.append(&mut got);
                        got = std::mem::take(&mut first);
                    }
                    assert_eq!(got, expected(&m, &map, f, w, &[]), "{} as song {k} of {}: frame {f}", gi.0, group.len());
                }
                together += 1;
                tframes += n;
            }
            exports += 1;
            i += group.len();
            done = true;
            break;
        }
        if !done {
            i += 1;
        }
    }
    println!("several songs: {together} songs in {exports} exports identical to their NSF frame for frame ({tframes} frames), each started after the one before");
    println!("corpus ({}): {songs} songs identical to their NSF frame for frame ({frames} frames, {writes} writes); {skipped} files skipped (no NES export); mean of averages {} cycles, highest peak {max_peak}", if all { "all" } else { "a seeded sample" }, sum_avg / songs.max(1) as u64);
    assert!(songs > 0);
    assert!(exports > 0, "at least one export with several songs");
    assert!(kept.iter().any(|k| k.2), "a VRC6 song");
}

/// `n` files picked from `files` by a fixed seed (the same every run).
fn sample(files: &[PathBuf], n: usize) -> Vec<PathBuf> {
    let mut x: u64 = 0x05EE_DEE2;
    let mut out: Vec<PathBuf> = Vec::new();
    while out.len() < n.min(files.len()) {
        x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let f = &files[(x >> 33) as usize % files.len()];
        if !out.contains(f) {
            out.push(f.clone());
        }
    }
    out
}

/// Fable's R1: a game whose NMI calls `cw_update` before its first
/// `cw_start`, with RAM cleared at reset (the README asks for it): nothing
/// is written and nothing hangs.
#[test]
fn cw_update_before_the_first_cw_start_writes_nothing_on_cleared_ram() {
    for songs in [vec![SONGS_2A03[3]], vec![SONGS_2A03[3], SONGS_2A03[6]], vec![SONGS_VRC6[3], SONGS_VRC6[4]]] {
        let m = game_music(&songs.iter().map(|r| input(r)).collect::<Vec<_>>(), false).unwrap();
        let l = game_songs::link(&m, GAME_MOVED).unwrap();
        let mut g = Game::new(&l, 0);
        for f in 0..30 {
            assert_eq!(g.frame().unwrap().0, [], "{songs:?}: frame {f} before cw_start");
        }
    }
}

// ---------------------------------------------------------------------------
// Fable's review E1, E3, E5, E6: switching songs, an NMI during cw_start,
// cw_stop, a song number past the last, RAM as a game leaves it.
// ---------------------------------------------------------------------------

/// Plays song `a` for `frames_a` frames, then `cw_start`s song `b` on the
/// same machine (its RAM first filled with `fill`) and checks every frame of
/// `b` against `b`'s NSF from its first frame on.
fn switch(what: &str, m: &GameMusic, a: usize, frames_a: usize, b: usize, rel_b: &str, fill: u8) -> usize {
    let l = game_songs::link(m, GAME_MOVED).unwrap();
    let mut g = Game::new(&l, fill);
    g.start(a as u8, None).unwrap();
    for _ in 0..frames_a {
        g.frame().unwrap();
    }
    let n = frames_of(m, b);
    let want = nsf_frames(rel_b, &load(rel_b), n);
    let map = dpcm_map(m, &l, b);
    let (mut first, _) = g.start(b as u8, None).unwrap();
    for (f, w) in want.iter().enumerate() {
        let (mut got, _) = g.frame().unwrap();
        if f == 0 {
            first.append(&mut got);
            got = std::mem::take(&mut first);
        }
        assert_eq!(got, expected(m, &map, f, w, &[]), "{what}: frame {f} of the second song differs");
    }
    n
}

#[test]
fn starting_another_song_silences_the_last_and_plays_the_new_one_exactly() {
    // 2A03: layout_0 (a kit, DMC samples, two vibrato leads) to at27_chopped and back.
    let m = game_music(&[input(SONGS_2A03[0]), input(SONGS_2A03[3])], false).unwrap();
    let mut frames = switch("2A03 song 0 to 1", &m, 0, 400, 1, SONGS_2A03[3], 0xFF);
    frames += switch("2A03 song 1 to 0", &m, 1, 400, 0, SONGS_2A03[0], 0x00);
    // The extra chip: raw_volumes to b405_locked (both play its voices).
    let v = game_music(&[input(SONGS_VRC6[3]), input(SONGS_VRC6[4])], false).unwrap();
    assert!(v.vrc6);
    frames += switch("VRC6 song 0 to 1", &v, 0, 400, 1, SONGS_VRC6[4], 0xFF);
    // cw_start's first writes silence every voice before INIT: the 2A03's
    // length counters ($4015 = $00) and the extra chip's enable bits.
    let l = game_songs::link(&v, GAME_MOVED).unwrap();
    let mut g = Game::new(&l, 0xFF);
    g.start(0, None).unwrap();
    for _ in 0..200 {
        g.frame().unwrap();
    }
    let (w, _) = g.start(1, None).unwrap();
    assert_eq!(&w[..4], &[(0x4015, 0), (0x9002, 0), (0xA002, 0), (0xB002, 0)], "{w:x?}");
    println!("{frames} frames after a switch, identical to the NSF");
}

#[test]
fn cw_stop_silences_every_voice_and_cw_update_then_plays_nothing() {
    let v = game_music(&[input(SONGS_VRC6[3]), input(SONGS_VRC6[4])], false).unwrap();
    let l = game_songs::link(&v, GAME_MOVED).unwrap();
    let mut g = Game::new(&l, 0);
    g.start(0, None).unwrap();
    for _ in 0..200 {
        g.frame().unwrap();
    }
    assert_eq!(g.stop().unwrap(), [(0x4015, 0), (0x9002, 0), (0xA002, 0), (0xB002, 0)]);
    for f in 0..60 {
        assert_eq!(g.frame().unwrap().0, [], "frame {f} after cw_stop");
    }
    // Any number past the last song stops too (CW_STOP is $FF); stopped, nothing plays.
    assert_eq!(g.start(2, None).unwrap().0, [(0x4015, 0), (0x9002, 0), (0xA002, 0), (0xB002, 0)]);
    assert_eq!(g.frame().unwrap().0, []);
}

/// E3: an NMI calling `cw_update` anywhere inside `cw_start` changes
/// nothing (the frame it would play is skipped, as the flag says); its own
/// proof: calling the player's `cw_play` there instead breaks the song.
#[test]
fn an_nmi_in_the_middle_of_cw_start_cant_break_the_song() {
    for (what, songs) in [("several", vec![SONGS_2A03[0], SONGS_2A03[3]]), ("one", vec![SONGS_2A03[3]])] {
        let m = game_music(&songs.iter().map(|r| input(r)).collect::<Vec<_>>(), false).unwrap();
        let l = game_songs::link(&m, GAME_MOVED).unwrap();
        let k = (songs.len() - 1) as u8;
        // The run with no NMI: cw_start's writes and cycles, then 120 frames.
        let run = |nmi: Option<(u64, u16)>| -> Result<Vec<Vec<(u16, u8)>>, String> {
            let mut g = Game::new(&l, 0xFF);
            g.start(0, None)?;
            for _ in 0..50 {
                g.frame()?;
            }
            let mut out = vec![g.start(k, nmi)?.0];
            for _ in 0..120 {
                out.push(g.frame()?.0);
            }
            Ok(out)
        };
        let clean = run(None).unwrap();
        let cycles = {
            let mut g = Game::new(&l, 0xFF);
            g.start(0, None).unwrap();
            for _ in 0..50 {
                g.frame().unwrap();
            }
            g.start(k, None).unwrap().1 as u64
        };
        let (mut tried, mut broken) = (0, 0);
        // From 30 cycles in to 15 before its end: cw_start has set its flag
        // and not yet cleared it (an NMI outside that plays a frame, as it should).
        for at in (30..cycles - 15).step_by(37) {
            assert_eq!(run(Some((at, l.update))).unwrap(), clean, "{what}: an NMI {at} cycles into cw_start changed the song");
            if run(Some((at, l.play))).map_or(true, |r| r != clean) {
                broken += 1;
            }
            tried += 1;
        }
        println!("{what}: cw_start takes {cycles} cycles; an NMI at {tried} points changed nothing; cw_play unguarded broke it at {broken}");
        assert!(broken > 0, "{what}: the planted fault (cw_play in the NMI) went unseen");
    }
}

/// The RAM budgets (the owner, d-2026-12-10-52): one song, 2A03 at most
/// 160 bytes and VRC6 at most 200; several songs, 2A03 at most 160 and
/// VRC6 at most 250 (the player's RAM, PLAY's part of the header copied,
/// `cw_busy`).
#[test]
fn the_exports_fit_their_ram_budgets() {
    let one_2a03 = game_music(&[input(SONGS_2A03[3])], false).unwrap();
    let two_2a03 = game_music(&[input(SONGS_2A03[3]), input(SONGS_2A03[6])], false).unwrap();
    let one_vrc6 = game_music(&[input(SONGS_VRC6[4])], false).unwrap();
    let two_vrc6 = game_music(&[input(SONGS_VRC6[3]), input(SONGS_VRC6[4])], false).unwrap();
    for (what, m, budget) in [("one 2A03", &one_2a03, 160), ("several 2A03", &two_2a03, 160), ("one VRC6", &one_vrc6, 200), ("several VRC6", &two_vrc6, 250)] {
        println!("{what}: {} bytes of RAM (budget {budget})", m.ram_bytes());
        assert!(m.ram_bytes() <= budget, "{what}: {} bytes of RAM, over {budget}", m.ram_bytes());
    }
    // And the songs files reserve exactly that.
    for m in [&two_2a03, &two_vrc6] {
        let (_, pf_len) = m.pf();
        assert!(game_songs::songs_source(m).contains(&format!("cw_hdr_ram: .res {pf_len}\n")));
    }
}

/// Song `k` of a placed export rendered as a game plays it (`cw_start`, then
/// `cw_update` at every NTSC frame tick, each write handed to the console at
/// its cycle), the way `nsf::render` renders an NSF. With `aligned` (the
/// NSF's frame 0, $4012 mapped), frame 0 is the NSF's and every later write
/// is taken 9 cycles earlier: what is left is the player's own difference.
fn render_game(m: &GameMusic, l: &Linked, k: u8, samples: usize, aligned: Option<&[(u64, u16, u8)]>) -> Vec<f32> {
    let mut synth = chip::synth::Synth::new(48_000.0);
    synth.set_vrc6(m.vrc6);
    for (i, b) in synth.rom.iter_mut().enumerate() {
        *b = l.rom[0x4000 + i];
    }
    let mut g = Game::new(l, 0);
    // The NMI as late after the frame tick as cw_start's $4017 write (the APU
    // frame counter's reset) is after the NSF INIT's (its 2nd write, cycle 17):
    // the frame counter then runs in step with the NSF's.
    let first = g.start_timed(k).unwrap();
    let delay = first.iter().find(|w| w.1 == 0x4017).map_or(0, |w| w.0.saturating_sub(17));
    let mut out = vec![0f32; samples];
    let mut queue: std::collections::VecDeque<(u64, u16, u8)> = Default::default();
    let play = |synth: &mut chip::synth::Synth, queue: &mut std::collections::VecDeque<(u64, u16, u8)>, end: u64| {
        while let Some(&(at, a, v)) = queue.front() {
            if at >= end {
                break;
            }
            synth.run_until(at);
            synth.write(a, v);
            queue.pop_front();
        }
    };
    let mut f = 0;
    for blk in out.chunks_mut(4096) {
        for chunk in blk.chunks_mut(chip::blep::MAX_FRAMES) {
            let end = synth.cycle_for_samples(chunk.len());
            loop {
                let t = chip::engine6502::frame_cycle(f);
                if t >= end {
                    break;
                }
                play(&mut synth, &mut queue, t);
                synth.run_until(t);
                let w = g.frame_timed_after(delay).unwrap();
                match aligned {
                    Some(frame0) if f == 0 => queue.extend(frame0.iter().copied()),
                    Some(_) => queue.extend(w.into_iter().map(|(c, a, v)| (c - delay - 9, a, v))),
                    None => {
                        if f == 0 {
                            queue.extend(first.iter().map(|&(c, a, v)| (c.saturating_sub(delay), a, v)));
                        }
                        queue.extend(w.into_iter().map(|(c, a, v)| (c - delay, a, v)));
                    }
                }
                f += 1;
            }
            play(&mut synth, &mut queue, end);
            synth.render(chunk);
        }
    }
    out
}

/// The rendered sound of a game export against its songs' NSFs. The writes
/// are the NSF's frame for frame (above); within each frame after the first,
/// each comes 9 cycles later than the NSF's (give or take a DMC fetch's 3-4) (`cw_update`'s check
/// before the player's flush), whatever the layout; so the game sounds as the
/// NSF does, 9 cycles (5 µs) later in each frame. Frame 0 differs by
/// `cw_start` (the silence, the copy) and is left out.
///
/// The rendered sound: as a game plays it, it differs from the NSF's by
/// where the song starts (the oscillators' phases, the frame counter's
/// reset: the game's own timing) and those 9 cycles; printed. With frame 0
/// taken from the NSF and the 9 cycles taken off, it is the NSF's sample for
/// sample, but for a DMC fetch landing on the other side of a write (songs
/// with DMC samples: at least 60 dB under the song).
#[test]
fn a_game_export_plays_each_write_9_cycles_after_the_nsf() {
    let (mut checked, mut off) = (0usize, 0usize);
    for (what, songs) in [("one", vec![SONGS_2A03[3]]), ("several", vec![SONGS_2A03[0], SONGS_2A03[3]]), ("several VRC6", vec![SONGS_VRC6[3], SONGS_VRC6[4]])] {
        let m = game_music(&songs.iter().map(|r| input(r)).collect::<Vec<_>>(), false).unwrap();
        for at in [GAME_TODAY, GAME_MOVED] {
            let l = game_songs::link(&m, at).unwrap();
            for (k, rel) in songs.iter().enumerate() {
                let p = load(rel);
                let b = nsf::build(&p).unwrap();
                let f = nsf::write_nsf(&b.image, &Meta { title: "t".into(), artist: String::new(), copyright: String::new() });
                let n = (b.frames + 120) * 800;
                let r = nsf::render(&f, &mut chip::synth::Synth::new(48_000.0), n, 4096).unwrap();
                let map = dpcm_map(&m, &l, k);
                let mut g = Game::new(&l, 0);
                g.start_timed(k as u8).unwrap();
                for (fr, want) in r.frames.iter().enumerate() {
                    let t = chip::engine6502::frame_cycle(fr);
                    let got: Vec<(u32, u16, u8)> = g.frame_timed().unwrap().into_iter().map(|(c, a, v)| ((c - t) as u32, a, v)).collect();
                    if fr == 0 {
                        continue;
                    }
                    let want: Vec<(u32, u16, u8)> = want.iter().map(|&(c, a, v)| (c + 9, a, if a == 0x4012 { map.iter().find(|x| x.0 == v).map_or(v, |x| x.1) } else { v })).collect();
                    assert_eq!(got.iter().map(|w| (w.1, w.2)).collect::<Vec<_>>(), want.iter().map(|w| (w.1, w.2)).collect::<Vec<_>>(), "{what}: {rel} frame {fr}");
                    for (g, w) in got.iter().zip(&want) {
                        // A DMC fetch halts the CPU 3-4 cycles; shifted 9 cycles, one
                        // can land on the other side of a write.
                        let d = g.0 as i64 - w.0 as i64;
                        assert!(d.abs() <= 4, "{what} at ${:04X}: {rel} frame {fr}: a write {d} cycles off the NSF's + 9", at.org);
                        off += (d != 0) as usize;
                    }
                    checked += got.len();
                }
                if at == GAME_TODAY {
                    let level = |got: &[f32]| {
                        let (mut diff, mut sig, mut same) = (0f64, 0f64, 0usize);
                        for (a, b) in got.iter().zip(&r.samples) {
                            diff += ((a - b) as f64).powi(2);
                            sig += (*b as f64).powi(2);
                            same += (a == b) as usize;
                        }
                        (if diff == 0.0 { f64::INFINITY } else { 10.0 * (sig / diff).log10() }, same)
                    };
                    let played = level(&render_game(&m, &l, k as u8, n, None));
                    let frame0: Vec<(u64, u16, u8)> = r.frames[0].iter().map(|&(c, a, v)| (c as u64, a, if a == 0x4012 { map.iter().find(|x| x.0 == v).map_or(v, |x| x.1) } else { v })).collect();
                    let aligned = level(&render_game(&m, &l, k as u8, n, Some(&frame0)));
                    let dmc = !m.songs[k].samples.iter().all(Option::is_none);
                    println!("{what}: {rel} as song {k}: {n} samples. As played, the difference is {:.1} dB under the song; aligned, {} samples identical, the difference {:.1} dB under", played.0, aligned.1, aligned.0);
                    if dmc {
                        assert!(aligned.0 >= 60.0, "{what}: {rel}: aligned, only {:.1} dB under", aligned.0);
                    } else {
                        assert_eq!(aligned.1, n, "{what}: {rel}: aligned, not sample for sample");
                    }
                }
            }
        }
    }
    println!("{checked} writes: {} at the NSF's cycle + 9, {off} within 4 cycles of it (a DMC fetch)", checked - off);
}

