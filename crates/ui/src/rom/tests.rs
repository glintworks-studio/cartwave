//! The ROM's header, vectors, layout and limits, and the committed shell
//! files (`docs/rom/`) against what the assembler writes now.

use super::*;
use std::path::Path;

fn image(vrc6: bool, code: usize, samples: usize, first: usize) -> Image {
    let e = chip::engine6502::engine::build_for(vrc6);
    let base = 0x4000;
    let end = if samples > 0 { base + samples } else { code };
    let sample_ranges = if samples > 0 { vec![((0xC000 + first) as u16, (0xC000 + samples).min(0xFFFF) as u16)] } else { vec![] };
    Image { load: 0x8000, init: e.init, play: e.play, vrc6, data: vec![0xEA; end], code, code_end: code, sample_ranges, samples, first_sample: first, length_ms: 1000, looping: false }
}

#[test]
fn header_bytes_nrom_and_vrc6() {
    let h = header(false);
    // "NES" $1A, PRG 2 x 16 KB, CHR 1 x 8 KB, flags 6 (mapper low nibble 0), flags 7 (NES 2.0).
    assert_eq!(&h[..8], &[b'N', b'E', b'S', 0x1A, 2, 1, 0x00, 0x08]);
    assert_eq!(&h[8..], &[0; 8], "no submapper, no RAM, NTSC timing, no expansion");
    // Mapper 24 = $18: low nibble 8 in flags 6, high nibble 1 in flags 7.
    let h = header(true);
    assert_eq!(&h[..8], &[b'N', b'E', b'S', 0x1A, 2, 1, 0x80, 0x18]);
    assert_eq!(&h[8..], &[0; 8]);
}

#[test]
fn file_size_and_vectors() {
    for vrc6 in [false, true] {
        let img = image(vrc6, 3000, 0, 0);
        let f = write_rom(&img).unwrap();
        assert_eq!(f.len(), HEADER + PRG + CHR);
        let v = |a: usize| u16::from_le_bytes([f[HEADER + a - 0x8000], f[HEADER + a - 0x8000 + 1]]);
        let org = place(&img).unwrap();
        let sh = shell(org, img.init, img.play, vrc6);
        assert_eq!((v(0xFFFA), v(0xFFFC), v(0xFFFE)), (sh.nmi, sh.reset, sh.irq));
        // The shell sits right under the vectors; the engine and song are where the NSF has them.
        assert_eq!(org as usize + sh.bytes.len(), 0x10000 - VECTORS);
        assert_eq!(&f[HEADER..HEADER + 3000], &img.data[..]);
        assert!(f[HEADER + 3000..HEADER + 3000 + 16].iter().all(|&b| b == 0xFF), "free PRG is $FF");
        assert!(f[HEADER + PRG..].iter().all(|&b| b == 0), "CHR is blank");
        // The reset vector is in the fixed bank ($E000-$FFFF) for the VRC6.
        assert!(sh.reset >= 0xE000);
    }
}

#[test]
fn nrom_shell_has_no_vrc6_writes_and_vrc6_shell_sets_the_banks() {
    let a = shell(0xF000, 0x8000, 0x8100, false);
    let b = shell(0xF000, 0x8000, 0x8100, true);
    assert!(!a.source.contains("VRC6"));
    assert!(b.source.contains("sta VRC6_PRG16") && b.source.contains("sta VRC6_PRG8") && b.source.contains("stx VRC6_FREQ"));
    assert!(b.bytes.len() > a.bytes.len());
    // No SEI after reset, no CLI, no BRK: the shell never opens the IRQ line.
    for s in [&a, &b] {
        assert!(!s.source.contains("cli") && !s.source.contains("brk"));
    }
}

#[test]
fn limits_32kb_less_the_shell_and_the_vectors() {
    for vrc6 in [false, true] {
        let n = shell(0xF000, 0x8000, 0x8100, vrc6).bytes.len();
        let room = PRG - VECTORS - n;
        assert!(place(&image(vrc6, room, 0, 0)).is_ok(), "{room} bytes fit");
        assert_eq!(place(&image(vrc6, room + 1, 0, 0)), Err(1), "one byte more is one over");
        assert_eq!(place(&image(vrc6, room + 100, 0, 0)), Err(100));
    }
}

#[test]
fn samples_keep_the_vectors_and_the_shell_apart() {
    let n = shell(0xF000, 0x8000, 0x8100, false).bytes.len();
    // Samples from $C000 + 1,024 over 2,000 bytes: the tail is free, the shell goes there.
    let img = image(false, 5000, 0x400 + 2000, 0x400);
    assert_eq!(place(&img), Ok((0x10000 - VECTORS - n) as u16));
    // Samples reaching $FFF0 leave no tail: NROM puts the shell after the song; the VRC6 in the fixed bank.
    let top = 0x4000 - 16;
    let first = top - 4000;
    let mut img = image(false, 3000, top, first);
    assert_eq!(place(&img), Ok(0x8000 + 3000), "NROM: between the song and the samples");
    img.vrc6 = true;
    let n6 = shell(0xF000, 0x8000, 0x8100, true).bytes.len();
    // Samples from $F050: the fixed bank ($E000-$FFFF) has room below them.
    assert_eq!(place(&img), Ok(0xE000), "VRC6: the fixed bank's first gap");
    // Samples over the whole fixed bank but its last 10 bytes: no room, the bytes short.
    let img = image(true, 3000, top, 0x2000);
    assert_eq!(place(&img), Err(0x4000 + top + n6 + VECTORS - PRG), "VRC6: the fixed bank has no room");
    // The vectors over the last sample bytes: refused with the exact bytes.
    let img = image(false, 3000, 0x4000, 0x4000 - 100);
    assert!(matches!(place(&img), Err(o) if o > 0));
    // The song data spilled past the samples (D-03): the shell goes in the tail after it.
    let n = shell(0xF000, 0x8000, 0x8100, false).bytes.len();
    let img = image(false, 0x5000, 0x400 + 2000, 0x400);
    assert_eq!(place(&img), Ok((0x10000 - VECTORS - n) as u16));
    // ... and when the data reaches into the tail, the shell has no room: the bytes short.
    let img = Image { code_end: 0x8000 - VECTORS - n + 7, ..img };
    assert_eq!(place(&img), Err(7));
}

#[test]
fn too_big_message_says_how_much() {
    let r = Refused::TooBig { over: 1234, report: checker::Report::default() };
    let m = refusal_message(&r);
    assert!(m.contains("32 KB") && m.contains("1234 bytes over"), "{m}");
}

#[test]
fn player_refuses_what_it_cannot_run() {
    assert!(Player::load(b"NESM\x1A").is_err());
    let mut f = write_rom(&image(false, 100, 0, 0)).unwrap();
    f[6] = 0x40; // mapper 4
    assert!(Player::load(&f).is_err());
    let mut f = write_rom(&image(false, 100, 0, 0)).unwrap();
    f[7] = 0; // iNES 1.0
    assert!(Player::load(&f).is_err());
    let mut f = write_rom(&image(false, 100, 0, 0)).unwrap();
    f[12] = 1; // PAL
    assert!(Player::load(&f).is_err());
}

/// The files in `docs/rom/` are the shell as assembled now.
/// `CARTWAVE_WRITE_ROM_REF=1 cargo test -p ui rom::tests::committed` rewrites them.
#[test]
fn committed_shell_files_are_what_the_assembler_writes() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/rom");
    let write = std::env::var("CARTWAVE_WRITE_ROM_REF").is_ok();
    for (name, vrc6) in [("nrom", false), ("vrc6", true)] {
        let s = reference(vrc6);
        for (ext, want) in [("s", s.source.clone().into_bytes()), ("lst", s.listing.clone().into_bytes()), ("bin", s.bytes.clone())] {
            let path = dir.join(format!("shell_{name}.{ext}"));
            if write {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(&path, &want).unwrap();
            }
            let have = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert_eq!(have, want, "{} is stale", path.display());
        }
    }
}
