//! EE1: the player as ca65 source assembles to exactly `Engine::code()`.
//!
//! `game_code` is not wired into the app yet (EE2 adds Export ▸ For a game),
//! so the test includes the module's file directly.
//!
//! The ca65 tests need ca65 and ld65 (cc65) on PATH. Without them they say
//! so on stderr and pass without checking (spec question 7 makes cc65 a gate
//! requirement from EE3 on; this ticket only adds the test).

#[path = "../src/game_code.rs"]
mod game_code;

use std::path::{Path, PathBuf};
use std::process::Command;

use chip::engine6502::engine;
use game_code::{player_bytes_at, player_source, Layout, LAYOUT_TODAY};

/// Moved everywhere: code at $C000, zero page at $80, RAM at $0600.
const LAYOUT_MOVED: Layout = Layout { org: 0xC000, zp: 0x80, ram: 0x0600 };

/// A one-byte song "header" the linker puts right after the player; PLAY
/// reads its part of the header there too (`cw_hdr`, EE2), as in an NSF.
const SONG_STUB: &str = ".export cw_song, cw_hdr\n.segment \"CW_SONG\"\ncw_song: .byte $A5\ncw_hdr = cw_song\n";

fn have_cc65() -> bool {
    let ok = |t: &str| Command::new(t).arg("--version").output().is_ok_and(|o| o.status.success());
    if ok("ca65") && ok("ld65") {
        return true;
    }
    eprintln!("SKIPPED: ca65/ld65 (cc65) not found on PATH; the player source was not assembled. Install cc65 to run this check.");
    false
}

fn work_dir(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join("game_code").join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(dir: &Path, tool: &str, args: &[&str]) {
    let out = Command::new(tool).current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{tool} {args:?} failed:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

/// Assembles `source` with the song stub and links it at `at`; returns the
/// player's bytes and the stub's byte after them.
fn assemble(name: &str, source: &str, at: Layout) -> Vec<u8> {
    let dir = work_dir(name);
    std::fs::write(dir.join("player.s"), source).unwrap();
    std::fs::write(dir.join("song.s"), SONG_STUB).unwrap();
    let cfg = format!(
        "MEMORY {{\n  ZP: start = ${:02X}, size = $10, type = rw, file = \"\";\n  RAM: start = ${:04X}, size = $400, type = rw, file = \"\";\n  PRG: start = ${:04X}, size = $1000, type = ro, file = %O;\n}}\nSEGMENTS {{\n  ZEROPAGE: load = ZP, type = zp;\n  BSS: load = RAM, type = bss;\n  CARTWAVE: load = PRG, type = ro;\n  CW_SONG: load = PRG, type = ro;\n}}\n",
        at.zp, at.ram, at.org
    );
    std::fs::write(dir.join("layout.cfg"), cfg).unwrap();
    run(&dir, "ca65", &["player.s", "-o", "player.o"]);
    run(&dir, "ca65", &["song.s", "-o", "song.o"]);
    run(&dir, "ld65", &["-C", "layout.cfg", "-o", "player.bin", "player.o", "song.o"]);
    std::fs::read(dir.join("player.bin")).unwrap()
}

fn with_song(mut code: Vec<u8>) -> Vec<u8> {
    code.push(0xA5);
    code
}

/// The first offset where two byte strings differ (or the shorter's length).
fn first_diff(a: &[u8], b: &[u8]) -> Option<usize> {
    if a == b {
        return None;
    }
    Some(a.iter().zip(b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len())))
}

#[test]
fn source_assembles_to_the_engine_bytes_2a03_and_vrc6() {
    if !have_cc65() {
        return;
    }
    for vrc6 in [false, true] {
        let eng = engine::build_for(vrc6);
        let got = assemble(if vrc6 { "vrc6" } else { "2a03" }, &player_source(vrc6), LAYOUT_TODAY);
        let want = with_song(eng.code().to_vec());
        assert_eq!(first_diff(&got, &want), None, "vrc6 {vrc6}: ca65 bytes ({}) differ from Engine::code() ({} + 1 song byte)", got.len(), eng.code().len());
        eprintln!("vrc6 {vrc6}: ca65/ld65 gave the engine's {} bytes exactly", eng.code().len());
    }
}

#[test]
fn source_relocates_where_the_linker_puts_it() {
    if !have_cc65() {
        return;
    }
    for vrc6 in [false, true] {
        let got = assemble(if vrc6 { "vrc6-moved" } else { "2a03-moved" }, &player_source(vrc6), LAYOUT_MOVED);
        let want = with_song(player_bytes_at(vrc6, LAYOUT_MOVED));
        assert_eq!(first_diff(&got, &want), None, "vrc6 {vrc6}: moved layout");
        assert_ne!(&want[..want.len() - 1], engine::build_for(vrc6).code(), "the moved layout changes operands");
    }
}

/// The check's own proof: one planted wrong byte in the source is caught,
/// at its offset.
#[test]
fn a_planted_fault_is_caught() {
    if !have_cc65() {
        return;
    }
    let src = player_source(false);
    let first = "cw_init:\n        lda #$0F\n";
    assert!(src.contains(first), "INIT starts with lda #$0F");
    let bad = src.replacen(first, "cw_init:\n        lda #$0E\n", 1);
    let got = assemble("planted", &bad, LAYOUT_TODAY);
    let eng = engine::build();
    let at = (eng.init - engine::ORG) as usize + 1;
    assert_eq!(first_diff(&got, &with_song(eng.code().to_vec())), Some(at));
}

#[test]
fn bytes_at_todays_layout_are_the_engine() {
    for vrc6 in [false, true] {
        assert_eq!(player_bytes_at(vrc6, LAYOUT_TODAY), engine::build_for(vrc6).code());
    }
}

#[test]
fn source_names_every_address() {
    for vrc6 in [false, true] {
        let src = player_source(vrc6);
        assert!(src.contains("SPDX-License-Identifier: Zlib"));
        // The copyright holder (the owner, d-2026-12-10-30 (i)).
        assert!(src.contains("\n; Copyright (c) 2026 Jeffrey Scott Frederick\n"), "the zlib header's copyright line");
        assert!(!src.contains("Glintworks"));
        assert!(src.contains(".export cw_init, cw_play"));
        assert!(src.contains(".segment \"ZEROPAGE\"") && src.contains(".segment \"BSS\"") && src.contains(".segment \"CARTWAVE\""));
        // Operands are names: no bare zero-page or RAM address, no $8xxx address.
        for line in src.lines().filter(|l| l.starts_with("        ") && !l.contains(".byte")) {
            let op = line.trim().split_once(' ').map_or("", |x| x.1);
            assert!(!op.starts_with('$') && !op.starts_with("($"), "a bare address: {line}");
        }
        // Every routine the listing names has a label and a comment.
        for name in ["cw_init:", "cw_play:", "play_compute:", "lane:", "note_on:", "apply:", "note_off:", "wmark:", "scale_table:"] {
            assert!(src.contains(&format!("\n{name}\n")), "{name} missing");
        }
        assert_eq!(src.contains("apply_vrc6:"), vrc6);
    }
}
