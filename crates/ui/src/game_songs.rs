//! Export ▸ For a game (EE2; batch 6 spec §5.1, §5.2 "GE2"): the songs as
//! ca65 source with labels in place of addresses, the DPCM samples in a
//! segment of their own, `cartwave.inc`, an ld65 layout to copy from and the
//! README; and, for the tests and the README's cycle counts, the same files
//! placed in Rust ([`link`]) and played as a game plays them ([`play`]).
//!
//! **Several songs** (the owner, d-2026-12-10-23 6 and d-2026-12-10-52):
//! the player reads the PLAY part of its song header at `cw_hdr` every
//! frame, so the songs file's `cw_start` (A = the song) copies that part of
//! the chosen song's header into RAM, then runs `cw_init_song` (the
//! player's INIT, reading the rest of the header through a pointer); the
//! songs share one DMC sample table. With one song there is no copy:
//! `cw_song` and `cw_hdr` are its header, and `cw_start` calls `cw_init`.
//! The player's length doesn't change, and an NSF or ROM sounds sample for
//! sample as before (`tests/ee2_sample_for_sample.rs`).

use std::fmt::Write;

use chip::engine6502::compile::Reloc;
use chip::engine6502::engine;
use chip::samples::SAMPLE_COUNT;

use super::game_code::{player_placed, Layout, SongSyms};

/// Where the DMC can read samples from: $C000-$FFFF, each on a 64-byte
/// boundary ([NESdev APU DMC](https://www.nesdev.org/wiki/APU_DMC)).
pub const DMC_BASE: u16 = 0xC000;

/// What the README says about one song (measured by the exporter).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SongFacts {
    /// Frames compiled (one per NTSC frame).
    pub frames: usize,
    /// After its last frame it plays on from this one (its loop).
    pub loop_from: Option<usize>,
    /// The player's CPU per frame (`cw_play`), average and peak, in cycles,
    /// DMC stalls included.
    pub avg_cycles: u32,
    pub peak_cycles: u32,
}

/// One song of a game export: its data compiled to be placed anywhere
/// (`compile::compile_relocatable`).
#[derive(Clone, Debug, PartialEq)]
pub struct GameSong {
    /// Its name (the project's file name).
    pub name: String,
    /// The data, its header first.
    pub data: Vec<u8>,
    /// Every pointer in `data`.
    pub relocs: Vec<Reloc>,
    /// Per DPCM slot of the header: the sample (in [`GameMusic::samples`])
    /// it plays, or `None` (its bytes stay as compiled: never played).
    pub samples: [Option<usize>; SAMPLE_COUNT],
    pub facts: SongFacts,
}

/// Everything a game export holds: one player build, the songs in order
/// (song 0 first), the DPCM samples they play (each once).
#[derive(Clone, Debug, PartialEq)]
pub struct GameMusic {
    pub vrc6: bool,
    pub songs: Vec<GameSong>,
    pub samples: Vec<Vec<u8>>,
    /// Several songs: the DMC sample table they share (each entry: the
    /// control byte, the sample in `samples`, the length byte); each song's
    /// DMC notes are numbers in it. Empty with one song (it reads its own).
    pub dmc_table: Vec<(u8, usize, u8)>,
    /// Why the songs couldn't be placed in $8000-$FFFF together (then their
    /// cycles aren't measured), if they couldn't.
    pub unmeasured: Option<String>,
}

impl GameMusic {
    /// What `cw_start` copies into RAM with several songs: the header's
    /// PLAY part (`Header::pf_len`), and where it starts (`Header::pf`).
    pub fn pf(&self) -> (usize, usize) {
        let h = engine::Header::new(self.vrc6);
        (h.pf as usize, h.pf_len as usize)
    }

    /// Several songs: the header the player reads is a copy in RAM.
    pub fn several(&self) -> bool {
        self.songs.len() > 1
    }

    /// The song numbers' constant names, in order: `CW_SONG_` and the name
    /// in capitals (anything but A-Z and 0-9 as `_`), each unique.
    pub fn constants(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for s in &self.songs {
            let mut id: String = s.name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' }).collect();
            id = id.trim_matches('_').to_string();
            if id.is_empty() {
                id = "SONG".into();
            }
            let base = format!("CW_SONG_{id}");
            let mut name = base.clone();
            let mut n = 2;
            while out.contains(&name) {
                name = format!("{base}_{n}");
                n += 1;
            }
            out.push(name);
        }
        out
    }

    /// The bytes of RAM the export adds to the player's: the header's copy
    /// with several songs, else none.
    pub fn extra_ram(&self) -> usize {
        if self.several() {
            self.pf().1
        } else {
            0
        }
    }

    /// All the RAM the export uses outside the zero page: the player's,
    /// the PLAY part's copy (several songs), `cw_busy`.
    pub fn ram_bytes(&self) -> usize {
        engine::ram_bytes(engine::Header::new(self.vrc6).lanes) + self.extra_ram() + 1
    }
}

/// A pointer's target as a ca65 expression: `cw_song_<k>+t`.
fn song_expr(k: usize, to: i32) -> String {
    match to {
        0 => format!("cw_song_{k}"),
        t if t < 0 => format!("cw_song_{k}-{}", -t),
        t => format!("cw_song_{k}+{t}"),
    }
}

/// What one byte of a song's data is, for printing and placing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Byte {
    Plain(u8),
    /// A pointer's low byte, its word starting here (the high byte next).
    Word(i32),
    /// The high byte of the word before.
    WordHi,
    Lo(i32),
    Hi(i32),
    /// A DPCM slot's address byte: sample `n`.
    Dpcm(usize),
}

fn bytes_of(song: &GameSong, vrc6: bool) -> Vec<Byte> {
    let mut b: Vec<Byte> = song.data.iter().map(|&x| Byte::Plain(x)).collect();
    for r in &song.relocs {
        let (lo, hi) = (r.lo as usize, r.hi as usize);
        if hi == lo + 1 {
            b[lo] = Byte::Word(r.to);
            b[hi] = Byte::WordHi;
        } else {
            b[lo] = Byte::Lo(r.to);
            b[hi] = Byte::Hi(r.to);
        }
    }
    let samp = engine::Header::new(vrc6).samp as usize;
    for (slot, s) in song.samples.iter().enumerate() {
        if let Some(n) = s {
            b[samp + 3 * slot + 1] = Byte::Dpcm(*n);
        }
    }
    b
}

/// The registers `cw_stop` writes $00 to after $4015: the extra chip's
/// three enable registers in a build with its voices.
pub fn silence_regs(vrc6: bool) -> &'static [u16] {
    if vrc6 {
        &[0x9002, 0xA002, 0xB002]
    } else {
        &[]
    }
}

/// One line for a name in a comment or the README: no line breaks.
fn one_line(name: &str) -> String {
    name.replace(['\n', '\r'], " ")
}

/// The file header the exported files share: what they are, the license.
fn files_license(file: &str, what: &str) -> String {
    format!(
        "; {file}: {what}
; Exported by Cartwave for a game's own code (ca65 and ld65).
;
; SPDX-License-Identifier: Zlib
; Copyright (c) 2026 Jeffrey Scott Frederick
; (The music in it is yours: the license covers the code and its layout.)

"
    )
}

/// `cartwave_songs.s`: each song's data with labels (no fixed address), and
/// `cw_start` (A = the song; a number past the last stops), `cw_update` and
/// the internal `cw_stop`. With one song, `cw_song` and `cw_hdr` are its
/// header and `cw_start` calls the player's `cw_init`. With several, PLAY's
/// part of the chosen song's header is copied into RAM (`cw_hdr`), INIT reads
/// the rest from ROM (`cw_init_song`, here, through the player's `ptr`), and the songs share
/// one DMC sample table (`cw_song+H_SAMPLES`).
pub fn songs_source(m: &GameMusic) -> String {
    let mut s = files_license("cartwave_songs.s", "the songs' data, cw_start and cw_update");
    let n = m.songs.len();
    let (pf, pf_len) = m.pf();
    let samp = engine::Header::new(m.vrc6).samp as usize;
    s.push_str(".setcpu \"6502\"\n\n.import cw_init, cw_play\n.export cw_song, cw_hdr, cw_start, cw_update\n");
    if m.several() {
        s.push_str(".import lane_spl, lane_phi, play_compute\n.importzp ptr, ppl\n");
    }
    let used: Vec<usize> = {
        let mut u: Vec<usize> = m.songs.iter().flat_map(|g| g.samples.iter().flatten().copied()).collect();
        u.sort_unstable();
        u.dedup();
        u
    };
    if !used.is_empty() {
        let names: Vec<String> = used.iter().map(|k| format!("cw_dpcm_{k}")).collect();
        let _ = writeln!(s, ".import {}", names.join(", "));
    }
    s.push_str("\n.segment \"BSS\"\n");
    if m.several() {
        let _ = writeln!(s, "; The PLAY part of the song playing's header (from its byte {pf}): cw_start copies it here.\ncw_hdr_ram: .res {pf_len}\ncw_hdr = cw_hdr_ram - {pf}");
    }
    s.push_str("; Non-zero while cw_start works, and after a stop: cw_update then doesn't play.\ncw_busy: .res 1\n");
    s.push_str("\n.segment \"CARTWAVE\"\n");
    for (k, g) in m.songs.iter().enumerate() {
        let _ = write!(s, "\n; Song {k}: {} ({} bytes)\n", one_line(&g.name), g.data.len());
        if !m.several() {
            s.push_str("cw_song:\ncw_hdr:\n");
        }
        let _ = writeln!(s, "cw_song_{k}:");
        print_bytes(&mut s, &bytes_of(g, m.vrc6), |t| song_expr(k, t));
    }
    if m.several() {
        if m.dmc_table.is_empty() {
            s.push_str("\n; No song plays DMC samples: INIT's own symbol only.\ncw_song = cw_song_0\n");
        } else {
            let _ = writeln!(s, "\n; The DMC sample table the songs share (control, address, length per entry); the player\n; reads it at cw_song+{samp} (H_SAMPLES), so cw_song points that far before it.\ncw_dmc_table:");
            for &(ctrl, smp, len) in &m.dmc_table {
                let _ = writeln!(s, "        .byte ${ctrl:02X}, <((cw_dpcm_{smp} - ${DMC_BASE:04X}) >> 6), ${len:02X}");
            }
            let _ = writeln!(s, "cw_song = cw_dmc_table - {samp}");
        }
    }
    let _ = write!(s, "\n; cw_stop: silences every voice and keeps cw_update from playing until the next cw_start.\ncw_stop:\n        lda #1\n        sta cw_busy\n        lda #0\n        sta $4015\n");
    for r in silence_regs(m.vrc6) {
        let _ = writeln!(s, "        sta ${r:04X}");
    }
    s.push_str("        rts\n");
    s.push_str("\n; cw_update: call it once per frame from your NMI; it plays the frame unless cw_start\n; is working (or the music is stopped), so an NMI in the middle of cw_start can't break the song.\ncw_update:\n        lda cw_busy\n        bne :+\n        jmp cw_play\n:       rts\n");
    let _ = write!(s, "\n; cw_start: A = the song (0-{}), or any number past it (CW_STOP) to stop; X = the region\n; (0: NTSC, the only one for now). Silences the song before, starts the new one, then lets\n; cw_update play.\ncw_start:\n        cmp #{n}\n        bcs cw_stop\n", n - 1);
    if m.several() {
        s.push_str("        tay\n        jsr cw_stop\n        tya\n        asl a\n        tay\n        lda cw_start_at+1,y\n        pha\n        lda cw_start_at,y\n        pha\n        rts\ncw_start_at:\n");
        for k in 0..n {
            let _ = writeln!(s, "        .word cw_start_{k}-1");
        }
        for k in 0..n {
            let _ = write!(s, "; Song {k}: PLAY's part of its header to RAM, then INIT from its header in ROM.\ncw_start_{k}:\n        ldy #{}\n:       lda cw_song_{k}+{pf},y\n        sta cw_hdr_ram,y\n        dey\n        bpl :-\n        lda #<cw_song_{k}\n        ldy #>cw_song_{k}\n        jsr cw_init_song\n        lda #0\n        sta cw_busy\n        rts\n", pf_len - 1);
        }
        let h = engine::Header::new(m.vrc6);
        let lanes = h.lanes as usize;
        let _ = write!(
            s,
            "\n; cw_init_song: the player's cw_init for the song whose header is at A (low), Y (high):\n; the same power-up writes, the lanes' streams and the two period tables read from the\n; header in ROM through the player's ptr; PLAY's part is at cw_hdr already.\ncw_init_song:\n        sta ptr\n        sty ptr+1\n        lda #$0F\n        sta $4015\n        lda #$40\n        sta $4017\n        lda #$08\n        sta $4001\n        sta $4005\n        lda #$80\n        sta $4008\n        lda #0\n"
        );
        if m.vrc6 {
            s.push_str("        sta $9003\n");
        }
        let _ = write!(
            s,
            "        tax\n:       sta lane_spl,x\n        inx\n        cpx #{}\n        bne :-\n        ldy #{}\n:       lda (ptr),y\n        sta lane_spl,y\n        dey\n        bpl :-\n        ldy #{}\n        ldx #7\n:       lda (ptr),y\n        sta ppl,x\n        dey\n        dex\n        bpl :-\n        lda #$FF\n        ldx #{}\n:       sta lane_phi,x\n        dex\n        bpl :-\n        jmp play_compute\n",
            lanes * engine::NFIELDS as usize + 1,
            2 * lanes - 1,
            h.pt_pulse as usize + 7,
            lanes - 1
        );
    } else {
        s.push_str("        jsr cw_stop\n        jsr cw_init\n        lda #0\n        sta cw_busy\n        rts\n");
    }
    // The samples the DMC reads must be in its window, on a 64-byte boundary.
    for k in &used {
        let _ = writeln!(s, ".assert cw_dpcm_{k} >= ${DMC_BASE:04X}, lderror, \"cw_dpcm_{k}: DMC samples must be at $C000-$FFFF\"");
        let _ = writeln!(s, ".assert (cw_dpcm_{k} & 63) = 0, lderror, \"cw_dpcm_{k}: DMC samples must start on a 64-byte boundary (align = 64)\"");
    }
    s
}

/// A song's bytes as ca65 rows: plain bytes 16 to a row, pointers as `expr`.
fn print_bytes(s: &mut String, bytes: &[Byte], expr: impl Fn(i32) -> String) {
    let mut row: Vec<String> = Vec::new();
    let flush = |s: &mut String, row: &mut Vec<String>| {
        if !row.is_empty() {
            let _ = writeln!(s, "        .byte {}", row.join(","));
            row.clear();
        }
    };
    for &b in bytes {
        match b {
            Byte::Plain(x) => {
                row.push(format!("${x:02X}"));
                if row.len() == 16 {
                    flush(s, &mut row);
                }
            }
            Byte::Word(t) => {
                flush(s, &mut row);
                let _ = writeln!(s, "        .word {}", expr(t));
            }
            Byte::WordHi => {}
            Byte::Lo(t) => {
                flush(s, &mut row);
                let _ = writeln!(s, "        .byte <({})", expr(t));
            }
            Byte::Hi(t) => {
                flush(s, &mut row);
                let _ = writeln!(s, "        .byte >({})", expr(t));
            }
            Byte::Dpcm(d) => {
                flush(s, &mut row);
                let _ = writeln!(s, "        .byte <((cw_dpcm_{d} - ${DMC_BASE:04X}) >> 6)");
            }
        }
    }
    flush(s, &mut row);
}

/// `cartwave_samples.s`: the DPCM samples, each on a 64-byte boundary in
/// `.segment "DMC"`, which the linker must put at $C000 or above.
pub fn samples_source(m: &GameMusic) -> String {
    let mut s = String::from("; cartwave_samples.s: the DMC samples the songs play (your song's own sounds:\n; no license of ours).\n\n");
    if m.samples.is_empty() {
        s.push_str("; The songs play no DMC samples: nothing to link.\n");
        return s;
    }
    let names: Vec<String> = (0..m.samples.len()).map(|k| format!("cw_dpcm_{k}")).collect();
    let _ = write!(s, ".export {}\n\n; The linker config gives this segment `align = 64` and puts it at $C000-$FFFF.\n.segment \"DMC\"\n", names.join(", "));
    for (k, b) in m.samples.iter().enumerate() {
        let _ = write!(s, "\n        .align 64\ncw_dpcm_{k}: ; {} bytes\n", b.len());
        for row in b.chunks(16) {
            let r: Vec<String> = row.iter().map(|x| format!("${x:02X}")).collect();
            let _ = writeln!(s, "        .byte {}", r.join(","));
        }
    }
    s
}

/// `cartwave.inc`: what a game's own source includes.
pub fn include_source(m: &GameMusic) -> String {
    let mut s = String::from(
        "; cartwave.inc: include this in your game's source to play its music.
;
;   lda #CW_SONG_...   ; the song
;   ldx #0             ; NTSC
;   jsr cw_start       ; to start it (again for another song)
;   jsr cw_update      ; once per frame, in your NMI
;
;   lda #CW_STOP       ; to stop: every voice silent
;   jsr cw_start
;
; Your game never calls the player's cw_init: cw_start does.
; SPDX-License-Identifier: Zlib
; Copyright (c) 2026 Jeffrey Scott Frederick

.import cw_start, cw_update

CW_STOP = $FF ; cw_start with this (or any number past the last song) stops the music

",
    );
    let _ = writeln!(s, "CW_SONGS = {} ; how many songs", m.songs.len());
    for (k, (c, g)) in m.constants().iter().zip(&m.songs).enumerate() {
        let _ = writeln!(s, "{c} = {k} ; {}", one_line(&g.name));
    }
    let _ = writeln!(s, "\nCW_ZEROPAGE_BYTES = {} ; in segment ZEROPAGE", engine::ZP_BYTES);
    let _ = writeln!(s, "CW_RAM_BYTES = {} ; in segment BSS", m.ram_bytes());
    s
}

/// `example.cfg`: an ld65 layout for an NROM game (32 KB of code, 8 KB of
/// tiles) to copy from: the player and the songs in CARTWAVE, the samples
/// in DMC at $C000.
pub fn example_cfg() -> String {
    "# example.cfg: an ld65 layout for an NROM game (mapper 0: 32 KB of code at $8000,
# 8 KB of tiles) with Cartwave's music. Copy what you need into your own.
# The player and its songs go in CARTWAVE (anywhere the CPU sees while they play);
# the DMC samples in segment DMC, which must start at $C000 or above, aligned to 64 bytes.
MEMORY {
    ZP:     start = $00,   size = $100,  type = rw, file = \"\";
    RAM:    start = $0300, size = $500,  type = rw, file = \"\";
    HEADER: start = $0000, size = $10,   type = ro, file = %O, fill = yes;
    PRG:    start = $8000, size = $4000, type = ro, file = %O, fill = yes;
    SAMPLES: start = $C000, size = $3FFA, type = ro, file = %O, fill = yes;
    VECS:   start = $FFFA, size = $6,    type = ro, file = %O, fill = yes;
    CHR:    start = $0000, size = $2000, type = ro, file = %O, fill = yes;
}
SEGMENTS {
    ZEROPAGE: load = ZP,     type = zp;
    BSS:      load = RAM,    type = bss;
    HEADER:   load = HEADER, type = ro, optional = yes;
    CODE:     load = PRG,    type = ro, optional = yes;
    RODATA:   load = PRG,    type = ro, optional = yes;
    CARTWAVE: load = PRG,    type = ro;
    DMC:      load = SAMPLES, type = ro, align = 64, optional = yes;
    VECTORS:  load = VECS,   type = ro, optional = yes;
    CHARS:    load = CHR,    type = ro, optional = yes;
}
"
    .to_string()
}

/// `README.txt`: how to call it, what it uses, the license.
pub fn readme(m: &GameMusic, player_bytes: usize) -> String {
    let lanes = engine::Header::new(m.vrc6).lanes;
    let ram = m.ram_bytes();
    let chip = chip::engine6502::notes::build_line(true).0;
    let mut s = String::from("Cartwave music for your NES game\n================================\n\n");
    let _ = writeln!(s, "This folder holds the music you exported from Cartwave and the player that plays it, as source for ca65 (cc65's assembler) and ld65 (its linker). They play exactly what Cartwave's NES side plays, frame for frame.\n");
    s.push_str("Files\n-----\n");
    s.push_str("cartwave.inc          include it in your code: cw_start, cw_update, CW_STOP and the song numbers\n");
    s.push_str("cartwave_player.s     the player (assemble it as it is)\n");
    s.push_str("cartwave_songs.s      the songs, with labels (no fixed addresses), and cw_start and cw_update\n");
    s.push_str("cartwave_samples.s    the DMC samples (segment DMC)\n");
    s.push_str("example.cfg           an ld65 layout for an NROM game, to copy from\n\n");
    s.push_str("How to call it\n--------------\n");
    s.push_str("    lda #CW_SONG_...   ; the song number (cartwave.inc)\n    ldx #0             ; the region: NTSC (the only one for now)\n    jsr cw_start       ; to start the song\n\n    ; in your NMI, once per frame:\n    jsr cw_update\n\n    ; to stop the music:\n    lda #CW_STOP\n    jsr cw_start\n\n");
    s.push_str("To start another song, call cw_start again: it first silences the song that was playing. A song number past the last does nothing.\n");
    s.push_str("Your game calls only cw_start and cw_update: never the player's cw_init (cw_start calls it).\nStopping silences every voice ($00 to $4015");
    if m.vrc6 {
        let _ = write!(s, ", and to the {chip}'s $9002, $A002 and $B002");
    }
    s.push_str(") and keeps cw_update from playing until the next cw_start.\n");
    s.push_str("Clear the RAM at reset (as NESdev's init code does) or call cw_start (with a song or CW_STOP) before your NMI first calls cw_update: on uncleared RAM, cw_update would play whatever it finds.\n");
    s.push_str("Call cw_start from your main code or from the NMI itself, but not from both: while cw_start works (several thousand cycles) cw_update does nothing, so an NMI that comes in the middle can't play half a song. Don't call the player's cw_play from the NMI yourself: cw_update is cw_play with that guard.\n");
    s.push_str("cw_update first writes the sound registers the last frame worked out, all at once, then works out the next frame; call it at the same point of every frame. The player uses no IRQ and changes only the sound registers, its zero page and its RAM. It uses A, X and Y; save them in your NMI if you need them.\n\n");
    s.push_str("Segments\n--------\n");
    let code = songs_code_bytes(m);
    let _ = writeln!(s, "CARTWAVE  the player ({player_bytes} bytes), cw_start and cw_update ({code} bytes) and the songs (below): read-only, anywhere the CPU sees while the music plays.");
    let _ = writeln!(s, "ZEROPAGE  {} bytes.", engine::ZP_BYTES);
    if m.several() {
        let _ = writeln!(s, "BSS       {ram} bytes of RAM ({} for the player, {} for the PLAY part of the song playing's header, 1 for cw_busy).", engine::ram_bytes(lanes), m.extra_ram());
    } else {
        let _ = writeln!(s, "BSS       {ram} bytes of RAM ({} for the player, 1 for cw_busy).", engine::ram_bytes(lanes));
    }
    let sb: usize = m.samples.iter().map(|x| x.len()).sum();
    if m.samples.is_empty() {
        s.push_str("DMC       not used: the songs play no DMC samples.\n");
    } else {
        let _ = writeln!(s, "DMC       {} sample(s), {sb} bytes: put it at $C000-$FFFF with `align = 64` (the DMC reads only there).", m.samples.len());
    }
    s.push_str("\nBank switching is your game's job: the player, the song playing and its samples must be visible to the CPU while it plays.\n");
    if let Some(why) = &m.unmeasured {
        let _ = writeln!(s, "\nThese songs and samples don't fit $8000-$FFFF in one piece ({why}): place them in banks of your own.");
    }
    if m.vrc6 {
        let _ = writeln!(s, "\nThe songs use the {chip}'s extra voices: the player writes the {chip} at $9000-$9003, $A000-$A002 and $B000-$B002, as mapper 24 wires it. A mapper 26 board swaps two address lines: this player doesn't play on one yet.");
    }
    s.push_str("\nThe songs\n---------\n");
    s.push_str("Cycles are the 6502's per call of cw_update, measured by playing the song (DMC stalls included). An NTSC frame has about 29,780.\n\n");
    for (k, (c, g)) in m.constants().iter().zip(&m.songs).enumerate() {
        let f = &g.facts;
        let secs = f.frames as f64 / 60.0988;
        let lp = match f.loop_from {
            Some(l) => format!("loops back to {:.1} s", l as f64 / 60.0988),
            None => "plays once, then stops".to_string(),
        };
        let cyc = if f.peak_cycles == 0 { "not measured (see above)".to_string() } else { format!("{} average, {} peak", f.avg_cycles, f.peak_cycles) };
        let _ = writeln!(s, "{k}  {c}  {}: {} bytes, {secs:.1} s ({lp}); cycles per frame: {cyc}.", one_line(&g.name), g.data.len());
    }
    s.push_str("\nDMC samples and the controller\n------------------------------\n");
    s.push_str("While a DMC sample plays, the DMC's reads can make a controller read return a wrong bit. Read the pad the DMC-safe way (read it until two reads agree): see https://www.nesdev.org/wiki/DMA and https://www.nesdev.org/wiki/Controller_reading_code.\n\n");
    s.push_str("License\n-------\n");
    s.push_str("The player (cartwave_player.s) and the code in cartwave_songs.s and cartwave.inc are under the zlib license, below: you may use them in your game, free or sold, without credit. The music and the samples are yours.\n\n");
    s.push_str(ZLIB);
    s
}

/// The zlib license, as the README carries it whole.
const ZLIB: &str = "Copyright (c) 2026 Jeffrey Scott Frederick

This software is provided 'as-is', without any express or implied
warranty.  In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution.
";

/// The bytes of the shared DMC table, `cw_stop`, `cw_update` and `cw_start`
/// (with its table and copies): what the songs file adds to CARTWAVE besides
/// the songs.
pub fn songs_code_bytes(m: &GameMusic) -> usize {
    let stop = 11 + 3 * silence_regs(m.vrc6).len();
    let init_song = 73 + if m.vrc6 { 3 } else { 0 };
    let start = if m.several() { 20 + 26 * m.songs.len() + init_song } else { 16 };
    let table = 3 * m.dmc_table.len();
    table + stop + 9 + start
}

/// Where a test or the exporter puts everything, as ld65 would with the
/// example's order: the player's code at `org`, the songs file's CARTWAVE
/// part right after it; the zero page at `zp`; the player's RAM at `ram`,
/// the songs file's (the header's copy) right after; the samples from
/// `dmc` (or from the end of the code, if that is later: never below
/// $C000), each on a 64-byte boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GameLayout {
    pub org: u16,
    pub zp: u8,
    pub ram: u16,
    pub dmc: u16,
}

/// The layout the tests use first: today's ($8000, zero page $00, RAM $0300),
/// samples from $C000.
pub const GAME_TODAY: GameLayout = GameLayout { org: engine::ORG, zp: 0, ram: engine::RAM, dmc: DMC_BASE };

/// The export, placed: what ld65 makes of the player, songs and samples files.
#[derive(Clone, Debug)]
pub struct Linked {
    /// $8000-$FFFF.
    pub rom: Vec<u8>,
    /// The songs file's routines.
    pub start: u16,
    pub update: u16,
    pub stop: u16,
    /// The player's.
    pub init: u16,
    pub play: u16,
    /// `cw_song`: the header INIT reads (several songs: the shared DMC table less `H_SAMPLES`).
    pub cw_song: u16,
    /// The songs file's flag (RAM).
    pub busy: u16,
    /// Each song's data.
    pub song_at: Vec<u16>,
    /// Each sample.
    pub dpcm_at: Vec<u16>,
    /// The CARTWAVE segment's end (the first free byte).
    pub end: u16,
    /// Where the samples start (the DMC segment).
    pub dmc: u16,
}

/// Places the export at `at` (in Rust, as ld65 does with the files' text:
/// the ca65 test checks the two agree byte for byte).
pub fn link(m: &GameMusic, at: GameLayout) -> Result<Linked, String> {
    let lanes = engine::Header::new(m.vrc6).lanes;
    let code_len = engine::build_for(m.vrc6).code().len();
    let mut rom = vec![0u8; 0x8000];
    let put = |rom: &mut Vec<u8>, a: usize, b: &[u8]| -> Result<(), String> {
        if a < 0x8000 || a + b.len() > 0x10000 {
            return Err(format!("${a:04X}: {} bytes don't fit $8000-$FFFF", b.len()));
        }
        rom[a - 0x8000..a - 0x8000 + b.len()].copy_from_slice(b);
        Ok(())
    };
    let mut song_at = Vec::new();
    let mut pc = at.org as usize + code_len;
    for g in &m.songs {
        song_at.push(pc as u16);
        pc += g.data.len();
    }
    let several = m.several();
    let (pf, pf_len) = m.pf();
    let samp = engine::Header::new(m.vrc6).samp as usize;
    let player_ram = at.ram as usize + engine::ram_bytes(lanes);
    let busy = player_ram + m.extra_ram();
    // The shared DMC table (several songs), then the code.
    let table = pc;
    let stop = table + 3 * m.dmc_table.len();
    let update = stop + 11 + 3 * silence_regs(m.vrc6).len();
    let start = update + 9;
    let end = pc + songs_code_bytes(m);
    let syms = if several {
        let song = if m.dmc_table.is_empty() { song_at[0] as usize } else { table - samp };
        SongSyms { song: song as u16, hdr: (player_ram - pf) as u16 }
    } else {
        SongSyms { song: song_at[0], hdr: song_at[0] }
    };
    // Samples.
    let mut dpcm_at = Vec::new();
    let dmc = (at.dmc.max(DMC_BASE) as usize).max(end).div_ceil(64) * 64;
    let mut d = dmc;
    for b in &m.samples {
        d = d.div_ceil(64) * 64;
        dpcm_at.push(d as u16);
        put(&mut rom, d, b)?;
        d += b.len();
    }
    let p = player_placed(m.vrc6, Layout { org: at.org, zp: at.zp, ram: at.ram }, Some(syms));
    put(&mut rom, at.org as usize, &p.bytes)?;
    for (k, g) in m.songs.iter().enumerate() {
        let base = song_at[k];
        let mut data = g.data.clone();
        for b in bytes_of(g, m.vrc6).iter().enumerate() {
            let v = |t: i32| (base as i32 + t) as u16;
            match *b.1 {
                Byte::Word(t) => {
                    data[b.0] = v(t) as u8;
                    data[b.0 + 1] = (v(t) >> 8) as u8;
                }
                Byte::Lo(t) => data[b.0] = v(t) as u8,
                Byte::Hi(t) => data[b.0] = (v(t) >> 8) as u8,
                Byte::Dpcm(n) => data[b.0] = ((dpcm_at[n] - DMC_BASE) >> 6) as u8,
                Byte::Plain(_) | Byte::WordHi => {}
            }
        }
        put(&mut rom, base as usize, &data)?;
    }
    // The shared table, cw_stop, cw_update, cw_start, as the songs file writes them.
    let mut c: Vec<u8> = Vec::new();
    for &(ctrl, smp, len) in &m.dmc_table {
        c.extend_from_slice(&[ctrl, ((dpcm_at[smp] - DMC_BASE) >> 6) as u8, len]);
    }
    let w = |c: &mut Vec<u8>, v: usize| c.extend_from_slice(&(v as u16).to_le_bytes());
    let sta = |c: &mut Vec<u8>, v: usize| {
        c.push(0x8D);
        c.extend_from_slice(&(v as u16).to_le_bytes());
    };
    // cw_stop
    c.extend_from_slice(&[0xA9, 1]);
    sta(&mut c, busy);
    c.extend_from_slice(&[0xA9, 0]);
    sta(&mut c, 0x4015);
    for &r in silence_regs(m.vrc6) {
        sta(&mut c, r as usize);
    }
    c.push(0x60);
    // cw_update
    c.push(0xAD);
    w(&mut c, busy);
    c.extend_from_slice(&[0xD0, 0x03, 0x4C]);
    w(&mut c, p.play as usize);
    c.push(0x60);
    // cw_start: a number past the last goes to cw_stop.
    let n = m.songs.len();
    let back = (stop as isize - (start as isize + 4)) as i8 as u8;
    c.extend_from_slice(&[0xC9, n as u8, 0xB0, back]);
    if several {
        let tab = start + 20;
        c.extend_from_slice(&[0xA8, 0x20]);
        w(&mut c, stop);
        c.extend_from_slice(&[0x98, 0x0A, 0xA8, 0xB9]);
        w(&mut c, tab + 1);
        c.extend_from_slice(&[0x48, 0xB9]);
        w(&mut c, tab);
        c.extend_from_slice(&[0x48, 0x60]);
        let first = tab + 2 * n;
        let init_song = first + 24 * n;
        for k in 0..n {
            w(&mut c, first + 24 * k - 1);
        }
        for &sa in song_at.iter().take(n) {
            c.extend_from_slice(&[0xA0, (pf_len - 1) as u8, 0xB9]);
            w(&mut c, sa as usize + pf);
            c.push(0x99);
            w(&mut c, player_ram);
            c.extend_from_slice(&[0x88, 0x10, 0xF7, 0xA9, sa as u8, 0xA0, (sa >> 8) as u8, 0x20]);
            w(&mut c, init_song);
            c.extend_from_slice(&[0xA9, 0]);
            sta(&mut c, busy);
            c.push(0x60);
        }
        // cw_init_song (the player's ptr, ppl, lane_spl, lane_phi, play_compute).
        let h = engine::Header::new(m.vrc6);
        let lanes = h.lanes as usize;
        let (ptr, ppl) = (at.zp, at.zp.wrapping_add(4));
        let lane_spl = at.ram as usize + (engine::FIELDS_AT - engine::RAM) as usize;
        let lane_phi = lane_spl + 17 * lanes;
        assert_eq!(start + 20 + 26 * n, table + c.len(), "cw_init_song's place");
        c.extend_from_slice(&[0x85, ptr, 0x84, ptr.wrapping_add(1), 0xA9, 0x0F]);
        sta(&mut c, 0x4015);
        c.extend_from_slice(&[0xA9, 0x40]);
        sta(&mut c, 0x4017);
        c.extend_from_slice(&[0xA9, 0x08]);
        sta(&mut c, 0x4001);
        sta(&mut c, 0x4005);
        c.extend_from_slice(&[0xA9, 0x80]);
        sta(&mut c, 0x4008);
        c.extend_from_slice(&[0xA9, 0]);
        if m.vrc6 {
            sta(&mut c, 0x9003);
        }
        c.extend_from_slice(&[0xAA, 0x9D]);
        w(&mut c, lane_spl);
        c.extend_from_slice(&[0xE8, 0xE0, (lanes * engine::NFIELDS as usize + 1) as u8, 0xD0, 0xF8]);
        c.extend_from_slice(&[0xA0, (2 * lanes - 1) as u8, 0xB1, ptr, 0x99]);
        w(&mut c, lane_spl);
        c.extend_from_slice(&[0x88, 0x10, 0xF8]);
        c.extend_from_slice(&[0xA0, (h.pt_pulse as usize + 7) as u8, 0xA2, 7, 0xB1, ptr, 0x95, ppl, 0x88, 0xCA, 0x10, 0xF8]);
        c.extend_from_slice(&[0xA9, 0xFF, 0xA2, (lanes - 1) as u8, 0x9D]);
        w(&mut c, lane_phi);
        c.extend_from_slice(&[0xCA, 0x10, 0xFA, 0x4C]);
        w(&mut c, p.compute as usize);
    } else {
        c.push(0x20);
        w(&mut c, stop);
        c.push(0x20);
        w(&mut c, p.init as usize);
        c.extend_from_slice(&[0xA9, 0]);
        sta(&mut c, busy);
        c.push(0x60);
    }
    assert_eq!(table + c.len(), end, "the songs file's code size");
    put(&mut rom, table, &c)?;
    Ok(Linked { rom, start: start as u16, update: update as u16, stop: stop as u16, init: p.init, play: p.play, cw_song: syms.song, busy: busy as u16, song_at, dpcm_at, end: end as u16, dmc: dmc as u16 })
}

/// A minimal NES for a linked export: 2 KB of RAM, the ROM, the APU and
/// VRC6 writes logged, the DMC's fetches halting the CPU.
struct Nes<'a> {
    ram: [u8; 0x800],
    rom: &'a [u8],
    shell: [u8; 6],
    log: Vec<(u16, u8)>,
    /// Each logged write's CPU cycle.
    at: Vec<u64>,
    stray: Option<(u16, u8)>,
    dmc: chip::engine6502::DmcReader,
}

const SHELL: u16 = 0x5000;

impl chip::cpu6502::Bus for Nes<'_> {
    fn read(&mut self, addr: u16, _cycle: u64) -> u8 {
        match addr {
            0x0000..=0x1FFF => self.ram[addr as usize & 0x7FF],
            SHELL..=0x5005 => self.shell[(addr - SHELL) as usize],
            0x8000..=0xFFFF => self.rom[addr as usize - 0x8000],
            _ => 0,
        }
    }

    fn write(&mut self, addr: u16, v: u8, cycle: u64) {
        match addr {
            0x0000..=0x1FFF => self.ram[addr as usize & 0x7FF] = v,
            a if chip::engine6502::is_sound_reg(a) => {
                if matches!(a, 0x4010..=0x4013 | 0x4015) {
                    self.dmc.write(a, v, cycle);
                }
                self.log.push((a, v));
                self.at.push(cycle);
            }
            _ => {
                if self.stray.is_none() {
                    self.stray = Some((addr, v));
                }
            }
        }
    }

    fn dmc_dma(&mut self, cycle: u64) -> Option<u16> {
        self.dmc.wants(cycle)
    }

    fn dmc_dma_fill(&mut self, _v: u8, _cycle: u64) {
        self.dmc.fetched();
    }
}

/// A game playing a linked export on our 6502 core, as a game would: its
/// RAM as the game leaves it (`fill`), `cw_start` (A = the song, X = 0)
/// whenever it likes, then `cw_update` once per NTSC frame.
pub struct Game<'a> {
    l: &'a Linked,
    bus: Nes<'a>,
    cpu: chip::cpu6502::Cpu,
    frame: usize,
}

impl<'a> Game<'a> {
    pub fn new(l: &'a Linked, fill: u8) -> Self {
        let mut cpu = chip::cpu6502::Cpu::new();
        cpu.s = 0xFD;
        Game { l, bus: Nes { ram: [fill; 0x800], rom: &l.rom, shell: [0; 6], log: Vec::new(), at: Vec::new(), stray: None, dmc: chip::engine6502::DmcReader::new() }, cpu, frame: 0 }
    }

    /// Runs the routine at `addr` (A = `a`, X = 0) to its return. With
    /// `nmi`, at that many cycles into it, an "NMI" calls `nmi.1` in the
    /// middle (the registers kept around it, as an NMI handler keeps them).
    fn call(&mut self, addr: u16, a: u8, nmi: Option<(u64, u16)>) -> Result<u32, String> {
        self.bus.shell = [0x20, addr as u8, (addr >> 8) as u8, 0x4C, 0x03, (SHELL >> 8) as u8];
        self.cpu.pc = SHELL;
        self.cpu.a = a;
        self.cpu.x = 0;
        let start = self.cpu.cycle;
        let mut nmi = nmi;
        loop {
            if let Some((at, handler)) = nmi.filter(|n| self.cpu.cycle - start >= n.0) {
                nmi = None;
                let (pc, a, x, y, p) = (self.cpu.pc, self.cpu.a, self.cpu.x, self.cpu.y, self.cpu.p);
                let _ = at;
                self.call(handler, 0, None)?;
                self.bus.shell = [0x20, addr as u8, (addr >> 8) as u8, 0x4C, 0x03, (SHELL >> 8) as u8];
                (self.cpu.pc, self.cpu.a, self.cpu.x, self.cpu.y, self.cpu.p) = (pc, a, x, y, p);
            }
            self.cpu.step(&mut self.bus).map_err(|e| format!("{e:?}"))?;
            if let Some((a, v)) = self.bus.stray {
                return Err(format!("wrote ${v:02X} to ${a:04X}"));
            }
            if self.cpu.pc == SHELL + 3 {
                return Ok((self.cpu.cycle - start) as u32);
            }
            if self.cpu.cycle - start > 200_000 {
                return Err(format!("${addr:04X} didn't return"));
            }
        }
    }

    /// `cw_start` with A = `song` (and, with `nmi`, an NMI calling
    /// `nmi.1` that many cycles in): its writes, and its cycles.
    pub fn start(&mut self, song: u8, nmi: Option<(u64, u16)>) -> Result<(Vec<(u16, u8)>, u32), String> {
        let c = self.call(self.l.start, song, nmi)?;
        self.bus.at.clear();
        Ok((std::mem::take(&mut self.bus.log), c))
    }

    /// A stop as a game makes it (`cw_start` with A = `CW_STOP`, $FF): its writes.
    pub fn stop(&mut self) -> Result<Vec<(u16, u8)>, String> {
        self.call(self.l.start, 0xFF, None)?;
        self.bus.at.clear();
        Ok(std::mem::take(&mut self.bus.log))
    }

    /// The next frame's `cw_update`, at its frame's cycle: its writes and cycles.
    pub fn frame(&mut self) -> Result<(Vec<(u16, u8)>, u32), String> {
        let at = chip::engine6502::frame_cycle(self.frame);
        if at > self.cpu.cycle {
            self.bus.dmc.idle(self.cpu.cycle, at);
            self.cpu.cycle = at;
        }
        self.frame += 1;
        let c = self.call(self.l.update, 0, None)?;
        self.bus.at.clear();
        Ok((std::mem::take(&mut self.bus.log), c))
    }

    /// [`Game::frame`] with each write's CPU cycle (for a render).
    pub fn frame_timed(&mut self) -> Result<Vec<(u64, u16, u8)>, String> {
        self.frame_timed_after(0)
    }

    /// [`Game::frame_timed`], the frame's tick `delay` cycles late (a game
    /// whose NMI comes that long after the NSF's frame tick).
    pub fn frame_timed_after(&mut self, delay: u64) -> Result<Vec<(u64, u16, u8)>, String> {
        let at = chip::engine6502::frame_cycle(self.frame) + delay;
        if at > self.cpu.cycle {
            self.bus.dmc.idle(self.cpu.cycle, at);
            self.cpu.cycle = at;
        }
        self.frame += 1;
        self.call(self.l.update, 0, None)?;
        let w = std::mem::take(&mut self.bus.log);
        let c = std::mem::take(&mut self.bus.at);
        Ok(c.into_iter().zip(w).map(|(c, (a, v))| (c, a, v)).collect())
    }

    /// `cw_start` (power-on: its writes at their cycles, from 0).
    pub fn start_timed(&mut self, song: u8) -> Result<Vec<(u64, u16, u8)>, String> {
        self.call(self.l.start, song, None)?;
        let w = std::mem::take(&mut self.bus.log);
        let c = std::mem::take(&mut self.bus.at);
        Ok(c.into_iter().zip(w).map(|(c, (a, v))| (c, a, v)).collect())
    }

    /// A byte of RAM.
    pub fn ram(&self, addr: u16) -> u8 {
        self.bus.ram[addr as usize & 0x7FF]
    }
}

/// What [`play`] returns: each frame's sound writes, and `cw_update`'s cycles.
pub type Played = (Vec<Vec<(u16, u8)>>, Vec<u32>);

/// Plays a linked export's song `song` the way a game does from power-on
/// (RAM zero; `cw_start`, then `cw_update` once per NTSC frame) for
/// `frames` frames: the sound writes per frame (frame 0 includes
/// `cw_start`'s) and `cw_update`'s cycles per frame.
pub fn play(l: &Linked, song: u8, frames: usize) -> Result<Played, String> {
    let mut g = Game::new(l, 0);
    let (mut first, _) = g.start(song, None)?;
    let mut out = Vec::with_capacity(frames);
    let mut cycles = Vec::with_capacity(frames);
    for _ in 0..frames {
        let (mut w, c) = g.frame()?;
        let mut all = std::mem::take(&mut first);
        all.append(&mut w);
        out.push(all);
        cycles.push(c);
    }
    Ok((out, cycles))
}
