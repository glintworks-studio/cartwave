//! The 6502 player as ca65 source (EE1; batch 6 spec §5.2, "GE1").
//!
//! A game that plays a Cartwave song ships our player inside its ROM, so the
//! export gives it the player as source it can assemble with ca65 and link
//! with ld65 wherever it likes. The text is printed from the engine's own
//! build ([`engine::program`]): every instruction from the assembled bytes,
//! every operand that is a label as that label's name, the zero page and RAM
//! as symbols the linker places, the registers as equates; the names and
//! comments come from [`notes`], next to the engine they describe. So the source
//! can't drift from [`Engine::code`](engine::Engine::code): assembled at
//! today's layout ($8000, zero page $00, RAM $0300) it gives the same bytes,
//! byte for byte (the ca65 test in `tests/game_code.rs`).
//!
//! The player code is under the zlib license (the owner, d-2026-12-10-23 5),
//! which its header carries; the song data is the game's own.
//!
//! What a source file holds, top to bottom: the license and how to call the
//! player; the register equates; the song header's offsets; the zero page
//! (`.segment "ZEROPAGE"`, 16 bytes); the RAM (`.segment "BSS"`); the code and
//! its tables (`.segment "CARTWAVE"`). The song data is not in it: the player
//! imports `cw_song`, the label of the song's header, which the song's file
//! exports (EE2 writes that file; today's layout puts the song right after
//! the player, as the NSF does).

use std::fmt::Write;

use chip::engine6502::asm::{self, Label, Mode, Op};
use chip::engine6502::engine::{self, Program};
use chip::engine6502::notes::{self, field_word, ram_word, routine_comment, zp_word, REGISTERS};

/// Where the linker puts the player: its code, its zero page, its RAM. The
/// song is placed right after the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub org: u16,
    pub zp: u8,
    pub ram: u16,
}

/// The layout the engine is built at today (the NSF's): code at $8000,
/// zero page from $00, RAM from $0300.
pub const LAYOUT_TODAY: Layout = Layout { org: engine::ORG, zp: 0, ram: engine::RAM };

/// The player's ca65 source for a 2A03 song, or a VRC6 song (`vrc6`).
pub fn player_source(vrc6: bool) -> String {
    Source::new(&engine::program(vrc6)).text()
}

/// The player's bytes as the linker would place them at `at`, worked out
/// from the same instruction list the source is printed from (the song
/// right after the code). At [`LAYOUT_TODAY`] it is [`Engine::code`](engine::Engine::code).
pub fn player_bytes_at(vrc6: bool, at: Layout) -> Vec<u8> {
    player_placed(vrc6, at, None).bytes
}

/// Where the player's song symbols are (EE2): `cw_song`, the header INIT
/// reads (and its DPCM sample table at `cw_song+H_SAMPLES`), and `cw_hdr`,
/// where PLAY reads its part (`cw_hdr+H_LEVEL` …).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SongSyms {
    pub song: u16,
    pub hdr: u16,
}

/// The player placed: its bytes and where `cw_init`, `cw_play` and
/// `play_compute` land.
// (EE1's test includes this file for the bytes alone.)
#[allow(dead_code)]
pub struct Placed {
    pub bytes: Vec<u8>,
    pub init: u16,
    pub play: u16,
    pub compute: u16,
}

/// [`player_bytes_at`], with the song symbols at `syms` (`None`: both right
/// after the code, as in an NSF).
pub fn player_placed(vrc6: bool, at: Layout, syms: Option<SongSyms>) -> Placed {
    let src = Source::new(&engine::program(vrc6));
    let end = at.org.wrapping_add(src.code.len() as u16);
    let syms = syms.unwrap_or(SongSyms { song: end, hdr: end });
    let entry = |name: &str| at.org + src.labels.iter().find(|l| l.1 == name).expect("an entry point").0 as u16;
    Placed { bytes: src.bytes_with(at, syms), init: entry("cw_init"), play: entry("cw_play"), compute: entry("play_compute") }
}

/// What one operand means, so it can be printed as a name and moved with
/// its symbol.
#[derive(Clone, Copy, Debug)]
enum Arg {
    None,
    Imm(u8),
    /// The zero page, from its start.
    Zp(u8),
    /// The RAM, from its start.
    Ram(u16),
    /// A register (never moves).
    Reg(u16),
    /// A label in the code, plus an offset (two's complement).
    Code(Label, u16),
    /// The song's header, plus an offset.
    Song(u16),
    /// The header's PLAY part (`cw_hdr`), plus an offset from the header.
    Hdr(u16),
    /// A branch to the code at this offset from the start.
    Branch(usize),
}

enum Item {
    Insn { op: Op, mode: Mode, arg: Arg },
    Data(u8),
}

/// The engine's program as a list of instructions and data, with each label's
/// name, ready to print or to place at another layout.
struct Source {
    vrc6: bool,
    lanes: u16,
    /// (offset from the start, item).
    items: Vec<(usize, Item)>,
    /// Labels to print: (offset from the start, name), in offset order.
    labels: Vec<(usize, String)>,
    /// Label index → its printed name.
    names: Vec<Option<String>>,
    code: Vec<u8>,
    org: u16,
}

impl Source {
    fn new(p: &Program) -> Self {
        let a = &p.asm;
        let code = a.code().to_vec();
        let org = a.org();
        let lanes = p.engine.head.lanes;
        let end = code.len();
        // Each label's offset, then its name: its own, or "<routine>_<n>" after
        // the named label it follows.
        let mut bound: Vec<(Label, usize)> =
            a.labels().filter(|&(l, _)| l != p.song && l != p.hdr).filter_map(|(l, at)| at.map(|v| (l, (v - org) as usize))).collect();
        bound.sort_by_key(|&(l, at)| (at, a.name_of(l).is_empty(), l.index()));
        let mut names: Vec<Option<String>> = vec![None; a.labels().count()];
        let mut routine = "start";
        let mut n = 0;
        for &(l, _) in &bound {
            let own = a.name_of(l);
            if own.is_empty() {
                n += 1;
                names[l.index()] = Some(format!("{routine}_{n}"));
            } else {
                routine = own;
                n = 0;
                names[l.index()] = Some(own.to_string());
            }
        }
        // One name per address (the first: a named one if any) for branches.
        let canon = |at: usize| bound.iter().find(|&&(_, v)| v == at).map(|&(l, _)| l);
        let mut items = Vec::new();
        let mut used = vec![false; names.len()];
        let mut at = 0;
        while at < end {
            if !a.is_insn(at) {
                items.push((at, Item::Data(code[at])));
                at += 1;
                continue;
            }
            let (op, mode, len) = asm::decode(&code, at).expect("an instruction the assembler wrote");
            let b = code.get(at + 1).copied().unwrap_or(0);
            let w = u16::from_le_bytes([b, code.get(at + 2).copied().unwrap_or(0)]);
            let arg = match mode {
                Mode::Imp => Arg::None,
                Mode::Imm => Arg::Imm(b),
                Mode::Zp | Mode::ZpX | Mode::ZpY | Mode::IzX | Mode::IzY => {
                    assert!((b as usize) < engine::ZP_BYTES, "${:04X}: zero page ${b:02X} is not the player's", org as usize + at);
                    Arg::Zp(b)
                }
                Mode::Abs | Mode::AbsX | Mode::AbsY | Mode::Ind => match a.abs_ref(at + 1) {
                    Some((l, off)) if l == p.song => Arg::Song(off),
                    Some((l, off)) if l == p.hdr => Arg::Hdr(off),
                    Some((l, off)) => {
                        let target = (a.labels().nth(l.index()).and_then(|x| x.1).expect("bound") - org) as usize;
                        let l = canon(target).unwrap_or(l);
                        used[l.index()] = true;
                        Arg::Code(l, off)
                    }
                    None if (engine::RAM..engine::RAM + engine::ram_bytes(lanes) as u16).contains(&w) => Arg::Ram(w - engine::RAM),
                    None if REGISTERS.iter().any(|r| r.0 == w) => Arg::Reg(w),
                    None => panic!("${:04X}: no name for the address ${w:04X}", org as usize + at),
                },
                Mode::Rel => {
                    let to = (at as isize + 2 + b as i8 as isize) as usize;
                    let l = canon(to).unwrap_or_else(|| panic!("${:04X}: a branch to no label", org as usize + at));
                    used[l.index()] = true;
                    Arg::Branch(to)
                }
            };
            items.push((at, Item::Insn { op, mode, arg }));
            at += len;
        }
        // Print a label when it is named and has code after it, or is used.
        let labels = bound
            .iter()
            .filter(|&&(l, at)| used[l.index()] || (!a.name_of(l).is_empty() && at < end))
            .map(|&(l, at)| (at, names[l.index()].clone().expect("named above")))
            .collect();
        let s = Source { vrc6: p.engine.vrc6, lanes, items, labels, names, code, org };
        s.check_names();
        s
    }

    /// The printed labels are unique; the zero page and RAM tables cover
    /// exactly what the engine uses.
    fn check_names(&self) {
        let fields: Vec<String> = engine::FIELD_NAMES.iter().map(|f| format!("lane_{f}")).collect();
        let mut seen: Vec<&str> = self.labels.iter().map(|x| x.1.as_str()).collect();
        seen.extend(engine::ZP_NAMES.iter().map(|z| z.0));
        seen.extend(engine::GLOBAL_NAMES.iter().map(|g| g.0));
        seen.extend(fields.iter().map(String::as_str));
        seen.push("wrote");
        seen.sort_unstable();
        let n = seen.len();
        seen.dedup();
        assert_eq!(seen.len(), n, "two symbols with one name");
        let mut next = 0;
        for &(_, at, n) in &engine::ZP_NAMES {
            assert_eq!(at, next, "the zero page names leave a gap");
            next += n;
        }
        assert_eq!(next as usize, engine::ZP_BYTES);
        for (k, &(_, at)) in engine::GLOBAL_NAMES.iter().enumerate() {
            assert_eq!(at, engine::RAM + k as u16);
        }
        assert_eq!(engine::FIELDS_AT, engine::RAM + engine::GLOBAL_NAMES.len() as u16);
    }

    /// A zero-page byte's name.
    fn zp_name(b: u8) -> String {
        let &(name, at, _) = engine::ZP_NAMES.iter().rev().find(|z| z.1 <= b).expect("the zero page starts at 0");
        plus(name, (b - at) as u16)
    }

    /// A RAM byte's name, from the RAM's start.
    fn ram_name(&self, off: u16) -> String {
        let globals = engine::GLOBAL_NAMES.len() as u16;
        if off < globals {
            return engine::GLOBAL_NAMES[off as usize].0.to_string();
        }
        let f = off - globals;
        if f == engine::NFIELDS * self.lanes {
            return "wrote".to_string();
        }
        plus(&format!("lane_{}", engine::FIELD_NAMES[(f / self.lanes) as usize]), f % self.lanes)
    }

    /// The song header's fields for this build: (offset, name, comment).
    fn header_fields(&self) -> Vec<(u16, &'static str, &'static str)> {
        notes::header_fields(self.vrc6).collect()
    }

    fn song_name(&self, sym: &str, off: u16) -> String {
        let f = self.header_fields();
        let &(at, name, _) = f.iter().rev().find(|x| x.0 <= off).expect("the header starts at 0");
        let field = if off == at { name.to_string() } else { format!("{name}+{}", off - at) };
        format!("{sym}+{field}")
    }

    fn label_name(&self, l: Label) -> &str {
        self.names[l.index()].as_deref().expect("a bound label")
    }

    fn branch_name(&self, to: usize) -> &str {
        self.labels.iter().find(|x| x.0 == to).map(|x| x.1.as_str()).expect("a printed label")
    }

    fn operand(&self, mode: Mode, arg: Arg) -> String {
        let name = match arg {
            Arg::None => return String::new(),
            Arg::Imm(v) => return format!("#${v:02X}"),
            Arg::Zp(b) => Self::zp_name(b),
            Arg::Ram(off) => self.ram_name(off),
            Arg::Reg(r) => REGISTERS.iter().find(|x| x.0 == r).expect("listed").1.to_string(),
            Arg::Code(l, off) => plus_signed(self.label_name(l), off),
            Arg::Song(off) => self.song_name("cw_song", off),
            Arg::Hdr(off) => self.song_name("cw_hdr", off),
            Arg::Branch(to) => self.branch_name(to).to_string(),
        };
        match mode {
            Mode::ZpX | Mode::AbsX => format!("{name},x"),
            Mode::ZpY | Mode::AbsY => format!("{name},y"),
            Mode::IzX => format!("({name},x)"),
            Mode::IzY => format!("({name}),y"),
            Mode::Ind => format!("({name})"),
            _ => name,
        }
    }

    fn used_registers(&self) -> Vec<u16> {
        let mut v: Vec<u16> = self
            .items
            .iter()
            .filter_map(|(_, it)| match it {
                Item::Insn { arg: Arg::Reg(r), .. } => Some(*r),
                _ => None,
            })
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn text(&self) -> String {
        let mut s = String::new();
        let ram = engine::ram_bytes(self.lanes);
        let _ = write!(s, "{}", header_comment(self.vrc6, self.code.len(), ram));
        s.push_str(".setcpu \"6502\"\n\n");
        s.push_str("; ---- Registers\n");
        for r in self.used_registers() {
            let &(at, name, what) = REGISTERS.iter().find(|x| x.0 == r).expect("listed");
            let _ = writeln!(s, "{name:<16}= ${at:04X}  ; {what}");
        }
        s.push_str("\n; ---- The song header: offsets from cw_song (one byte per lane in the per-lane rows)\n");
        for (at, name, what) in self.header_fields() {
            let _ = writeln!(s, "{name:<20}= {at:<3} ; {what}");
        }
        s.push_str("\n.export cw_init, cw_play\n; For cartwave_songs.s with several songs (its INIT reads the song's header through ptr):\n.export lane_spl, lane_phi, play_compute\n.exportzp ptr, ppl\n.import cw_song ; the song's header, as INIT reads it: the song's file defines it\n.import cw_hdr  ; where PLAY reads the header's part from H_LEVEL on (cw_song itself, or a copy in RAM)\n");
        s.push_str("\n; ---- Zero page: 16 bytes, anywhere in $00-$FF\n.segment \"ZEROPAGE\"\n");
        for (name, _, n) in engine::ZP_NAMES {
            let _ = writeln!(s, "{:<16}.res {n}  ; {}", format!("{name}:"), zp_word(name));
        }
        let _ = write!(s, "\n; ---- RAM: {ram} bytes, anywhere outside the zero page\n.segment \"BSS\"\n");
        for (name, _) in engine::GLOBAL_NAMES {
            let _ = writeln!(s, "{:<16}.res 1  ; {}", format!("{name}:"), ram_word(name));
        }
        let _ = writeln!(s, "; The lane fields: one byte per lane each (X = the lane, 0-{}).", self.lanes - 1);
        for name in engine::FIELD_NAMES {
            let _ = writeln!(s, "{:<16}.res {}  ; {}", format!("lane_{name}:"), self.lanes, field_word(name));
        }
        let _ = writeln!(s, "{:<16}.res 1  ; non-zero: the last frame marked a register to write", "wrote:");

        s.push_str("\n; ---- The player\n.segment \"CARTWAVE\"\n");
        let mut li = 0;
        let mut k = 0;
        while k < self.items.len() {
            let at = self.items[k].0;
            while li < self.labels.len() && self.labels[li].0 <= at {
                let name = &self.labels[li].1;
                if let Some(c) = routine_comment(name, self.vrc6) {
                    s.push('\n');
                    for line in c.lines() {
                        let _ = writeln!(s, "; {line}");
                    }
                }
                let _ = writeln!(s, "{name}:");
                li += 1;
            }
            match &self.items[k].1 {
                Item::Insn { op, mode, arg } => {
                    let mn = format!("{op:?}").to_lowercase();
                    let o = self.operand(*mode, *arg);
                    if o.is_empty() {
                        let _ = writeln!(s, "        {mn}");
                    } else {
                        let _ = writeln!(s, "        {mn} {o}");
                    }
                    k += 1;
                }
                Item::Data(_) => {
                    // A row of up to 16 bytes, up to the next label.
                    let stop = self.labels.get(li).map_or(usize::MAX, |x| x.0);
                    let mut row = Vec::new();
                    while k < self.items.len() && row.len() < 16 && self.items[k].0 < stop {
                        match self.items[k].1 {
                            Item::Data(b) => row.push(format!("${b:02X}")),
                            Item::Insn { .. } => break,
                        }
                        k += 1;
                    }
                    let _ = writeln!(s, "        .byte {}", row.join(","));
                }
            }
        }
        while li < self.labels.len() {
            let _ = writeln!(s, "{}:", self.labels[li].1);
            li += 1;
        }
        s
    }

    /// The player's bytes placed at `to`, with the song symbols at `syms`.
    fn bytes_with(&self, to: Layout, syms: SongSyms) -> Vec<u8> {
        let mut out = self.code.clone();
        let move_code = |v: u16| v.wrapping_sub(self.org).wrapping_add(to.org);
        for (at, it) in &self.items {
            let Item::Insn { arg, .. } = it else { continue };
            let word = |out: &mut Vec<u8>, v: u16| {
                out[at + 1] = v as u8;
                out[at + 2] = (v >> 8) as u8;
            };
            match *arg {
                Arg::Zp(b) => out[at + 1] = to.zp.wrapping_add(b),
                Arg::Ram(off) => word(&mut out, to.ram + off),
                Arg::Code(..) => word(&mut out, move_code(u16::from_le_bytes([self.code[at + 1], self.code[at + 2]]))),
                Arg::Song(off) => word(&mut out, syms.song.wrapping_add(off)),
                Arg::Hdr(off) => word(&mut out, syms.hdr.wrapping_add(off)),
                Arg::None | Arg::Imm(_) | Arg::Reg(_) | Arg::Branch(_) => {}
            }
        }
        out
    }
}

/// `name`, or `name+k`.
fn plus(name: &str, k: u16) -> String {
    if k == 0 {
        name.to_string()
    } else {
        format!("{name}+{k}")
    }
}

/// `name` plus a two's-complement offset.
fn plus_signed(name: &str, k: u16) -> String {
    match k as i16 {
        0 => name.to_string(),
        d if d < 0 => format!("{name}-{}", -(d as i32)),
        d => format!("{name}+{d}"),
    }
}

fn header_comment(vrc6: bool, bytes: usize, ram: usize) -> String {
    let (build, lanes) = notes::build_line(vrc6);
    format!(
        "; cartwave_player.s: the Cartwave music player for the NES, {build} build ({lanes}).
; {bytes} bytes of code and tables; 16 bytes of zero page; {ram} bytes of RAM.
;
; SPDX-License-Identifier: Zlib
; Copyright (c) 2026 Jeffrey Scott Frederick
;
; This software is provided 'as-is', without any express or implied
; warranty.  In no event will the authors be held liable for any damages
; arising from the use of this software.
;
; Permission is granted to anyone to use this software for any purpose,
; including commercial applications, and to alter it and redistribute it
; freely, subject to the following restrictions:
;
; 1. The origin of this software must not be misrepresented; you must not
;    claim that you wrote the original software. If you use this software
;    in a product, an acknowledgment in the product documentation would be
;    appreciated but is not required.
; 2. Altered source versions must be plainly marked as such, and must not be
;    misrepresented as being the original software.
; 3. This notice may not be removed or altered from any source distribution.
;
; How a game uses it: through cartwave_songs.s, never calling cw_init
; itself. cw_start (A = the song, X = the region, NTSC for now; CW_STOP
; stops) silences the last song, picks the new one and starts it (one song:
; cw_init here; several: its cw_init_song, which reads the header through
; ptr); cw_update, once per frame from the NMI, calls cw_play here unless
; cw_start is working or the music is stopped. Each
; cw_play first writes the registers the last frame worked out, all at once,
; then works out the next frame. The player uses no IRQ and touches nothing but the
; registers listed below, its zero page and its RAM.
;
; Assemble with ca65 and link with ld65. The segments: CARTWAVE (code and
; tables, read-only), ZEROPAGE and BSS. The song data is not in this file:
; cw_song is the label of the song's header and cw_hdr where its PLAY part
; is read from (cw_song itself, or a copy in RAM), which the song's file
; exports; the song must be visible to the CPU while it plays.
;
; This file is printed from the engine Cartwave plays its songs with, so the
; two can't differ: at $8000, with the zero page at $00 and the RAM at $0300,
; it assembles to the engine's exact bytes.

"
    )
}
