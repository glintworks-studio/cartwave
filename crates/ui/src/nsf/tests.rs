//! The NSF and NSFe fields, byte by byte, against the NESdev pages
//! ([NSF](https://www.nesdev.org/wiki/NSF), [NSFe](https://www.nesdev.org/wiki/NSFe)),
//! and the layout's limits (S-01, D-02).

use super::*;

fn image(vrc6: bool) -> Image {
    Image { load: 0x8000, init: 0x8123, play: 0x8456, vrc6, data: vec![0xEA, 0x60, 0x00, 0xFF], code: 4, samples: 0, first_sample: 0, length_ms: 61_234 }
}

fn meta() -> Meta {
    Meta { title: "Song".into(), artist: "Me".into(), copyright: "2026 Me".into() }
}

#[test]
fn nsf_header_fields_are_the_pages_byte_by_byte() {
    let f = write_nsf(&image(false), &meta());
    assert_eq!(f.len(), 0x80 + 4);
    // $000: "NESM" $1A; $005: version 1; $006: songs 1; $007: start 1 (1-based).
    assert_eq!(&f[0x00..0x08], &[b'N', b'E', b'S', b'M', 0x1A, 0x01, 0x01, 0x01]);
    // $008 load, $00A init, $00C play: little-endian.
    assert_eq!(&f[0x08..0x0E], &[0x00, 0x80, 0x23, 0x81, 0x56, 0x84]);
    // $00E, $02E, $04E: 32 bytes each, zero-terminated and padded.
    let mut name = [0u8; 32];
    name[..4].copy_from_slice(b"Song");
    assert_eq!(&f[0x0E..0x2E], &name);
    assert_eq!(&f[0x2E..0x31], b"Me\0");
    assert_eq!(&f[0x4E..0x56], b"2026 Me\0");
    assert!(f[0x56..0x6E].iter().all(|&b| b == 0));
    // $06E: NTSC speed $40FF (16,639 µs).
    assert_eq!(&f[0x6E..0x70], &[0xFF, 0x40]);
    // $070-$077: bankswitch all zero (not bankswitched).
    assert_eq!(&f[0x70..0x78], &[0; 8]);
    // $078 PAL speed (unused, NTSC only); $07A region: bit 0 clear = NTSC;
    // $07B expansion: none; $07C reserved; $07D-$07F data length 0 (v1).
    assert_eq!(&f[0x78..0x80], &[0; 8]);
    // Data from $080, loaded at the load address.
    assert_eq!(&f[0x80..], &[0xEA, 0x60, 0x00, 0xFF]);
}

#[test]
fn nsf_vrc6_sets_expansion_bit_0_only() {
    let f = write_nsf(&image(true), &meta());
    assert_eq!(f[0x7B], 0x01);
    assert_eq!(f[0x7A], 0x00, "still NTSC");
}

#[test]
fn nsf_text_fields_truncate_to_31_ascii_bytes() {
    let long = "x".repeat(40);
    let f = write_nsf(&image(false), &Meta { title: long, artist: "Ünïcode".into(), copyright: String::new() });
    assert!(f[0x0E..0x0E + 31].iter().all(|&b| b == b'x'));
    assert_eq!(f[0x0E + 31], 0, "the 32nd byte is the terminator");
    assert_eq!(&f[0x2E..0x36], b"?n?code\0", "non-ASCII becomes '?'");
    assert!(f[0x4E..0x6E].iter().all(|&b| b == 0));
}

/// The NSFe's chunks as (id, data), and checks the framing.
fn chunks(f: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
    assert_eq!(&f[..4], b"NSFE");
    let mut out = Vec::new();
    let mut i = 4;
    while i < f.len() {
        let len = u32::from_le_bytes(f[i..i + 4].try_into().unwrap()) as usize;
        let id: [u8; 4] = f[i + 4..i + 8].try_into().unwrap();
        out.push((id, f[i + 8..i + 8 + len].to_vec()));
        i += 8 + len;
    }
    assert_eq!(i, f.len(), "chunks end exactly at the end of the file");
    out
}

#[test]
fn nsfe_chunks_are_the_pages_byte_by_byte() {
    let f = write_nsfe(&image(true), &meta());
    let c = chunks(&f);
    let ids: Vec<&[u8]> = c.iter().map(|x| &x.0[..]).collect();
    assert_eq!(ids, [&b"INFO"[..], b"DATA", b"auth", b"tlbl", b"time", b"fade", b"NEND"]);
    // INFO: load, init, play; region 0 = NTSC; expansion bit 0 = VRC6; 1 song; start 0 (0-based).
    assert_eq!(c[0].1, [0x00, 0x80, 0x23, 0x81, 0x56, 0x84, 0x00, 0x01, 0x01, 0x00]);
    assert_eq!(c[1].1, [0xEA, 0x60, 0x00, 0xFF]);
    // auth: title, artist, copyright, ripper (empty): four zero-terminated strings.
    assert_eq!(c[2].1, b"Song\0Me\0" .iter().chain(b"2026 Me\0\0").copied().collect::<Vec<u8>>());
    assert_eq!(c[3].1, b"Song\0");
    // time and fade: signed 32-bit ms, little-endian.
    assert_eq!(c[4].1, 61_234i32.to_le_bytes());
    assert_eq!(c[5].1, 1000i32.to_le_bytes());
    assert!(c[6].1.is_empty());
    // The first 12 bytes framed by hand: "NSFE", INFO's length 10, "INFO".
    assert_eq!(&f[..12], &[b'N', b'S', b'F', b'E', 10, 0, 0, 0, b'I', b'N', b'F', b'O']);
}

#[test]
fn nsfe_without_vrc6_has_no_expansion_and_keeps_utf8_text() {
    let f = write_nsfe(&image(false), &Meta { title: "Ünï".into(), ..meta() });
    let c = chunks(&f);
    assert_eq!(c[0].1[7], 0);
    assert_eq!(c[3].1, "Ünï\0".as_bytes());
}

#[test]
fn layout_limits_at_32_kb_and_the_sample_window() {
    // No samples: the code may fill $8000-$FFFF exactly; one byte more is over.
    assert_eq!(layout_over(0x8000, 0, 0), 0);
    assert_eq!(layout_over(0x8001, 0, 0), 1);
    // Samples from $C000: the code must end at $C000 (the first sample's start).
    assert_eq!(layout_over(0x4000, 0x401, 0), 0);
    assert_eq!(layout_over(0x4001, 0x401, 0), 1);
    // The first sample at $C000 + 64 * 96 (the user area): code may use the gap.
    assert_eq!(layout_over(0x4000 + 96 * 64, 0x4000, 96 * 64), 0);
    assert_eq!(layout_over(0x4000 + 96 * 64 + 10, 0x4000, 96 * 64), 10);
    // The window's last sample ends at $FFFF: fits; never past it.
    assert_eq!(layout_over(0x100, 0x4000, 0), 0);
    assert_eq!(layout_over(0x100, 0x4001, 0), 1);
}

#[test]
fn the_player_refuses_what_it_cannot_map() {
    let f = write_nsf(&image(false), &meta());
    let mut bad = f.clone();
    bad[0x70] = 1;
    assert_eq!(Player::load(&bad).err().as_deref(), Some("bankswitched"));
    let mut low = f.clone();
    low[0x09] = 0x60;
    assert!(Player::load(&low).is_err());
    assert!(Player::load(&f[..0x40]).is_err());
    let p = Player::load(&f).unwrap();
    assert_eq!((p.init_addr, p.play_addr, p.speed), (0x8123, 0x8456, 0x40FF));
}

#[test]
fn the_player_catches_a_write_to_rom() {
    // INIT: STA $8000; RTS. A file must never write its own ROM.
    let img = Image { load: 0x8000, init: 0x8000, play: 0x8000, vrc6: false, data: vec![0x8D, 0x00, 0x80, 0x60], code: 4, samples: 0, first_sample: 0, length_ms: 0 };
    let mut p = Player::load(&write_nsf(&img, &meta())).unwrap();
    assert!(p.init().unwrap_err().contains("$8000"));
    // A VRC6 register is a write only a VRC6 file may make.
    let img = Image { data: vec![0x8D, 0x00, 0x90, 0x60], ..img };
    assert!(Player::load(&write_nsf(&img, &meta())).unwrap().init().is_err());
    let img = Image { vrc6: true, ..img };
    let mut p = Player::load(&write_nsf(&img, &meta())).unwrap();
    p.init().unwrap();
    assert_eq!(p.writes(), &[(0x9000, 0)]);
}

#[test]
fn the_checkers_size_mark_is_the_layouts_bytes_over() {
    // The checker's S-01 is code + samples over 32 KB; fed the reserved
    // window it says exactly what the layout says, at and past the limits.
    for (code, samples, first) in [(0x8000, 0, 0), (0x8001, 0, 0), (0x4000, 0x401, 0), (0x4001, 0x401, 0), (0x4000 + 96 * 64, 0x4000, 96 * 64), (0x4000 + 96 * 64 + 10, 0x4000, 96 * 64), (0x7000, 0x800, 0)] {
        let img = Image { code, samples, first_sample: first, ..image(false) };
        let x = export_size(&img);
        let over = (x.code + x.samples).saturating_sub(0x8000) as usize;
        assert_eq!(over, layout_over(code, samples, first), "code {code:#x} samples {samples:#x} first {first:#x}");
        let mut song = checker::Song::new(checker::Target::Nes2A03);
        song.export = Some(x);
        let r = checker::check(&song);
        assert_eq!(r.of(checker::Rule::S01).next().is_some(), over > 0);
    }
}
