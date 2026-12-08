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
        let f = write_rom(&img, &Meta::default()).unwrap();
        assert_eq!(f.len(), HEADER + PRG + CHR);
        let v = |a: usize| u16::from_le_bytes([f[HEADER + a - 0x8000], f[HEADER + a - 0x8000 + 1]]);
        let org = place(&img).unwrap();
        let sh = shell(org, img.init, img.play, vrc6, &Meta::default());
        assert_eq!((v(0xFFFA), v(0xFFFC), v(0xFFFE)), (sh.nmi, sh.reset, sh.irq));
        // The shell sits right under the vectors; the engine and song are where the NSF has them.
        assert_eq!(org as usize + sh.bytes.len(), 0x10000 - VECTORS);
        assert_eq!(&f[HEADER..HEADER + 3000], &img.data[..]);
        assert!(f[HEADER + 3000..HEADER + 3000 + 16].iter().all(|&b| b == 0xFF), "free PRG is $FF");
        assert_eq!(&f[HEADER + PRG..], &art::chr()[..], "the CHR is the art");
        // The reset vector is in the fixed bank ($E000-$FFFF) for the VRC6.
        assert!(sh.reset >= 0xE000);
    }
}

#[test]
fn nrom_shell_has_no_vrc6_writes_and_vrc6_shell_sets_the_banks() {
    let a = shell(0xF000, 0x8000, 0x8100, false, &Meta::default());
    let b = shell(0xF000, 0x8000, 0x8100, true, &Meta::default());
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
        let n = shell(0xF000, 0x8000, 0x8100, vrc6, &Meta::default()).bytes.len();
        let room = PRG - VECTORS - n;
        assert!(place(&image(vrc6, room, 0, 0)).is_ok(), "{room} bytes fit");
        assert_eq!(place(&image(vrc6, room + 1, 0, 0)), Err(1), "one byte more is one over");
        assert_eq!(place(&image(vrc6, room + 100, 0, 0)), Err(100));
    }
}

#[test]
fn samples_keep_the_vectors_and_the_shell_apart() {
    let n = shell(0xF000, 0x8000, 0x8100, false, &Meta::default()).bytes.len();
    // Samples from $C000 + 1,024 over 2,000 bytes: the tail is free, the shell goes there.
    let img = image(false, 5000, 0x400 + 2000, 0x400);
    assert_eq!(place(&img), Ok((0x10000 - VECTORS - n) as u16));
    // Samples reaching $FFF0 leave no tail: NROM puts the shell after the song; the VRC6 in the fixed bank.
    let top = 0x4000 - 16;
    let first = top - 4000;
    let mut img = image(false, 3000, top, first);
    assert_eq!(place(&img), Ok(0x8000 + 3000), "NROM: between the song and the samples");
    img.vrc6 = true;
    let n6 = shell(0xF000, 0x8000, 0x8100, true, &Meta::default()).bytes.len();
    // Samples from $F050: the fixed bank ($E000-$FFFF) has room below them.
    assert_eq!(place(&img), Ok(0xE000), "VRC6: the fixed bank's first gap");
    // Samples over the whole fixed bank but its last 10 bytes: no room, the bytes short.
    let img = image(true, 3000, top, 0x2000);
    assert_eq!(place(&img), Err(0x4000 + top + n6 + VECTORS - PRG), "VRC6: the fixed bank has no room");
    // The vectors over the last sample bytes: refused with the exact bytes.
    let img = image(false, 3000, 0x4000, 0x4000 - 100);
    assert!(matches!(place(&img), Err(o) if o > 0));
    // The song data spilled past the samples (D-03): the shell goes in the tail after it.
    let n = shell(0xF000, 0x8000, 0x8100, false, &Meta::default()).bytes.len();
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
    let mut f = write_rom(&image(false, 100, 0, 0), &Meta::default()).unwrap();
    f[6] = 0x40; // mapper 4
    assert!(Player::load(&f).is_err());
    let mut f = write_rom(&image(false, 100, 0, 0), &Meta::default()).unwrap();
    f[7] = 0; // iNES 1.0
    assert!(Player::load(&f).is_err());
    let mut f = write_rom(&image(false, 100, 0, 0), &Meta::default()).unwrap();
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

// ----------------------------------------------------------------------------
// T51b: the title screen, play and stop
// ----------------------------------------------------------------------------

/// A stand-in engine: INIT and PLAY are each a bare RTS.
fn stub(vrc6: bool) -> Image {
    Image { load: 0x8000, init: 0x8000, play: 0x8001, vrc6, data: vec![0x60, 0x60], code: 2, samples: 0, first_sample: 0, length_ms: 0, code_end: 2, sample_ranges: Vec::new(), looping: false }
}

fn meta(title: &str, artist: &str) -> Meta {
    Meta { title: title.into(), artist: artist.into(), copyright: String::new() }
}

/// Text of nametable row `row`, columns 4-27 (the text slot), as the font's ASCII.
fn row_text(p: &Player, row: usize) -> String {
    (art::nt(4, row) - 0x2000..art::nt(28, row) - 0x2000).map(|a| p.bus.ppu.vram[a as usize] as char).collect()
}

#[test]
fn the_font_has_a_distinct_glyph_for_every_character() {
    let t = art::tiles();
    let font: Vec<_> = t.iter().filter(|(i, _)| *i >= 0x21).collect();
    assert_eq!(font.len(), 63);
    for (k, a) in font.iter().enumerate() {
        assert!(a.1.iter().flatten().any(|&c| c == 1), "glyph {} is drawn", a.0 as char);
        for b in &font[k + 1..] {
            assert_ne!(a.1, b.1, "{} and {} differ", a.0 as char, b.0 as char);
        }
    }
    // Tiles don't overlap, and none uses tile 0 (the clear).
    let mut seen = [false; 256];
    for (i, _) in &t {
        assert!(*i != 0 && !seen[*i as usize]);
        seen[*i as usize] = true;
    }
    assert_eq!(art::tile_of('a'), b'A');
    assert_eq!(art::tile_of('é'), b'?', "unfolded");
    assert_eq!(art::tile_of('{'), b'?');
}

/// Sam's fix 4: what a Mac or a phone types, folded to the font's tiles
/// before the lookup; nothing of it becomes '?'.
#[test]
fn typographic_marks_and_latin1_letters_fold_to_the_font() {
    assert_eq!(art::fold("Don\u{2019}t \u{201C}Stop\u{201D} \u{2018}n\u{2019} go"), "Don't \"Stop\" 'n' go");
    assert_eq!(art::fold("A \u{2013} B \u{2014} C\u{2026}"), "A - B - C...");
    assert_eq!(art::fold("Café Motörhead Ñandú Ærø straße"), "CafE MotOrhead NandU AErO straSSe");
    assert_eq!(art::fold("plain ASCII 123 !?"), "plain ASCII 123 !?");
    let every: String = (0xC0u32..=0xFF).filter(|&c| c != 0xF7).filter_map(char::from_u32).collect();
    let all = format!("{every} \u{2018}\u{2019}\u{201C}\u{201D}\u{2013}\u{2014}\u{2026}\u{A0}");
    let tiles: Vec<u8> = art::fold(&all).chars().map(art::tile_of).collect();
    assert!(!tiles.contains(&b'?'), "{}", String::from_utf8_lossy(&tiles));
    // On the screen: the folded title's tiles.
    assert_eq!(art::title_lines("Caf\u{E9} \u{2014} Don\u{2019}t\u{2026}")[0], "CafE - Don't...");
}

/// Sam's fix 3: "..." never follows a space, and a long artist ends in "..."
/// like the title's second line.
#[test]
fn cuts_end_in_dots_without_a_space_before_them() {
    // 21 characters kept, the 21st a space: trimmed.
    let s = format!("{} {}", "a".repeat(20), "b".repeat(20));
    assert_eq!(art::fit(&s), format!("{}...", "a".repeat(20)));
    let artist = "The Extremely Long Artist Name Collective";
    let f = art::fit(artist);
    assert_eq!(f, "The Extremely Long Ar...");
    assert_eq!(f.chars().count(), art::WIDTH);
    assert_eq!(String::from_utf8_lossy(&art::centred(artist)), "THE EXTREMELY LONG AR...");
    assert_eq!(art::fit("Short"), "Short");
    // The title's second line: the same rule.
    let [_, b] = art::title_lines(&format!("{} {} {}", "x".repeat(20), "y".repeat(20), "z".repeat(10)));
    assert_eq!(b, format!("{}...", "y".repeat(20)));
}

#[test]
fn the_palette_is_the_nearest_nes_colours_to_visual_spec() {
    // The model: $0F black, $30 white, $16 red-ish, $2A green-ish, $12 blue-ish.
    assert_eq!(art::nes_rgb(0x0F), [0, 0, 0]);
    let [r, g, b] = art::nes_rgb(0x30);
    assert!(r > 240 && g > 240 && b > 240);
    let hue = |c: u8| {
        let v = art::nes_rgb(c);
        (0..3).max_by_key(|&k| v[k]).unwrap()
    };
    assert_eq!((hue(0x16), hue(0x2A), hue(0x12)), (0, 1, 2), "red, green, blue");
    let y = art::nes_rgb(0x28);
    assert!(y[0].abs_diff(y[1]) < 40 && y[2] < y[0] / 2, "$28 is yellow: {y:?}");
    let p = art::palette();
    println!("palette {:02X?}", p);
    for (k, (what, rgb)) in art::SPEC.iter().enumerate() {
        println!("{what}: #{:02X}{:02X}{:02X} -> ${:02X} {:?}", rgb[0], rgb[1], rgb[2], art::nearest(*rgb), art::nes_rgb(art::nearest(*rgb)));
        assert!(art::usable(art::nearest(*rgb)), "{k}");
    }
    assert_eq!(p[0], 0x0F, "the window is black");
    assert!([p[1], p[2], p[5]].iter().all(|&c| art::neutral(c)), "the greys stay grey");
    assert!(p.iter().all(|&c| art::usable(c)));
    // The lime is green-yellow: green highest, red over blue.
    let lime = art::nes_rgb(p[3]);
    assert!(lime[1] >= lime[0] && lime[0] > lime[2], "{lime:?}");
}

#[test]
fn titles_wrap_on_words_and_cut_with_dots() {
    assert_eq!(art::title_lines("Short"), ["Short".to_string(), String::new()]);
    let [a, b] = art::title_lines("A very long song title that needs two lines");
    assert!(a.len() <= art::WIDTH && b.len() <= art::WIDTH, "{a} / {b}");
    assert_eq!(format!("{a} {b}"), "A very long song title that needs two lines");
    let [_, b] = art::title_lines(&"word ".repeat(20));
    assert!(b.ends_with("...") && b.len() <= art::WIDTH && !b.ends_with(" ..."), "{b}");
    assert_eq!(&art::centred("ab"), b"           AB           ");
    // Sam's fix 2: 24 tiles a line.
    assert_eq!(art::WIDTH, 24);
    assert_eq!(art::title_lines(&"x".repeat(24))[1], "");
    assert_eq!(art::title_lines(&"x".repeat(25))[0].len(), 24);
}

#[test]
fn the_shell_has_the_same_size_for_any_title() {
    for vrc6 in [false, true] {
        let a = shell(0xF000, 0x8000, 0x8003, vrc6, &Meta::default()).bytes.len();
        let b = shell(0xF000, 0x8000, 0x8003, vrc6, &meta(&"long title ".repeat(10), &"x".repeat(80))).bytes.len();
        assert_eq!((a, a), (b, shell_len(vrc6)));
    }
}

/// The text slots and the frame (fix 2): text only in columns 4-27, the
/// frame's sides in columns 2 and 29, and palette 1 only on attribute
/// columns 1-6 (the frame keeps palette 0's colour 2).
fn check_columns(p: &Player) {
    let vram = &p.bus.ppu.vram;
    for row in 4..26 {
        for col in [0, 1, 3, 28, 30, 31] {
            let t = vram[(art::nt(col, row) - 0x2000) as usize];
            assert!(t == 0 || t == b' ', "row {row} col {col}: tile {t:02X} outside the text slot");
        }
        assert_eq!(vram[(art::nt(2, row) - 0x2000) as usize], art::T_V);
        assert_eq!(vram[(art::nt(29, row) - 0x2000) as usize], art::T_V);
    }
    for (k, &b) in vram[0x3C0..0x400].iter().enumerate() {
        if k % 8 == 0 || k % 8 == 7 {
            assert_eq!(b, 0, "attribute {:03X}: the frame's columns keep palette 0", 0x3C0 + k);
        }
    }
}

/// The palette (0-3) of tile (`col`, `row`) from the attribute table.
fn pal_of(p: &Player, col: usize, row: usize) -> u8 {
    let b = p.bus.ppu.vram[0x3C0 + row / 4 * 8 + col / 4];
    b >> ((row % 4 / 2) * 4 + (col % 4 / 2) * 2) & 3
}

/// The ink rows (y) of the title screen's text and divider: the rows with
/// a pixel of colour `c` inside the frame.
fn ink_rows(s: &[u8], c: u8) -> Vec<usize> {
    (32..208).filter(|&y| (24..232).any(|x| s[y * 256 + x] == c)).collect()
}

#[test]
fn the_title_screen_shows_title_author_status_and_turns_on_in_vblank() {
    for (title, lines) in [("Night Drive", 1), ("A very long song title that needs two lines", 2)] {
        for vrc6 in [false, true] {
            let f = write_rom(&stub(vrc6), &meta(title, "Jeffrey Scott Frederick")).unwrap();
            let mut p = Player::load(&f).unwrap();
            let at = art::layout(title);
            p.run(0).unwrap(); // up to the first NMI's entry
            assert!(!p.picture_on(), "off until the first NMI has drawn the status line");
            p.run(2).unwrap(); // a PPU write outside vblank with the picture on would be an error here
            assert!(p.picture_on());
            assert_eq!(p.scroll(), [0, 0]);
            let [t1, t2] = art::title_lines(title);
            assert_eq!(row_text(&p, at.title[0]).trim(), t1.to_uppercase());
            assert_eq!(row_text(&p, at.title[1]).trim(), t2.to_uppercase());
            assert_eq!(t2.is_empty(), lines == 1);
            assert_eq!(row_text(&p, at.author).trim(), "JEFFREY SCOTT FREDERICK");
            assert_eq!(row_text(&p, at.hint).trim(), art::HINT);
            check_columns(&p);
            // Palette 1 on the artist and the hint's text columns (an attribute
            // covers 2 x 2 tiles: their pair of rows), 0 elsewhere.
            for col in 4..28 {
                for row in 4..26 {
                    let want = u8::from(row / 2 == at.author / 2 || row / 2 == at.hint / 2);
                    assert_eq!(pal_of(&p, col, row), want, "{title}: col {col} row {row}");
                }
            }
            let status = |p: &Player| -> Vec<u8> { (0..art::STATUS_LEN).map(|k| p.bus.ppu.vram[(art::nt(art::STATUS_COL + k, at.status) - 0x2000) as usize]).collect() };
            assert_eq!(status(&p), art::status()[0], "playing");
            assert_eq!(&p.bus.ppu.pal[..16], &art::palette());
            // The picture: the window colour, a lit pixel of the title.
            let s = p.screen();
            assert_eq!(s[0], 0x0F);
            assert!(s.iter().filter(|&&c| c == art::palette()[1]).count() > 200, "text drawn");
            // Fix 1: the stack's rhythm, ink to ink (the shadow row included):
            // 18 px between title, divider and artist, 32 to the status, 24 to the hint.
            let hi = ink_rows(&s, art::palette()[1]);
            let mid = ink_rows(&s, art::palette()[5]);
            let groups = |rows: &[usize]| {
                let mut g: Vec<(usize, usize)> = Vec::new();
                for &y in rows {
                    match g.last_mut() {
                        Some(l) if y <= l.1 + 2 => l.1 = y,
                        _ => g.push((y, y)),
                    }
                }
                g
            };
            let wave = groups(&(32..208).filter(|&y| (64..192).any(|x| s[y * 256 + x] == art::palette()[2])).collect::<Vec<_>>());
            // Title (one or two groups) and status in white; artist and hint in mid grey.
            let h = groups(&hi);
            let m = groups(&mid);
            let (title_end, st) = (h[h.len() - 2].1 + 2, h[h.len() - 1]);
            let (artist, hint) = (m[0], m[1]);
            let w = wave.iter().find(|g| g.0 > title_end && g.1 < artist.0).copied().expect("the divider");
            let gaps = [w.0 - title_end, artist.0 - (w.1 + 1), st.0 - (artist.1 + 2), hint.0 - (st.1 + 2)];
            assert_eq!(gaps, [18, 18, 32, 24], "{title}: title-divider, divider-artist, artist-status, status-hint");
            // Centred in the frame: 26 px above and below a one-line stack, 18 for two lines.
            let margin = if lines == 1 { 26 } else { 18 };
            assert_eq!(h[0].0 - 30, margin, "{title}: inner frame line (y 29) to the title");
            assert_eq!(210 - (hint.1 + 2), margin, "{title}: the hint to the inner frame line (y 210)");
            // Stop: the status line says so on the next frame.
            p.set_pad(BUTTON_START);
            p.run(1).unwrap();
            p.set_pad(0);
            p.run(2).unwrap();
            assert_eq!(status(&p), art::status()[1], "stopped");
            if let Ok(dir) = std::env::var("CARTWAVE_ROM_SHOT") {
                let name = format!("title_{}_{lines}line", if vrc6 { "vrc6" } else { "nrom" });
                let mut q = Player::load(&f).unwrap();
                q.run(3).unwrap();
                let mut ppm = b"P6\n256 240\n255\n".to_vec();
                ppm.extend(q.screen().iter().flat_map(|&c| art::nes_rgb(c)));
                std::fs::write(format!("{dir}/{name}.ppm"), ppm).unwrap();
                // The NES colour index per pixel, for measuring under other palettes.
                std::fs::write(format!("{dir}/{name}.idx"), q.screen()).unwrap();
                std::fs::write(format!("{dir}/{name}.nes"), &f).unwrap();
                println!("wrote {dir}/{name}.ppm");
            }
        }
    }
}

#[test]
fn nmi_overhead_is_measured() {
    for vrc6 in [false, true] {
        let mut p = Player::load(&write_rom(&stub(vrc6), &Meta::default()).unwrap()).unwrap();
        let r = p.run(10).unwrap();
        // NMI 1 redraws the status line (in vblank, once); the others are the steady state.
        let steady: Vec<u64> = r.nmi_cycles[1..].to_vec();
        assert!(steady.iter().all(|&c| c == steady[0]), "{steady:?}");
        // The NSF player's PLAY measure counts the JSR and the RTS (12 for the stub).
        assert_eq!(steady[0] - 12, NMI_OVERHEAD as u64, "vrc6 {vrc6}: {:?}", r.nmi_cycles);
        println!("vrc6 {vrc6}: first NMI {} cycles, then {} (overhead {})", r.nmi_cycles[0], steady[0], steady[0] - 12);
        assert!(r.nmi_cycles[0] < VBLANK_CYCLES, "the redraw fits the vblank");
    }
}

#[test]
fn shell_ram_is_clear_of_the_engines() {
    use chip::engine6502::engine::{RAM, RAM_BYTES_VRC6, ZP_BYTES};
    assert!(ZP_BYTES <= PTR as usize);
    assert!(RAM as usize + RAM_BYTES_VRC6 <= PLAYING as usize);
}
