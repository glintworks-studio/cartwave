//! Our 6502 sound engine for the 2A03 and the VRC6 (phase A spec §6.1), as a program
//! for [`super::asm`]. Written for Cartwave from the NESdev APU pages and
//! Cartwave's own driver (`crate::driver`, `crate::instrument`): it does on
//! the console what `Driver::tick_lane` does in Rust, lane by lane, so the
//! APU and VRC6 writes of every frame are the same writes, in the same order.
//!
//! **Two builds** ([`build_for`]): the 2A03's five lanes, or eight with the
//! VRC6's (T48): Pulse 1 and 2 ($9000-$9002, $A000-$A002: duty and mode bit,
//! volume, 12-bit period with the enable bit) and the saw ($B000-$B002: the
//! accumulator rate, period). The VRC6 build's INIT also writes $9003 = $00
//! after the 2A03's power-up writes, as the driver does.
//!
//! Entry points, as an NSF's: **INIT** (A = song, X = region; both ignored
//! in phase A: one song, NTSC) and **PLAY**, once per frame. The song data
//! (`super::compile`) follows the code; its header is at [`Engine::song`].
//!
//! **The flush** (T49; the owner's decision of 2026-12-04): the lanes write
//! no register while they work. A register write updates the lane's shadow
//! (`F_CTL`, `F_PLO`, `F_PHI`, as before) and marks it (`W_*`, in `F_VALID`);
//! PLAY starts by writing every marked register in one burst, in the
//! driver's order (lane by lane; per lane the control byte, sweep, period
//! low, high; the DMC's note-on as its six writes), and only then works out
//! the next frame. INIT's power-up writes are made at once; INIT then works
//! out frame 0, which the first PLAY writes. So frame k's writes come from
//! PLAY k, at its start, whatever the frame costs: a few dozen to a few
//! hundred cycles after the frame tick, not wherever the lane's work ends.
//! A frame writes each register at most once (twice for the DMC's $4015),
//! as the driver does, so marks and shadows hold the same writes as a log
//! would, with one byte of RAM (`wrote`: none marked, the flush is skipped).
//!
//! What the 6502 does each frame, per lane (Pulse 1, Pulse 2, Triangle,
//! Noise, DMC; then VRC6 Pulse 1, Pulse 2, Saw): read the lane's events (note-on, release, hold, instrument,
//! volume, wait); step the volume, arpeggio and duty macros (loop, release
//! point, arpeggio speed); end a release tail when the volume macro is done;
//! look up the period (note + arpeggio) in the song's period table; scale
//! the volume (note × macro × channel, the driver's `scale_volume`, from a
//! 256-byte table); and write only the registers whose value changed, as
//! the driver does (a period's high byte only when its bits change).
//!
//! Vibrato is the driver's float pitch arithmetic, so the compiler
//! tabulates it per instrument (one row per vibrato phase, one column per
//! note) and the engine steps the phase like a looping macro. The pitch
//! macro sums 1/16 semitones (`MacroState::enter_pitch`, clamped to ±96
//! semitones) in 16 bits; its periods come from a per-instrument table, one
//! entry per 1/16 semitone from the lowest note and sum to the highest
//! (every value there is a sum of dyadic numbers, so exactly the driver's).
//! An instrument with both (T59) adds the sum to the vibrato's sine in
//! floating point, and the sum of the presets' scoops never settles (their
//! last step is added every frame), so no small table covers it: the
//! compiler writes each note's period per frame from its note-on (its
//! **envelope**, `I_ENV`, as long as the song plays that note, or up to a
//! loop marker once the macro state repeats), and the engine steps a
//! pointer through it. A pitch macro without vibrato is played the same
//! way (a slide on every channel costs about a sixth less, and the
//! envelopes are smaller than the 1/16-semitone tables); the macro and the
//! table remain for a pitch macro or arpeggio with a release point.
//!
//! **Cost.** The driver writes a register only when its value changes, and
//! its values depend only on the macro positions (and the note, fixed from
//! its note-on). So a frame in which no position moved writes nothing, and
//! the engine skips it; a frame in which only the volume or duty moved
//! keeps the period, and one in which only the arpeggio or vibrato moved
//! keeps the control byte (`DIRTY`). A frame that stopped at "no period"
//! marks the control byte stale, so the next one computes it. Each shortcut
//! gives exactly the writes the full computation would.
//!
//! The song's loop is a stream event (`EV_LOOP`, `compile::compile_loop`);
//! seek snapshots are the machine's (`super::Machine::snapshot`); the
//! listing is [`Engine::listing`]. Not yet (T59 leaves them): frame-tick
//! automation, and leaving out the code of features a song doesn't use
//! (beyond the VRC6's, which only its build has). The 2A03 build is at
//! its 2,500-byte budget with every feature, so automation first needs
//! room.

use super::asm::{Addr, Am, Am::*, Asm, Label, Op::*};

/// Where the engine's code starts (the NSF load address).
pub const ORG: u16 = 0x8000;

// Zero page (16 bytes).
const PTR: u8 = 0x00; // event stream pointer
const IP: u8 = 0x02; // instrument pointer (also the instrument table's)
const PPL: u8 = 0x04; // pulse period table: low bytes, high bytes
const PPH: u8 = 0x06;
const PTL: u8 = 0x08; // triangle period table: low bytes, high bytes
const PTH: u8 = 0x0A;
const T0: u8 = 0x0C;
const T1: u8 = 0x0D;
const T2: u8 = 0x0E; // a note-on event was read; on noise, a note-on frame
const DIRTY: u8 = 0x0F; // what moved this frame (`D_*`)
/// Zero-page bytes the engine uses.
pub const ZP_BYTES: usize = 16;
// DIRTY bits: the volume or duty macro moved (the control byte may
// change); the arpeggio or vibrato moved (the period may change); the
// period is the one already written (from the shadows, not the table).
const D_CTL: u8 = 1;
const D_PER: u8 = 2;
const D_SHADOW: u8 = 0x80;
// F_VALID bits: the control and sweep shadows hold what was written; the
// last period lookup found none; the control byte wasn't computed since a
// macro moved (that frame stopped at "no period").
const V_CTL: u8 = 1;
const V_SWP: u8 = 2;
const V_NONE: u8 = 4;
const V_STALE: u8 = 8;
// F_VALID's high bits: the registers this frame wrote, for the next PLAY's
// flush (the shadows hold their values). In the driver's order: the control
// byte (a note-off's too), the sweep (DMC: a looping sample stopped; saw:
// the note-off's $B002 = 0), the period's low byte, its high byte. The DMC's
// note-on (six writes) is its "control byte".
const W_CTL: u8 = 0x80;
const W_SWP: u8 = 0x40;
const W_LO: u8 = 0x20;
const W_HI: u8 = 0x10;
const W_ALL: u8 = W_CTL | W_SWP | W_LO | W_HI;

/// The engine's RAM: the globals, then the lane fields (one byte per lane
/// each, indexed by X).
pub const RAM: u16 = 0x0300;
const FVOL: u16 = RAM;
const FARP: u16 = RAM + 1;
const FDUTY: u16 = RAM + 2;
const NLO: u16 = RAM + 3;
const NHI: u16 = RAM + 4;
const FIELDS: u16 = RAM + 5;
// The lane fields, by number.
const F_SPL: u16 = 0;
const F_SPH: u16 = 1;
const F_WAIT: u16 = 2;
const F_ON: u16 = 3;
const F_WANT: u16 = 4;
const F_REL: u16 = 5;
const F_PITCH: u16 = 6;
const F_VOL: u16 = 7; // VRC6 pulse: the note's volume; saw: its rate row
const F_IPL: u16 = 8;
const F_IPH: u16 = 9;
const F_PV: u16 = 10;
const F_PA: u16 = 11;
const F_PD: u16 = 12;
const F_HOLD: u16 = 13;
const F_CTL: u16 = 14;
// 15: free (the noise's $400E shadow is F_PLO since the flush, T49).
const F_PLO: u16 = 16;
const F_PHI: u16 = 17;
const F_VALID: u16 = 18;
const F_PP: u16 = 19; // pitch macro position
const F_ACL: u16 = 20; // the pitch macro's sum (1/16 semitones, signed 16 bits); I_ENV: the envelope's address
const F_ACH: u16 = 21;
const F_PB: u16 = 22; // vibrato phase
const F_FRZ: u16 = 23; // sequences that can't move until a release or note-on (`Z_*`)
/// The lane fields (one byte per lane each).
pub const NFIELDS: u16 = 24;
// F_FRZ bits: the volume, arpeggio, duty and vibrato sequences.
const Z_VOL: u8 = 1;
const Z_ARP: u8 = 2;
const Z_DUTY: u8 = 4;
const Z_PITCH: u8 = 32; // the pitch macro: its step can't move and its value is 0
const Z_PPOS: u8 = 64; // its step can't move

/// The lanes: the 2A03's five (Pulse 1, Pulse 2, Triangle, Noise, DMC),
/// then the VRC6's three (Pulse 1, Pulse 2, Saw) in a VRC6 build.
pub const LANES_2A03: u16 = 5;
pub const LANES_VRC6: u16 = 8;

/// RAM bytes outside the zero page for `lanes` lanes: the globals, the lane
/// fields, and `wrote` (non-zero: this frame wrote a register).
pub const fn ram_bytes(lanes: u16) -> usize {
    5 + (lanes * NFIELDS) as usize + 1
}
/// RAM bytes outside the zero page, a 2A03 song's engine.
pub const RAM_BYTES: usize = ram_bytes(LANES_2A03);
/// RAM bytes outside the zero page, a VRC6 song's engine.
pub const RAM_BYTES_VRC6: usize = ram_bytes(LANES_VRC6);

/// A lane field's address, indexed by X.
#[derive(Clone, Copy)]
struct Ly {
    n: u16,
}

impl Ly {
    fn x(self, k: u16) -> Am {
        abx(FIELDS + self.n * k)
    }
}

/// The song header (written by `super::compile`): offsets from the song's
/// address. The per-lane rows have one byte per lane; a period table is
/// its low bytes' address, its high bytes' address and its first note.
///
/// Three parts (EE2, the owner's d-2026-12-10-52): what INIT alone reads
/// (the streams, the pulse and triangle tables' addresses); what PLAY reads
/// every frame (from `pf`, `pf_len` bytes: the player reads it at `cw_hdr`,
/// which a game with several songs copies to RAM); the DPCM sample table,
/// read at a DMC note-on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub lanes: u16,
    /// The lane's event stream (0 in the high byte: none).
    pub spl: u16,
    pub sph: u16,
    /// The channel volume (Volume control).
    pub level: u16,
    /// Pulse and noise: the envelope mode ($80 constant, $00 decay, $20
    /// loop). VRC6 pulse: $80.
    pub mode: u16,
    /// Pulse: duty << 6. VRC6 pulse: duty << 4 ($F0: the mode bit). Noise:
    /// the mode bit. DMC: the loop flag.
    pub duty: u16,
    pub sweep: u16,
    /// The pulse and triangle tables' addresses (low bytes', high bytes'),
    /// read by INIT; their first notes, read every frame.
    pub pt_pulse: u16,
    pub pt_tri: u16,
    pub pt_pulse_first: u16,
    pub pt_tri_first: u16,
    /// What PLAY reads every frame: from here, this many bytes.
    pub pf: u16,
    pub pf_len: u16,
    /// VRC6 pulse and saw period tables (VRC6 build only).
    pub pt_v6: u16,
    pub pt_saw: u16,
    /// DPCM samples: control, address, length.
    pub samp: u16,
    /// The saw's rate rows (VRC6 build only): per row, the rate for the
    /// volume macro's 16 values; the note's row is its offset.
    pub sawt: u16,
    pub len: usize,
}

impl Header {
    pub const fn new(vrc6: bool) -> Self {
        let n = if vrc6 { LANES_VRC6 } else { LANES_2A03 };
        // INIT's part: the streams, the two tables' addresses.
        let pf = 2 * n + 8;
        // PLAY's part: the channel rows, the two first notes, then (VRC6)
        // the extra pulse and saw tables and the saw's rate rows.
        let pt_v6 = pf + 4 * n + 2;
        let pf_len = 4 * n + 2 + if vrc6 { 12 } else { 0 };
        let samp = pf + pf_len;
        let len = samp + 3 * crate::samples::SAMPLE_COUNT as u16;
        Header {
            lanes: n,
            spl: 0,
            sph: n,
            pt_pulse: 2 * n,
            pt_tri: 2 * n + 4,
            level: pf,
            mode: pf + n,
            duty: pf + 2 * n,
            sweep: pf + 3 * n,
            pt_pulse_first: pf + 4 * n,
            pt_tri_first: pf + 4 * n + 1,
            pt_v6,
            pt_saw: pt_v6 + 5,
            sawt: pt_v6 + 10,
            pf,
            pf_len,
            samp,
            len: len as usize,
        }
    }
}

// Event bytes (super::compile writes them).
pub const EV_NOTE_MAX: u8 = 0x7F;
pub const EV_REL: u8 = 0x80;
/// The instrument's address follows (low, high).
pub const EV_INST: u8 = 0x81;
pub const EV_VOL: u8 = 0x82;
pub const EV_WAIT: u8 = 0x83;
pub const EV_END: u8 = 0x84;
pub const EV_HOLD: u8 = 0x85;
/// The stream goes on at the address that follows (low, high), in the
/// same frame: the song's loop (`compile::compile_loop`).
pub const EV_LOOP: u8 = 0x86;

// Instrument layout: flags, arpeggio speed, then the offsets (from the
// instrument's start; 0 = none) of the volume, arpeggio and duty sequences,
// then the vibrato's (`I_VIB_*`).
// Each sequence: the compiler's answers to `Seq::step`'s questions (`S_*`),
// then the data.
pub const I_VOL: u8 = 1;
pub const I_ARP: u8 = 2;
pub const I_DUTY: u8 = 4;
pub const I_RELEASE: u8 = 8;
pub const I_VIB: u8 = 16;
pub const I_PITCH: u8 = 32;
/// The period per frame from the note's envelope (`I_ETAB`), in place of
/// the arpeggio, pitch macro and vibrato.
pub const I_ENV: u8 = 64;
/// Instrument header, the vibrato: where its phase loops back to (× 2), the
/// first note of its period block, the block's address (per phase, its
/// row's address; a row is per note, the period's low and high byte), the
/// phases (× 2).
pub const I_VIB_LOOP: u8 = 5;
pub const I_VIB_BASE: u8 = 6;
/// The offset of a byte per phase: 1 if its periods are those of every
/// phase that can come before it (the vibrato then moves nothing).
pub const I_VIB_SAME: u8 = 7;
pub const I_VIB_BLOCK: u8 = 8;
pub const I_VIB_PHASES: u8 = 10;
/// The pitch macro: its sequence's offset; the first note of its period
/// table; the table's address less 2 × the lowest sum (so the period of
/// note n with sum s is at it + 32 × (n − first) + 2 × s: low byte, high
/// byte, none: $FF high). An instrument has a pitch macro or vibrato.
pub const I_PSEQ: u8 = 11;
pub const I_PBASE: u8 = 12;
pub const I_PTAB: u8 = 13;
/// `I_ENV`: the address of a table of envelope addresses, less 2 × the
/// lowest note (note n's at it + 2n). An envelope is the note's period
/// per frame from its note-on (low byte, high byte; none: $FF high).
pub const I_ETAB: u8 = 15;
/// An envelope entry's high byte, besides the period's bits and none
/// ($FF): a loop marker ($FE; the entry's low byte and the next byte are
/// the address to go on from).
pub const E_LOOP: u8 = 0xFE;
pub const I_HEADER: u8 = 17;
/// `Seq::step` as two (stop, jump) pairs, held then released: a step at
/// or past the stop goes to the jump, else one on. (Held: the release
/// point, else the last step; released: the last step.) The released pair
/// is 2 on: `F_REL` is 0 held and 2 released.
pub const S_STOP_H: u8 = 0;
pub const S_JUMP_H: u8 = 1;
pub const S_STOP_R: u8 = 2;
pub const S_JUMP_R: u8 = 3;
/// The last step.
pub const S_LAST: u8 = S_STOP_R;
/// `Seq::release_pos` ($FF: stay).
pub const S_RELPOS: u8 = 4;
/// 1 if the tail can finish (`Seq::finished` at the last step).
pub const S_CAN_END: u8 = 5;
/// The values start here.
pub const S_DATA: u8 = 6;

/// The assembled engine.
pub struct Engine {
    bytes: [u8; super::asm::MAX_BYTES],
    len: usize,
    pub init: u16,
    pub play: u16,
    /// Where the song data (its header first) must be loaded: the first
    /// address after the code.
    pub song: u16,
    /// Built for a VRC6 song (eight lanes).
    pub vrc6: bool,
    /// The song header's layout for this build.
    pub head: Header,
    /// The routines' names and addresses, in address order (a profile, the listing).
    marks: [(&'static str, u16); MAX_MARKS],
    n_marks: usize,
}

const MAX_MARKS: usize = 48;

impl Engine {
    /// The machine code, loaded at [`ORG`].
    pub fn code(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// RAM bytes outside the zero page.
    pub fn ram_bytes(&self) -> usize {
        ram_bytes(self.head.lanes)
    }

    /// The routines (and the volume table) by address: (name, address).
    pub fn marks(&self) -> &[(&'static str, u16)] {
        &self.marks[..self.n_marks]
    }

    /// The engine's listing: per instruction its address, bytes and text,
    /// each routine headed by its name; the volume table as data. (The
    /// spec's §6.1 asks for one beside the code; ours is made from the
    /// assembled bytes, so it can't drift from them.)
    pub fn listing<W: core::fmt::Write>(&self, w: &mut W) -> core::fmt::Result {
        let code = self.code();
        writeln!(w, "; Cartwave 6502 sound engine, {} build: {} bytes at ${ORG:04X}; INIT ${:04X}, PLAY ${:04X}; song data at ${:04X}", if self.vrc6 { "VRC6" } else { "2A03" }, code.len(), self.init, self.play, self.song)?;
        let data = self.marks().iter().find(|m| m.0 == "scale table").map_or(code.len(), |m| (m.1 - ORG) as usize);
        let mut at = 0;
        while at < code.len() {
            let addr = ORG + at as u16;
            for m in self.marks().iter().filter(|m| m.1 == addr) {
                writeln!(w, "; ---- {}", m.0)?;
            }
            if at >= data {
                let n = (code.len() - at).min(16);
                write!(w, "${addr:04X}  .byte")?;
                for (k, b) in code[at..at + n].iter().enumerate() {
                    write!(w, "{}${b:02X}", if k == 0 { " " } else { "," })?;
                }
                writeln!(w)?;
                at += n;
                continue;
            }
            let mut text = Text::default();
            let len = super::asm::disassemble(code, at, ORG, &mut text)?;
            write!(w, "${addr:04X}  ")?;
            for k in 0..3 {
                match code.get(at + k).filter(|_| k < len) {
                    Some(b) => write!(w, "{b:02X} ")?,
                    None => write!(w, "   ")?,
                }
            }
            writeln!(w, " {}", text.as_str())?;
            at += len;
        }
        Ok(())
    }

    /// The routine `addr` is in.
    pub fn routine_at(&self, addr: u16) -> &'static str {
        self.marks().iter().rev().find(|m| m.1 <= addr).map_or("?", |m| m.0)
    }
}

fn ab(a: u16) -> Am {
    Abs(Addr::At(a))
}
fn abx(a: u16) -> Am {
    AbsX(Addr::At(a))
}
fn aby(a: u16) -> Am {
    AbsY(Addr::At(a))
}

/// Builds the engine for a 2A03 song.
pub fn build() -> Engine {
    build_for(false)
}

/// Builds the engine for a 2A03 song, or with the VRC6 (`vrc6`).
pub fn build_for(vrc6: bool) -> Engine {
    program(vrc6).engine
}

/// The engine with its assembler as the build left it: besides the bytes,
/// where each instruction starts, the labels and their names, and which
/// operands are labels. The ca65 source of the player (EE1) is printed
/// from it, so the source can't drift from [`Engine::code`].
pub struct Program {
    pub asm: Asm,
    /// The song data's label: the first address after the code (in the
    /// source, a symbol the song's file defines).
    pub song: Label,
    /// What PLAY reads every frame (`cw_hdr` in the source): at `song` in
    /// the engine's own build.
    pub hdr: Label,
    pub engine: Engine,
}

/// The zero page by name: (name, address, bytes), in address order,
/// covering all [`ZP_BYTES`].
pub const ZP_NAMES: [(&str, u8, u8); 10] = [
    ("ptr", PTR, 2),
    ("ip", IP, 2),
    ("ppl", PPL, 2),
    ("pph", PPH, 2),
    ("ptl", PTL, 2),
    ("pth", PTH, 2),
    ("t0", T0, 1),
    ("t1", T1, 1),
    ("t2", T2, 1),
    ("dirty", DIRTY, 1),
];

/// The RAM's globals by name: (name, address), one byte each, from [`RAM`].
pub const GLOBAL_NAMES: [(&str, u16); 5] = [("fvol", FVOL), ("farp", FARP), ("fduty", FDUTY), ("nlo", NLO), ("nhi", NHI)];

/// Where the lane fields start: field `k` of lane `x` is at
/// `FIELDS_AT + k × lanes + x`; `wrote` follows the last field.
pub const FIELDS_AT: u16 = FIELDS;

/// The lane fields' names, by field number ([`NFIELDS`] of them).
pub const FIELD_NAMES: [&str; NFIELDS as usize] = [
    "spl", "sph", "wait", "on", "want", "rel", "pitch", "vol", "ipl", "iph", "pv", "pa", "pd", "hold", "ctl", "unused", "plo", "phi", "valid", "pp", "acl", "ach", "pb", "frz",
];

/// Builds the engine and keeps its assembler ([`Program`]).
pub fn program(vrc6: bool) -> Program {
    let h = Header::new(vrc6);
    let ly = Ly { n: h.lanes };
    let lanes = h.lanes as u8;
    let mut asm_owned = Asm::new(ORG);
    let a = &mut asm_owned;
    let song = a.label();
    // What PLAY reads every frame: the header's own bytes (`song`) in an NSF
    // or ROM; in a game with several songs, the copy in RAM (EE2).
    let hdr = a.label();
    let stab = a.label();
    let sx = |off: u16| AbsX(Addr::L(song, off));
    let hx = |off: u16| AbsX(Addr::L(hdr, off));
    let ha = |off: u16| Abs(Addr::L(hdr, off));
    let l = |a: &mut Asm| a.label();

    // Shared routines, bound below.
    let lane = l(a);
    let update = l(a);
    let note_on = l(a);
    let note_off = l(a);
    let advance = l(a);
    let release = l(a);
    let relpos = l(a);
    let done = l(a);
    let apply = l(a);
    let volbits = l(a);
    let wperiod = l(a);
    let vperiod = l(a);
    let pperiod = l(a);
    let speriod = l(a);
    let fvol = l(a);
    let ptail = l(a);
    let compute = l(a);
    let wmark = l(a);
    let v6hi = l(a);
    let times4 = l(a);
    let wrote = FIELDS + h.lanes * NFIELDS;

    // ---- INIT: the driver's power-up writes; lane state from the header.
    let init = a.here();
    let init_l = a.here_label();
    a.i(LDA, Imm(0x0F));
    a.i(STA, ab(0x4015));
    a.i(LDA, Imm(0x40)); // 4-step sequence, IRQ inhibited
    a.i(STA, ab(0x4017));
    a.i(LDA, Imm(0x08)); // sweeps off, negate set
    a.i(STA, ab(0x4001));
    a.i(STA, ab(0x4005));
    a.i(LDA, Imm(0x80)); // triangle linear counter halted at 0
    a.i(STA, ab(0x4008));
    a.i(LDA, Imm(0));
    if vrc6 {
        a.i(STA, ab(0x9003)); // the VRC6's frequency control: normal
    }
    a.i(TAX, Imp);
    let clr = a.here_label();
    a.i(STA, abx(FIELDS));
    a.i(INX, Imp);
    a.i(CPX, Imm(lanes * NFIELDS as u8 + 1)); // and `wrote`
    a.i(BNE, Rel(clr));
    a.i(LDX, Imm(lanes - 1));
    let il = a.here_label();
    a.i(LDA, sx(h.spl));
    a.i(STA, ly.x(F_SPL));
    a.i(LDA, sx(h.sph));
    a.i(STA, ly.x(F_SPH));
    a.i(LDA, Imm(0xFF));
    a.i(STA, ly.x(F_PHI));
    a.i(DEX, Imp);
    a.i(BPL, Rel(il));
    a.i(LDX, Imm(3));
    let pt = a.here_label();
    a.i(LDA, sx(h.pt_pulse));
    a.i(STA, ZpX(PPL));
    a.i(LDA, sx(h.pt_tri));
    a.i(STA, ZpX(PTL));
    a.i(DEX, Imp);
    a.i(BPL, Rel(pt));
    // Frame 0 into the shadows: the first PLAY writes it.
    a.i(JMP, Abs(compute.into()));

    // ---- PLAY: the flush (the owner's decision of 2026-12-04): last
    // frame's register writes, all in one burst before anything else, in
    // the driver's order (lane by lane; per lane its control byte, sweep,
    // period low, high: `W_*`), each value from the lane's shadows. Then
    // this frame into the shadows, every lane in the driver's order.
    let play = a.here();
    let play_l = a.here_label();
    flush(a, ly, &h, vrc6, wrote, [song, hdr, times4, v6hi, compute]);
    a.bind(compute);
    for x in 0..lanes - 1 {
        a.i(LDX, Imm(x));
        a.i(JSR, Abs(lane.into()));
    }
    a.i(LDX, Imm(lanes - 1));
    a.i(JMP, Abs(lane.into())); // its RTS is PLAY's

    // ---- One lane (X). Events first.
    a.bind(lane);
    let go = l(a);
    a.i(LDA, ly.x(F_SPH)); // (its stream's high byte: 0, no stream; the header's, from INIT)
    a.i(BNE, Rel(go));
    a.i(RTS, Imp); // a lane with no events
    a.bind(go);
    let read = l(a);
    a.i(LDA, ly.x(F_WAIT));
    a.i(BEQ, Rel(read));
    a.i(DEC, ly.x(F_WAIT));
    a.i(JMP, Abs(update.into()));
    a.bind(read);
    a.i(LDA, ly.x(F_SPL));
    a.i(STA, Zp(PTR));
    a.i(LDA, ly.x(F_SPH));
    a.i(STA, Zp(PTR + 1));
    a.i(LDY, Imm(0));
    let rloop = a.here_label();
    let (ev_note, ev_rel, ev_inst, ev_vol, ev_wait, ev_hold, save) = (l(a), l(a), l(a), l(a), l(a), l(a), l(a));
    for (lb, name) in [(rloop, "read_event"), (ev_note, "ev_note"), (ev_rel, "ev_release"), (ev_inst, "ev_instrument"), (ev_vol, "ev_volume"), (ev_wait, "ev_wait"), (ev_hold, "ev_hold"), (save, "ev_save")] {
        a.name(lb, name);
    }
    a.i(LDA, IzY(PTR));
    a.i(INY, Imp);
    a.i(CMP, Imm(EV_WAIT)); // the most frequent first
    a.i(BEQ, Rel(ev_wait));
    a.i(CMP, Imm(EV_REL));
    a.i(BCC, Rel(ev_note));
    a.i(BEQ, Rel(ev_rel));
    a.i(CMP, Imm(EV_INST));
    a.i(BEQ, Rel(ev_inst));
    a.i(CMP, Imm(EV_VOL));
    a.i(BEQ, Rel(ev_vol));
    a.i(CMP, Imm(EV_HOLD));
    a.i(BEQ, Rel(ev_hold));
    let ev_loop = l(a);
    a.name(ev_loop, "ev_loop");
    a.i(CMP, Imm(EV_LOOP));
    a.i(BEQ, Rel(ev_loop));
    // EV_END: stay on it, every frame.
    a.i(DEY, Imp);
    a.i(JMP, Abs(save.into()));
    a.bind(ev_inst);
    a.i(LDA, IzY(PTR));
    a.i(STA, ly.x(F_IPL)); // a note follows in this read
    a.i(INY, Imp);
    a.i(LDA, IzY(PTR));
    a.i(STA, ly.x(F_IPH));
    a.i(INY, Imp);
    a.i(JMP, Abs(rloop.into()));
    a.bind(ev_loop);
    a.i(LDA, IzY(PTR));
    a.i(PHA, Imp);
    a.i(INY, Imp);
    a.i(LDA, IzY(PTR));
    a.i(STA, Zp(PTR + 1));
    a.i(STA, ly.x(F_SPH)); // (save_ptr keeps it)
    a.i(PLA, Imp);
    a.i(STA, Zp(PTR));
    a.i(LDY, Imm(0));
    a.i(JMP, Abs(rloop.into()));
    a.bind(ev_vol);
    a.i(LDA, IzY(PTR));
    a.i(INY, Imp);
    a.i(STA, ly.x(F_VOL));
    a.i(JMP, Abs(rloop.into()));
    a.bind(ev_wait);
    a.i(LDA, IzY(PTR));
    a.i(INY, Imp);
    a.i(SEC, Imp);
    a.i(SBC, Imm(1));
    a.i(STA, ly.x(F_WAIT));
    a.i(JMP, Abs(save.into()));
    a.bind(ev_hold);
    a.i(LDA, Imm(1));
    a.i(STA, ly.x(F_WANT));
    a.i(JMP, Abs(save.into()));
    a.bind(ev_rel);
    a.i(LDA, Imm(0));
    a.i(STA, ly.x(F_WANT));
    a.i(JMP, Abs(save.into()));
    // The stream pointer moves on by Y; then the note-on, or the update.
    // (F_SPH is PTR's high byte already: only a carry moves it.)
    let save_ptr = |a: &mut Asm| {
        let same = a.label();
        a.i(TYA, Imp);
        a.i(CLC, Imp);
        a.i(ADC, Zp(PTR));
        a.i(STA, ly.x(F_SPL));
        a.i(BCC, Rel(same));
        a.i(INC, ly.x(F_SPH));
        a.bind(same);
    };
    a.bind(ev_note);
    a.i(STA, ly.x(F_PITCH));
    save_ptr(a);
    a.i(JMP, Abs(note_on.into()));
    a.bind(save);
    save_ptr(a);
    a.i(JMP, Abs(update.into()));

    // ---- No note-on this frame: hold, release tail, or nothing.
    a.bind(update);
    let u1 = l(a);
    a.i(LDA, ly.x(F_ON));
    a.i(BNE, Rel(u1));
    a.i(RTS, Imp);
    a.bind(u1);
    load_ip(a, ly);
    a.i(LDA, Imm(0));
    a.i(STA, Zp(DIRTY));
    let (releasing, maybe) = (l(a), l(a));
    a.i(LDA, ly.x(F_WANT));
    a.i(BEQ, Rel(releasing));
    a.i(JSR, Abs(advance.into()));
    a.i(JMP, Abs(maybe.into()));
    a.bind(releasing);
    let (to_off, r_adv, r_chk) = (l(a), l(a), l(a));
    a.i(CPX, Imm(4)); // the DMC has no tail
    a.i(BEQ, Rel(to_off));
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_RELEASE));
    a.i(BEQ, Rel(to_off));
    a.i(LDA, ly.x(F_REL));
    a.i(BNE, Rel(r_adv));
    a.i(JSR, Abs(release.into()));
    a.i(JMP, Abs(r_chk.into()));
    a.bind(r_adv);
    a.i(JSR, Abs(advance.into()));
    a.bind(r_chk);
    a.i(JSR, Abs(done.into()));
    a.i(BCS, Rel(to_off));
    // No macro moved: the same values as last frame, so the driver writes
    // nothing either (its registers already hold them).
    a.bind(maybe);
    let ap = l(a);
    a.i(LDA, Zp(DIRTY));
    a.i(BNE, Rel(ap));
    a.i(RTS, Imp);
    a.bind(ap);
    a.i(JMP, Abs(apply.into()));
    a.bind(to_off);
    a.i(JMP, Abs(note_off.into()));

    // ---- Note-on: the macros restart, the shadows are forgotten.
    a.bind(note_on);
    a.i(LDA, Imm(1));
    a.i(STA, ly.x(F_ON));
    a.i(STA, ly.x(F_WANT));
    clear_lane(a, ly);
    load_ip(a, ly);
    // The pitch macro's first step is entered at the note-on.
    let (on_np, on_pos) = (l(a), l(a));
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_PITCH));
    a.i(BEQ, Rel(on_np));
    a.i(LDY, Imm(I_PSEQ));
    a.i(LDA, IzY(IP));
    a.i(CLC, Imp);
    a.i(ADC, Imm(S_DATA));
    a.i(TAY, Imp);
    a.i(LDA, IzY(IP));
    a.i(STA, ly.x(F_ACL));
    a.i(BPL, Rel(on_pos));
    a.i(LDA, Imm(0xFF));
    a.i(STA, ly.x(F_ACH));
    a.bind(on_pos);
    a.bind(on_np);
    // An envelope: its address, by the note.
    let on_ne = l(a);
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_ENV));
    a.i(BEQ, Rel(on_ne));
    a.i(LDY, Imm(I_ETAB));
    a.i(LDA, IzY(IP));
    a.i(STA, Zp(T0));
    a.i(INY, Imp);
    a.i(LDA, IzY(IP));
    a.i(STA, Zp(T1));
    a.i(LDA, ly.x(F_PITCH));
    a.i(ASL, Imp);
    a.i(TAY, Imp);
    a.i(LDA, IzY(T0));
    a.i(STA, ly.x(F_ACL));
    a.i(INY, Imp);
    a.i(LDA, IzY(T0));
    a.i(STA, ly.x(F_ACH));
    a.bind(on_ne);
    a.i(LDA, Imm(D_CTL | D_PER));
    a.i(STA, Zp(DIRTY));
    a.i(JMP, Abs(apply.into()));

    // ---- Macros one frame on (MacroState::advance). DIRTY: a position moved.
    a.bind(advance);
    let (adv_arp, adv_noarp, adv_d, adv_end) = (l(a), l(a), l(a), l(a));
    let adv_hold = l(a);
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_VOL | I_ARP | I_DUTY | I_VIB | I_PITCH | I_ENV));
    a.far(BEQ, adv_end);
    a.i(STA, Zp(T1));
    a.i(LDY, Imm(1));
    a.i(LDA, IzY(IP));
    a.i(CMP, Imm(2));
    a.i(BCS, Rel(adv_hold));
    // Every sequence frozen and no vibrato: nothing can move (the
    // arpeggio's hold count matters only with an arpeggio, whose speed
    // is then the instrument's; else the compiler writes 1).
    a.i(LDA, ly.x(F_FRZ));
    a.i(AND, Imm(I_VOL | I_ARP | I_DUTY | I_VIB | I_PITCH | I_ENV));
    a.i(CMP, Zp(T1));
    a.far(BEQ, adv_end);
    a.i(JMP, Abs(adv_arp.into()));
    a.bind(adv_hold);
    a.i(STA, Zp(T0));
    a.i(INC, ly.x(F_HOLD));
    a.i(LDA, ly.x(F_HOLD));
    a.i(CMP, Zp(T0));
    a.far(BCC, adv_noarp);
    a.i(LDA, Imm(0));
    a.i(STA, ly.x(F_HOLD));
    a.bind(adv_arp);
    step_inline(a, ly, 3, F_PA, D_PER, Z_ARP, adv_noarp);
    a.bind(adv_noarp);
    step_inline(a, ly, 2, F_PV, D_CTL, Z_VOL, adv_d);
    a.bind(adv_d);
    let adv_v = l(a);
    step_inline(a, ly, 4, F_PD, D_CTL, Z_DUTY, adv_v);
    a.bind(adv_v);
    // The vibrato's phase (× 2): MacroState::frames, looped once the fade is in.
    let (vb_st, adv_p, adv_env) = (l(a), l(a), l(a));
    a.i(LDA, Zp(T1)); // the instrument's flags (above)
    a.i(AND, Imm(I_VIB | I_PITCH | I_ENV));
    a.far(BEQ, adv_end);
    a.i(CMP, Imm(I_ENV));
    a.far(BEQ, adv_env);
    a.i(AND, Imm(I_VIB));
    a.i(BEQ, Rel(adv_p));
    a.i(LDA, ly.x(F_PB));
    a.i(CLC, Imp);
    a.i(ADC, Imm(2));
    a.i(LDY, Imm(I_VIB_PHASES));
    a.i(CMP, IzY(IP));
    a.i(BCC, Rel(vb_st));
    a.i(LDY, Imm(I_VIB_LOOP));
    a.i(LDA, IzY(IP));
    a.bind(vb_st);
    a.i(STA, ly.x(F_PB));
    // The same periods as the phase before: the period can't change.
    a.i(LSR, Imp);
    a.i(CLC, Imp);
    a.i(LDY, Imm(I_VIB_SAME));
    a.i(ADC, IzY(IP));
    a.i(TAY, Imp);
    a.i(LDA, IzY(IP));
    a.far(BNE, adv_end); // an instrument with vibrato has no pitch macro
    a.i(LDA, Imm(D_PER));
    a.i(ORA, Zp(DIRTY));
    a.i(STA, Zp(DIRTY));
    a.far(BNE, adv_end);
    // The pitch macro (MacroState::enter_pitch): its step, then its value
    // added to the sum, clamped to ±1,536 (±96 semitones). A step that
    // can't move with a value of 0 freezes it whole.
    a.bind(adv_p);
    let (p_go, p_val, p_neg, p_sum, p_lo, p_hi, p_set, p_zero) = (l(a), l(a), l(a), l(a), l(a), l(a), l(a), l(a));
    a.i(LDA, ly.x(F_FRZ));
    a.i(AND, Imm(Z_PITCH));
    a.i(BEQ, Rel(p_go));
    a.i(JMP, Abs(adv_end.into()));
    a.bind(p_go);
    step_inline(a, ly, I_PSEQ, F_PP, 0, Z_PPOS, p_val);
    a.bind(p_val);
    a.i(LDY, Imm(I_PSEQ));
    a.i(LDA, IzY(IP));
    a.i(CLC, Imp);
    a.i(ADC, Imm(S_DATA));
    a.i(ADC, ly.x(F_PP));
    a.i(TAY, Imp);
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(p_zero));
    // T0/T1 = the sum + the value (sign-extended).
    a.i(LDY, Imm(0));
    a.i(CMP, Imm(0x80));
    a.i(BCC, Rel(p_neg));
    a.i(DEY, Imp);
    a.bind(p_neg);
    a.i(CLC, Imp);
    a.i(ADC, ly.x(F_ACL));
    a.i(STA, Zp(T0));
    a.i(TYA, Imp);
    a.i(ADC, ly.x(F_ACH));
    a.i(STA, Zp(T1));
    // Above 1,536 ($0601..$0680): 1,536. Below -1,536 ($F980..$F9FF): -1,536.
    a.i(CMP, Imm(0x06));
    a.i(BNE, Rel(p_lo));
    a.i(LDA, Zp(T0));
    a.i(BEQ, Rel(p_sum));
    a.i(LDA, Imm(0));
    a.i(STA, Zp(T0));
    a.i(BEQ, Rel(p_sum));
    a.bind(p_lo);
    a.i(CMP, Imm(0xF9));
    a.i(BNE, Rel(p_sum));
    a.i(LDA, Imm(0xFA));
    a.i(STA, Zp(T1));
    a.i(LDA, Imm(0));
    a.i(STA, Zp(T0));
    a.bind(p_sum);
    // Moved: the period may change.
    a.i(LDA, Zp(T0));
    a.i(CMP, ly.x(F_ACL));
    a.i(BNE, Rel(p_set));
    a.i(LDA, Zp(T1));
    a.i(CMP, ly.x(F_ACH));
    a.i(BEQ, Rel(adv_end));
    a.bind(p_set);
    a.i(LDA, Zp(T0));
    a.i(STA, ly.x(F_ACL));
    a.i(LDA, Zp(T1));
    a.i(STA, ly.x(F_ACH));
    a.i(LDA, Imm(D_PER));
    a.i(ORA, Zp(DIRTY));
    a.i(STA, Zp(DIRTY));
    a.i(BNE, Rel(adv_end));
    a.bind(p_zero);
    a.i(LDA, ly.x(F_FRZ));
    a.i(AND, Imm(Z_PPOS));
    a.i(BEQ, Rel(p_hi));
    a.i(ORA, Imm(Z_PITCH));
    a.i(ORA, ly.x(F_FRZ));
    a.i(STA, ly.x(F_FRZ));
    a.bind(p_hi);
    a.bind(adv_end);
    a.i(RTS, Imp);
    // An envelope: the next frame's period.
    // The next entry (a loop marker is followed where it is read).
    a.bind(adv_env);
    let env_c = l(a);
    a.i(LDA, ly.x(F_ACL));
    a.i(CLC, Imp);
    a.i(ADC, Imm(2));
    a.i(STA, ly.x(F_ACL));
    a.i(BCC, Rel(env_c));
    a.i(INC, ly.x(F_ACH));
    a.bind(env_c);
    a.i(LDA, Imm(D_PER));
    a.i(ORA, Zp(DIRTY));
    a.i(STA, Zp(DIRTY));
    a.i(RTS, Imp);

    // ---- MacroState::release.
    a.bind(release);
    let (rl_a, rl_d, rl_p, rl_end) = (l(a), l(a), l(a), l(a));
    a.i(LDA, Imm(2));
    a.i(STA, ly.x(F_REL));
    a.i(LDA, Imm(0)); // released: every sequence may move again
    a.i(STA, ly.x(F_FRZ));
    seq_call(a, ly, 2, F_PV, relpos, rl_a, D_CTL);
    a.bind(rl_a);
    seq_call(a, ly, 3, F_PA, relpos, rl_d, D_PER);
    a.bind(rl_d);
    seq_call(a, ly, 4, F_PD, relpos, rl_p, D_CTL);
    a.bind(rl_p);
    seq_call(a, ly, I_PSEQ, F_PP, relpos, rl_end, D_PER);
    a.bind(rl_end);
    a.i(RTS, Imp);
    // Seq::release_pos: Y = offset, T1 = pos; returns A.
    a.bind(relpos);
    let rp_keep = l(a);
    for _ in 0..S_RELPOS {
        a.i(INY, Imp);
    }
    a.i(LDA, IzY(IP));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(rp_keep));
    a.i(RTS, Imp);
    a.bind(rp_keep);
    a.i(LDA, Zp(T1));
    a.i(RTS, Imp);

    // ---- The release tail is over (the volume macro's `finished`): C set.
    a.bind(done);
    let dn_no = l(a);
    a.i(LDY, Imm(2));
    a.i(LDA, IzY(IP));
    a.i(TAY, Imp);
    for _ in 0..S_LAST {
        a.i(INY, Imp);
    }
    a.i(LDA, ly.x(F_PV));
    a.i(CMP, IzY(IP)); // S_LAST
    a.i(BCC, Rel(dn_no));
    for _ in S_LAST..S_CAN_END {
        a.i(INY, Imp);
    }
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(dn_no));
    a.i(SEC, Imp);
    a.i(RTS, Imp);
    a.bind(dn_no);
    a.i(CLC, Imp);
    a.i(RTS, Imp);

    // ---- This frame's registers for the lane (Driver::apply).
    // The macro values are read where they are used (MacroState::frame).
    a.bind(apply);
    let (ap_pulse, ap_tri, ap_noise, ap_dmc) = (l(a), l(a), l(a), l(a));
    a.i(CPX, Imm(2));
    a.far(BCC, ap_pulse);
    a.far(BEQ, ap_tri);
    a.i(CPX, Imm(3));
    a.far(BEQ, ap_noise);
    let ap_v6 = l(a);
    if vrc6 {
        a.i(CPX, Imm(4));
        a.far(BEQ, ap_dmc);
        a.i(JMP, Abs(ap_v6.into()));
    } else {
        a.i(JMP, Abs(ap_dmc.into()));
    }

    // Pulse 1 and 2.
    a.bind(ap_pulse);
    let (pp_have, pp_wc, pp_sw, pp_per, pp_end) = (l(a), l(a), l(a), l(a), l(a));
    lookup(a, ly, Tab { lo: PPL, hi: PPH, base: ha(h.pt_pulse_first), copy: None }, speriod, pp_have);
    a.bind(pp_have);
    // The control byte and sweep, unless nothing they depend on moved.
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(V_CTL | V_SWP | V_STALE));
    a.i(CMP, Imm(V_CTL | V_SWP));
    a.i(BNE, Rel(pp_wc));
    a.i(LDA, Zp(DIRTY));
    a.i(AND, Imm(D_CTL));
    a.far(BEQ, pp_per);
    a.bind(pp_wc);
    frame_value(a, ly, 2, F_PV, FVOL, Imm(15));
    frame_value(a, ly, 4, F_PD, FDUTY, hx(h.duty));
    a.i(JSR, Abs(volbits.into()));
    a.i(ORA, ab(FDUTY));
    a.i(STA, Zp(T0));
    let pp_w = l(a);
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(V_CTL));
    a.i(BEQ, Rel(pp_w));
    a.i(LDA, ly.x(F_CTL));
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(pp_sw));
    a.bind(pp_w);
    a.i(LDA, Zp(T0));
    a.i(STA, ly.x(F_CTL));
    a.i(LDA, Imm(V_CTL | W_CTL));
    a.i(JSR, Abs(wmark.into()));
    // The sweep is the lane's constant: written once after the note-on.
    a.bind(pp_sw);
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(V_SWP));
    a.i(BNE, Rel(pp_end));
    a.i(LDA, Imm(V_SWP | W_SWP));
    a.i(JSR, Abs(wmark.into()));
    a.bind(pp_end);
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(!V_STALE));
    a.i(STA, ly.x(F_VALID));
    a.bind(pp_per);
    a.i(BIT, Zp(DIRTY));
    let pp_w2 = l(a);
    a.i(BPL, Rel(pp_w2));
    a.i(RTS, Imp); // the period written already
    a.bind(pp_w2);
    a.i(JMP, Abs(wperiod.into()));

    // Triangle.
    a.bind(ap_tri);
    let (t1, t_mute, t_c, t_w, t_per) = (l(a), l(a), l(a), l(a), l(a));
    lookup(a, ly, Tab { lo: PTL, hi: PTH, base: ha(h.pt_tri_first), copy: None }, speriod, t1);
    a.bind(t1);
    vol_value(a, ly, vrc6, fvol);
    a.i(LDA, ab(FVOL));
    a.i(BEQ, Rel(t_mute));
    a.i(LDA, Imm(0xFF));
    a.i(JMP, Abs(t_c.into()));
    a.bind(t_mute);
    a.i(LDA, Imm(0x80));
    a.bind(t_c);
    a.i(STA, Zp(T0));
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(V_CTL));
    a.i(BEQ, Rel(t_w));
    a.i(LDA, ly.x(F_CTL));
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(t_per));
    a.i(CMP, Imm(0x80));
    a.i(BNE, Rel(t_w));
    // Unmuted: the linear counter reloads only after a $400B write.
    a.i(LDA, Imm(0xFF));
    a.i(STA, ly.x(F_PHI));
    a.i(LDA, Imm(D_CTL | D_PER));
    a.i(STA, Zp(DIRTY));
    a.bind(t_w);
    a.i(LDA, Zp(T0));
    a.i(STA, ly.x(F_CTL));
    a.i(LDA, Imm(V_CTL | W_CTL));
    a.i(JSR, Abs(wmark.into()));
    a.bind(t_per);
    a.i(BIT, Zp(DIRTY));
    let t_w2 = l(a);
    a.i(BPL, Rel(t_w2));
    a.i(RTS, Imp);
    a.bind(t_w2);
    a.i(JMP, Abs(wperiod.into()));

    // Noise.
    a.bind(ap_noise);
    // A note-on frame: no shadow yet (the control byte is always written).
    a.i(LDA, ly.x(F_VALID));
    a.i(EOR, Imm(V_CTL));
    a.i(AND, Imm(V_CTL));
    a.i(STA, Zp(T2));
    vol_value(a, ly, vrc6, fvol);
    frame_value(a, ly, 3, F_PA, FARP, Imm(0));
    frame_value(a, ly, 4, F_PD, FDUTY, hx(h.duty));
    let (n_wc, n_per, n_p1, n_p2, n_ws, n_len, n_end) = (l(a), l(a), l(a), l(a), l(a), l(a), l(a));
    a.i(JSR, Abs(volbits.into()));
    a.i(STA, Zp(T0));
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(1));
    a.i(BEQ, Rel(n_wc));
    a.i(LDA, ly.x(F_CTL));
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(n_per));
    a.bind(n_wc);
    a.i(LDA, Zp(T0));
    a.i(STA, ly.x(F_CTL));
    a.i(LDA, Imm(V_CTL | W_CTL));
    a.i(JSR, Abs(wmark.into()));
    a.bind(n_per);
    // Period index: the note's minus the arpeggio, clamped to 0..=15.
    a.i(LDA, ly.x(F_PITCH));
    a.i(SEC, Imp);
    a.i(SBC, ab(FARP));
    a.i(BPL, Rel(n_p1));
    a.i(LDA, Imm(0));
    a.bind(n_p1);
    a.i(CMP, Imm(16));
    a.i(BCC, Rel(n_p2));
    a.i(LDA, Imm(15));
    a.bind(n_p2);
    a.i(ORA, ab(FDUTY)); // the mode bit
    a.i(STA, Zp(T0));
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(2));
    a.i(BEQ, Rel(n_ws));
    a.i(LDA, ly.x(F_PLO)); // $400E's shadow (the flush's period-low slot)
    a.i(CMP, Zp(T0));
    a.i(BEQ, Rel(n_len));
    a.bind(n_ws);
    a.i(LDA, Zp(T0));
    a.i(STA, ly.x(F_PLO));
    a.i(LDA, Imm(V_SWP | W_LO));
    a.i(JSR, Abs(wmark.into()));
    a.bind(n_len);
    a.i(LDA, Zp(T2));
    a.i(BEQ, Rel(n_end));
    a.i(LDA, Imm(0)); // $400F = $08: the high slot's F_PHI | 8
    a.i(STA, ly.x(F_PHI));
    a.i(LDA, Imm(W_HI));
    a.i(JSR, Abs(wmark.into()));
    a.bind(n_end);
    a.i(RTS, Imp);

    // DMC: everything at the note-on; nothing while it plays.
    a.bind(ap_dmc);
    let d_end = l(a);
    a.i(LDA, ly.x(F_VALID)); // set at the note-on's frame
    a.i(BNE, Rel(d_end));
    // $4010-$4013 and $4015 twice, at the flush (from the sample's index).
    a.i(LDA, Imm(V_CTL | W_CTL)); // (F_VALID is 0 here)
    a.i(JSR, Abs(wmark.into()));
    a.bind(d_end);
    a.i(RTS, Imp);

    // ---- VRC6 (Driver::apply's VRC6 arms): Pulse 1 and 2 (X = 5, 6) and
    // the saw (X = 7). Like the 2A03 pulse without a sweep; the registers
    // at the flush, the period's high byte with the enable bit.
    if vrc6 {
        a.bind(ap_v6);
        let (v_have, v_wc, v_saw, v_cmp, v_w, v_end, v_per) = (l(a), l(a), l(a), l(a), l(a), l(a), l(a));
        let pv_tab = l(a);
        a.i(CPX, Imm(7));
        a.far(BNE, pv_tab);
        let t = h.pt_saw;
        lookup(a, ly, Tab { lo: PTR, hi: T0, base: ha(t + 4), copy: Some([ha(t), ha(t + 1), ha(t + 2), ha(t + 3)]) }, speriod, v_have);
        a.bind(pv_tab);
        let t = h.pt_v6;
        lookup(a, ly, Tab { lo: PTR, hi: T0, base: ha(t + 4), copy: Some([ha(t), ha(t + 1), ha(t + 2), ha(t + 3)]) }, speriod, v_have);
        a.bind(v_have);
        // The control byte, unless nothing it depends on moved.
        a.i(LDA, ly.x(F_VALID));
        a.i(AND, Imm(V_CTL | V_STALE));
        a.i(CMP, Imm(V_CTL));
        a.i(BNE, Rel(v_wc));
        a.i(LDA, Zp(DIRTY));
        a.i(AND, Imm(D_CTL));
        a.far(BEQ, v_per);
        a.bind(v_wc);
        frame_value(a, ly, 2, F_PV, FVOL, Imm(15));
        a.i(CPX, Imm(7));
        a.i(BEQ, Rel(v_saw));
        // Pulse: duty | V (note × macro × channel: volbits in its
        // constant-volume mode, the header's mode byte being $80).
        frame_value(a, ly, 4, F_PD, FDUTY, hx(h.duty));
        a.i(JSR, Abs(volbits.into()));
        a.i(AND, Imm(0x0F));
        a.i(ORA, ab(FDUTY));
        a.i(JMP, Abs(v_cmp.into()));
        // Saw: the rate, from the note's row at the volume macro's value
        // (15 without one: the row's last byte is the note's own rate).
        a.bind(v_saw);
        a.i(LDA, ha(h.sawt));
        a.i(STA, Zp(PTR));
        a.i(LDA, ha(h.sawt + 1));
        a.i(STA, Zp(PTR + 1));
        a.i(LDA, ly.x(F_VOL));
        a.i(CLC, Imp);
        a.i(ADC, ab(FVOL));
        a.i(TAY, Imp);
        a.i(LDA, IzY(PTR));
        a.bind(v_cmp);
        a.i(STA, Zp(T0));
        a.i(LDA, ly.x(F_VALID));
        a.i(AND, Imm(V_CTL));
        a.i(BEQ, Rel(v_w));
        a.i(LDA, ly.x(F_CTL));
        a.i(CMP, Zp(T0));
        a.i(BEQ, Rel(v_end));
        a.bind(v_w);
        a.i(LDA, Zp(T0));
        a.i(STA, ly.x(F_CTL));
        a.i(LDA, Imm(V_CTL | W_CTL));
        a.i(JSR, Abs(wmark.into()));
        a.bind(v_end);
        a.i(LDA, ly.x(F_VALID));
        a.i(AND, Imm(!V_STALE));
        a.i(STA, ly.x(F_VALID));
        a.bind(v_per);
        a.i(BIT, Zp(DIRTY));
        let v_w2 = l(a);
        a.i(BPL, Rel(v_w2));
        a.i(RTS, Imp); // the period written already
        a.bind(v_w2);
        // Driver::write_period: the low byte when it changed; the high
        // byte (with the enable bit) when its bits did.
        let (wp_lo, wp_hi, wp_whi, wp_end) = (l(a), l(a), l(a), l(a));
        a.i(LDA, ly.x(F_PHI));
        a.i(CMP, Imm(0xFF));
        a.i(BEQ, Rel(wp_lo));
        a.i(LDA, ly.x(F_PLO));
        a.i(CMP, ab(NLO));
        a.i(BEQ, Rel(wp_hi));
        a.bind(wp_lo);
        mark(a, ly, W_LO, wrote); // (wmark's, inline: every slide's frame)
        a.bind(wp_hi);
        a.i(LDA, ly.x(F_PHI));
        a.i(CMP, Imm(0xFF));
        a.i(BEQ, Rel(wp_whi));
        a.i(CMP, ab(NHI));
        a.i(BEQ, Rel(wp_end));
        a.bind(wp_whi);
        mark(a, ly, W_HI, wrote); // (the flush adds the enable bit)
        a.bind(wp_end);
        a.i(LDA, ab(NLO));
        a.i(STA, ly.x(F_PLO));
        a.i(LDA, ab(NHI));
        a.i(STA, ly.x(F_PHI));
        a.i(RTS, Imp);
    }

    // ---- FVOL = the volume macro's value (15 without one): shared in the
    // 2A03 build (its code budget), inline in the VRC6 build (its cycles).
    if !vrc6 {
        a.bind(fvol);
        frame_value(a, ly, 2, F_PV, FVOL, Imm(15));
        a.i(RTS, Imp);
    }

    // ---- Envelope bits + volume for pulse and noise (Driver::env_bits).
    a.bind(volbits);
    // F_VOL is the note's volume × 16, or (a hardware decay without a
    // volume macro) the decay speed as is (the compiler decides).
    let (vb_nm, vb_lvl, vb_raw) = (l(a), l(a), l(a));
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_VOL));
    a.i(BEQ, Rel(vb_nm));
    // A volume macro: note × macro, then always × channel.
    a.i(LDA, ly.x(F_VOL));
    a.i(ORA, ab(FVOL));
    a.i(TAY, Imp);
    a.i(LDA, AbsY(stab.into()));
    for _ in 0..4 {
        a.i(ASL, Imp);
    }
    a.i(JMP, Abs(vb_lvl.into()));
    a.bind(vb_nm);
    a.i(LDA, hx(h.mode));
    a.i(BPL, Rel(vb_raw));
    a.i(LDA, ly.x(F_VOL));
    a.bind(vb_lvl);
    a.i(ORA, hx(h.level));
    a.i(TAY, Imp);
    a.i(LDA, AbsY(stab.into()));
    a.i(ORA, Imm(0x30));
    a.i(RTS, Imp);
    // A hardware decay: V is its speed, unscaled.
    a.bind(vb_raw);
    a.i(ORA, ly.x(F_VOL));
    a.i(RTS, Imp);

    // ---- The period under vibrato: the instrument's block, row = the
    // vibrato's phase, column = note + arpeggio. C set: none.
    a.bind(vperiod);
    a.i(LDY, Imm(I_VIB_BLOCK));
    a.i(LDA, IzY(IP));
    a.i(STA, Zp(T0));
    a.i(INY, Imp);
    a.i(LDA, IzY(IP));
    a.i(STA, Zp(T1));
    a.i(LDY, ly.x(F_PB)); // the phase × 2
    a.i(LDA, IzY(T0));
    a.i(STA, Zp(PTR));
    a.i(INY, Imp);
    a.i(LDA, IzY(T0));
    a.i(STA, Zp(PTR + 1));
    a.i(LDY, Imm(I_VIB_BASE));
    a.i(LDA, ly.x(F_PITCH));
    a.i(CLC, Imp);
    a.i(ADC, ab(FARP));
    a.i(SEC, Imp);
    a.i(SBC, IzY(IP));
    a.i(ASL, Imp);
    a.i(TAY, Imp);
    a.i(JMP, Abs(ptail.into()));

    // ---- The period under the pitch macro: the instrument's table at
    // 32 × (note + arpeggio − first) + 2 × sum. C set: none.
    a.bind(pperiod);
    a.i(LDY, Imm(I_PBASE));
    a.i(LDA, ly.x(F_PITCH));
    a.i(CLC, Imp);
    a.i(ADC, ab(FARP));
    a.i(SEC, Imp);
    a.i(SBC, IzY(IP));
    a.i(STA, Zp(T0)); // the column
    a.i(LSR, Imp);
    a.i(LSR, Imp);
    a.i(LSR, Imp);
    a.i(STA, Zp(T1)); // column × 32, high byte
    a.i(LDA, Zp(T0));
    for _ in 0..5 {
        a.i(ASL, Imp);
    }
    a.i(STA, Zp(T0));
    // + 2 × sum.
    a.i(LDA, ly.x(F_ACL));
    a.i(ASL, Imp);
    a.i(STA, Zp(PTR));
    a.i(LDA, ly.x(F_ACH));
    a.i(ROL, Imp);
    a.i(STA, Zp(PTR + 1));
    a.i(LDA, Zp(T0));
    a.i(CLC, Imp);
    a.i(ADC, Zp(PTR));
    a.i(STA, Zp(PTR));
    a.i(LDA, Zp(T1));
    a.i(ADC, Zp(PTR + 1));
    a.i(STA, Zp(PTR + 1));
    // + the table's address (less 2 × the lowest sum).
    a.i(LDY, Imm(I_PTAB));
    a.i(LDA, Zp(PTR));
    a.i(CLC, Imp);
    a.i(ADC, IzY(IP));
    a.i(STA, Zp(PTR));
    a.i(INY, Imp);
    a.i(LDA, Zp(PTR + 1));
    a.i(ADC, IzY(IP));
    a.i(STA, Zp(PTR + 1));
    a.i(LDY, Imm(0));
    a.i(JMP, Abs(ptail.into()));

    // ---- The period from the instrument's own table (A = its flags for
    // vibrato, the pitch macro and the envelope). C set: none.
    a.bind(speriod);
    let (sp_env, sp_vib) = (l(a), l(a));
    a.i(CMP, Imm(I_ENV));
    a.i(BEQ, Rel(sp_env));
    a.i(AND, Imm(I_VIB));
    a.i(BNE, Rel(sp_vib));
    a.i(JMP, Abs(pperiod.into()));
    a.bind(sp_vib);
    a.i(JMP, Abs(vperiod.into()));
    // ---- The period from the note's envelope, at this frame. C set: none.
    a.bind(sp_env);
    let (ep_none, ep_rd, ep_lp) = (l(a), l(a), l(a));
    a.i(LDA, ly.x(F_ACL));
    a.i(STA, Zp(PTR));
    a.i(LDA, ly.x(F_ACH));
    a.i(STA, Zp(PTR + 1));
    a.bind(ep_rd);
    a.i(LDY, Imm(1));
    a.i(LDA, IzY(PTR));
    a.i(CMP, Imm(E_LOOP));
    a.i(BEQ, Rel(ep_lp));
    a.i(DEY, Imp);
    // The period at PTR + Y (all three tables): C set if none.
    a.bind(ptail);
    a.i(LDA, IzY(PTR));
    a.i(STA, ab(NLO));
    a.i(INY, Imp);
    a.i(LDA, IzY(PTR));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(ep_none));
    a.i(STA, ab(NHI));
    a.i(CLC, Imp);
    a.i(RTS, Imp);
    a.bind(ep_none);
    a.i(SEC, Imp);
    a.i(RTS, Imp);
    // A loop marker: on from the entry it names (the lane's pointer too).
    a.bind(ep_lp);
    a.i(INY, Imp);
    a.i(LDA, IzY(PTR)); // its high byte
    a.i(PHA, Imp);
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(PTR));
    a.i(STA, Zp(PTR));
    a.i(STA, ly.x(F_ACL));
    a.i(PLA, Imp);
    a.i(STA, Zp(PTR + 1));
    a.i(STA, ly.x(F_ACH));
    a.i(JMP, Abs(ep_rd.into()));

    // ---- Driver::write_period: Y = 4 × the channel. The low byte when it
    // changed; the high byte only when its bits changed (a click).
    a.bind(wperiod);
    let (wp_lo, wp_hi, wp_whi, wp_end) = (l(a), l(a), l(a), l(a));
    a.i(LDA, ly.x(F_PHI));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(wp_lo));
    a.i(LDA, ly.x(F_PLO));
    a.i(CMP, ab(NLO));
    a.i(BEQ, Rel(wp_hi));
    a.bind(wp_lo);
    a.i(LDA, Imm(W_LO));
    a.i(JSR, Abs(wmark.into()));
    a.bind(wp_hi);
    a.i(LDA, ly.x(F_PHI));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(wp_whi));
    a.i(CMP, ab(NHI));
    a.i(BEQ, Rel(wp_end));
    a.bind(wp_whi);
    a.i(LDA, Imm(W_HI)); // (the flush adds length index 1)
    a.i(JSR, Abs(wmark.into()));
    a.bind(wp_end);
    a.i(LDA, ab(NLO));
    a.i(STA, ly.x(F_PLO));
    a.i(LDA, ab(NHI));
    a.i(STA, ly.x(F_PHI));
    a.i(RTS, Imp);

    // ---- Note-off (Driver::note_off).
    a.bind(note_off);
    // The value goes to the control byte's shadow (no longer valid after the
    // note-off: the next note-on writes it again) and the flush writes it;
    // the DMC's ($4015 = $0F) and the saw's ($B002 = 0) are constants.
    let (no_p0, no1, no2, no3, no_ctl, no_mark) = (l(a), l(a), l(a), l(a), l(a), l(a));
    a.i(CPX, Imm(2));
    a.i(BCS, Rel(no1));
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(1));
    a.i(BEQ, Rel(no_p0));
    a.i(LDA, ly.x(F_CTL));
    a.i(AND, Imm(0xC0)); // keep the duty
    a.bind(no_p0);
    a.i(ORA, Imm(0x30));
    a.i(BNE, Rel(no_ctl)); // (non-zero)
    a.bind(no1);
    a.i(BNE, Rel(no2));
    a.i(LDA, Imm(0x80));
    a.i(BNE, Rel(no_ctl)); // (non-zero)
    a.bind(no2);
    a.i(CPX, Imm(3));
    a.i(BNE, Rel(no3));
    a.i(LDA, Imm(0x30));
    a.i(BNE, Rel(no_ctl)); // (non-zero)
    a.bind(no3);
    if vrc6 {
        let (no_dmc, no_saw) = (l(a), l(a));
        a.i(CPX, Imm(4));
        a.i(BEQ, Rel(no_dmc));
        a.i(CPX, Imm(7));
        a.i(BEQ, Rel(no_saw));
        // VRC6 pulse: the control byte with V = 0, keeping the duty.
        let no_v0 = l(a);
        a.i(LDA, ly.x(F_VALID));
        a.i(AND, Imm(V_CTL));
        a.i(BEQ, Rel(no_v0));
        a.i(LDA, ly.x(F_CTL));
        a.i(AND, Imm(0xF0));
        a.bind(no_v0);
        a.i(JMP, Abs(no_ctl.into()));
        // Saw: E cleared, the accumulator held at 0 ($B002 = 0).
        a.bind(no_saw);
        a.i(LDA, Imm(W_SWP));
        a.i(BNE, Rel(no_mark));
        a.bind(no_dmc);
    }
    // DMC: a one-shot sample finishes on its own; a looping one is stopped
    // ($4015 = $0F).
    a.i(LDA, hx(h.duty));
    a.i(BEQ, Rel(no_mark));
    a.i(LDA, Imm(W_SWP));
    a.i(BNE, Rel(no_mark));
    a.bind(no_ctl);
    a.i(STA, ly.x(F_CTL));
    a.i(LDA, Imm(W_CTL));
    a.bind(no_mark);
    a.i(PHA, Imp);
    a.i(LDA, Imm(0));
    a.i(STA, ly.x(F_ON));
    a.i(STA, ly.x(F_WANT));
    // The lane's macro state and shadows forgotten.
    clear_lane(a, ly);
    a.i(PLA, Imp); // what to write (clear_lane left F_VALID 0)
    a.i(BNE, Rel(wmark));
    a.i(RTS, Imp);

    // ---- A register written (A: its `W_*` bit, with any `V_*`): the lane's
    // mark, for the flush.
    a.bind(wmark);
    a.i(ORA, ly.x(F_VALID));
    a.i(STA, ly.x(F_VALID));
    a.i(STA, ab(wrote)); // non-zero
    a.i(RTS, Imp);

    // ---- scale_volume(a, b) at a × 16 + b.
    a.bind(stab);
    for x in 0..=255u8 {
        a.byte(crate::instrument::scale_volume(x >> 4, x & 15));
    }
    // The 2A03 channels' first registers ($4000 + this), and the VRC6
    // channels' register pages (the flush).
    a.bind(times4);
    a.bytes(&[0, 4, 8, 12]);
    a.bind(v6hi);
    if vrc6 {
        a.bytes(&[0x90, 0xA0, 0xB0]);
    }

    a.bind(song);
    a.bind(hdr);
    let song_addr = a.addr_of(song);
    let play_addr = play;
    // The routines by name, for a profile and the listing.
    let mut marks = [("", 0u16); MAX_MARKS];
    let mut n_marks = 0;
    // The routines by name: the listing's text, the source's label.
    let named = [
        ("lane: events", "lane", lane),
        ("lane: read", "lane_read", read),
        ("update", "update", update),
        ("note_on", "note_on", note_on),
        ("advance", "advance", advance),
        ("advance: arpeggio", "adv_arpeggio", adv_arp),
        ("advance: volume", "adv_volume", adv_noarp),
        ("advance: duty", "adv_duty", adv_d),
        ("advance: vibrato", "adv_vibrato", adv_v),
        ("advance: pitch", "adv_pitch", adv_p),
        ("advance: envelope", "adv_envelope", adv_env),
        ("release", "release", release),
        ("relpos", "relpos", relpos),
        ("done", "tail_done", done),
        ("apply", "apply", apply),
        ("apply: pulse", "apply_pulse", ap_pulse),
        ("apply: triangle", "apply_triangle", ap_tri),
        ("apply: noise", "apply_noise", ap_noise),
        ("apply: dmc", "apply_dmc", ap_dmc),
        ("volbits", "volbits", volbits),
        ("vperiod", "vperiod", vperiod),
        ("pperiod", "pperiod", pperiod),
        ("speriod", "speriod", speriod),
        ("eperiod", "eperiod", sp_env),
        ("wperiod", "wperiod", wperiod),
        ("note_off", "note_off", note_off),
        ("wmark", "wmark", wmark),
        ("scale table", "scale_table", stab),
    ];
    for (name, ident, l) in named {
        marks[n_marks] = (name, a.addr_of(l));
        n_marks += 1;
        a.name(l, ident);
    }
    for (l, ident) in [(init_l, "cw_init"), (play_l, "cw_play"), (compute, "play_compute"), (times4, "times4"), (v6hi, "vrc6_page"), (song, "cw_song"), (ap_v6, "apply_vrc6"), (fvol, "frame_volume")] {
        a.name(l, ident);
    }
    for (name, at) in [("INIT", init), ("PLAY: flush", play), ("PLAY: compute", a.addr_of(compute))] {
        marks[n_marks] = (name, at);
        n_marks += 1;
    }
    if vrc6 {
        marks[n_marks] = ("apply: vrc6", a.addr_of(ap_v6));
        n_marks += 1;
    }
    marks[..n_marks].sort_unstable_by_key(|m| m.1);
    let code = a.finish();
    let mut bytes = [0u8; super::asm::MAX_BYTES];
    bytes[..code.len()].copy_from_slice(code);
    let engine = Engine { bytes, len: code.len(), init, play: play_addr, song: song_addr, vrc6, head: h, marks, n_marks };
    Program { asm: asm_owned, song, hdr, engine }
}

/// One instruction's text (no allocation).
#[derive(Default)]
struct Text {
    buf: [u8; 24],
    len: usize,
}

impl Text {
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or("?")
    }
}

impl core::fmt::Write for Text {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        let end = self.len + b.len();
        if end > self.buf.len() {
            return Err(core::fmt::Error);
        }
        self.buf[self.len..end].copy_from_slice(b);
        self.len = end;
        Ok(())
    }
}

/// `wmark`, inline: the lane's mark `w`.
fn mark(a: &mut Asm, ly: Ly, w: u8, wrote: u16) {
    a.i(LDA, Imm(w));
    a.i(ORA, ly.x(F_VALID));
    a.i(STA, ly.x(F_VALID));
    a.i(STA, ab(wrote));
}

/// PLAY's flush: the registers the last frame marked (`W_*` in
/// `F_VALID`), each lane in order, its marks cleared; nothing if none
/// (`wrote`). Then on to `compute`. `at`: the song, its PLAY part (`hdr`), the flush's two tables
/// (`times4`, `v6hi`) and `compute`.
fn flush(a: &mut Asm, ly: Ly, h: &Header, vrc6: bool, wrote: u16, at: [Label; 5]) {
    let [song, hdr, times4, v6hi, compute] = at;
    let hx = |off: u16| AbsX(Addr::L(hdr, off));
    let sy = |off: u16| AbsY(Addr::L(song, off));
    a.i(LDA, ab(wrote));
    a.far(BEQ, compute);
    a.i(LDX, Imm(0));
    a.i(STX, ab(wrote));
    // A lane's marks into T0's high bits (shifted out from the control
    // byte's), cleared.
    let take = |a: &mut Asm, next: Label| {
        a.i(LDA, ly.x(F_VALID));
        a.i(CMP, Imm(W_HI)); // the lowest mark
        a.i(BCC, Rel(next));
        a.i(STA, Zp(T0));
        a.i(AND, Imm(!W_ALL));
        a.i(STA, ly.x(F_VALID));
    };
    // The 2A03's pulses, triangle and noise (X = 0-3): $4000 + 4X on.
    let (apu, apu_n, a1, a2, a3) = (a.label(), a.label(), a.label(), a.label(), a.label());
    a.name(apu, "flush_apu");
    a.name(apu_n, "flush_apu_next");
    a.bind(apu);
    take(a, apu_n);
    a.i(LDY, AbsX(Addr::L(times4, 0)));
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(a1));
    a.i(LDA, ly.x(F_CTL));
    a.i(STA, aby(0x4000));
    a.bind(a1);
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(a2));
    a.i(LDA, hx(h.sweep));
    a.i(STA, aby(0x4001));
    a.bind(a2);
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(a3));
    a.i(LDA, ly.x(F_PLO));
    a.i(STA, aby(0x4002));
    a.bind(a3);
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(apu_n));
    a.i(LDA, ly.x(F_PHI));
    a.i(ORA, Imm(0x08)); // length index 1 (noise: $400F = $08)
    a.i(STA, aby(0x4003));
    a.bind(apu_n);
    a.i(INX, Imp);
    a.i(CPX, Imm(4));
    a.i(BNE, Rel(apu));
    // The DMC (X = 4): a note-on's six writes, or a looping sample stopped.
    let (dmc_n, d_all, d_4015) = (a.label(), a.label(), a.label());
    a.name(d_all, "flush_dmc_note_on");
    a.name(d_4015, "flush_dmc_restart");
    a.name(dmc_n, "flush_dmc_done");
    take(a, dmc_n);
    a.i(ASL, Zp(T0));
    a.i(BCS, Rel(d_all));
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(dmc_n));
    a.i(BCS, Rel(d_4015)); // the stop alone (C set)
    a.bind(d_all);
    a.i(LDA, ly.x(F_PITCH)); // the sample's index
    a.i(STA, Zp(T1));
    a.i(ASL, Imp);
    a.i(ADC, Zp(T1));
    a.i(TAY, Imp);
    a.i(LDA, sy(h.samp));
    a.i(STA, ab(0x4010));
    a.i(LDA, Imm(crate::samples::START_LEVEL));
    a.i(STA, ab(0x4011));
    a.i(LDA, sy(h.samp + 1));
    a.i(STA, ab(0x4012));
    a.i(LDA, sy(h.samp + 2));
    a.i(STA, ab(0x4013));
    // Clear D first so setting it restarts even mid-sample (C clear here:
    // the ADC above).
    a.bind(d_4015);
    a.i(LDA, Imm(0x0F));
    a.i(STA, ab(0x4015));
    a.i(BCS, Rel(dmc_n));
    a.i(LDA, Imm(0x1F));
    a.i(STA, ab(0x4015));
    a.bind(dmc_n);
    if !vrc6 {
        return;
    }
    // The VRC6's (X = 5-7): $9000, $A000, $B000 (T1, T2: the address; its
    // high byte from `v6hi`).
    let (v6, v6_n, b1, b2, b3) = (a.label(), a.label(), a.label(), a.label(), a.label());
    a.name(v6, "flush_vrc6");
    a.name(v6_n, "flush_vrc6_next");
    a.i(LDA, Imm(0));
    a.i(STA, Zp(T1));
    a.i(INX, Imp);
    a.bind(v6);
    take(a, v6_n);
    a.i(LDA, AbsX(Addr::L(v6hi, 0u16.wrapping_sub(5))));
    a.i(STA, Zp(T2));
    a.i(LDY, Imm(0));
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(b1));
    a.i(LDA, ly.x(F_CTL));
    a.i(STA, IzY(T1));
    a.bind(b1);
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(b2));
    // The saw's note-off: $B002 = 0.
    a.i(LDY, Imm(2));
    a.i(LDA, Imm(0));
    a.i(STA, IzY(T1));
    a.i(BEQ, Rel(v6_n));
    a.bind(b2);
    a.i(INY, Imp);
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(b3));
    a.i(LDA, ly.x(F_PLO));
    a.i(STA, IzY(T1));
    a.bind(b3);
    a.i(INY, Imp);
    a.i(ASL, Zp(T0));
    a.i(BCC, Rel(v6_n));
    a.i(LDA, ly.x(F_PHI));
    a.i(ORA, Imm(0x80)); // the enable bit
    a.i(STA, IzY(T1));
    a.bind(v6_n);
    a.i(INX, Imp);
    a.i(CPX, Imm(8));
    a.i(BNE, Rel(v6));
}

/// A period table: its low and high bytes' addresses in the zero page at
/// `lo` and `hi`, its first note at `base`; with `copy`, the four header
/// bytes to load them from first.
struct Tab {
    lo: u8,
    hi: u8,
    base: Am,
    copy: Option<[Am; 4]>,
}

/// The lane's macro state and shadows forgotten (a note-on, a note-off).
fn clear_lane(a: &mut Asm, ly: Ly) {
    a.i(LDA, Imm(0));
    for fld in [F_REL, F_PV, F_PA, F_PD, F_PB, F_PP, F_HOLD, F_VALID, F_FRZ, F_ACL, F_ACH] {
        a.i(STA, ly.x(fld));
    }
    a.i(LDA, Imm(0xFF));
    a.i(STA, ly.x(F_PHI));
}

/// IP = the lane's instrument.
fn load_ip(a: &mut Asm, ly: Ly) {
    a.i(LDA, ly.x(F_IPL));
    a.i(STA, Zp(IP));
    a.i(LDA, ly.x(F_IPH));
    a.i(STA, Zp(IP + 1));
}

/// NLO, NHI = this frame's period, then on to `found`; with none, the
/// lane returns (nothing is written, the control byte goes stale). When
/// the arpeggio and vibrato didn't move, the period is the one last found
/// (D_SHADOW: already written). Else from the instrument's vibrato block
/// (`vperiod`) or the table at `lo`/`hi` (zero page) starting at `base`.
fn lookup(a: &mut Asm, ly: Ly, tab: Tab, speriod: Label, found: Label) {
    let Tab { lo, hi, base, copy } = tab;
    let (look, none, plain, got) = (a.label(), a.label(), a.label(), a.label());
    a.i(LDA, Zp(DIRTY));
    a.i(AND, Imm(D_PER));
    a.i(BNE, Rel(look));
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(V_NONE));
    a.i(BNE, Rel(none));
    a.i(LDA, ly.x(F_PHI));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(look));
    a.i(STA, ab(NHI));
    a.i(LDA, ly.x(F_PLO));
    a.i(STA, ab(NLO));
    a.i(LDA, Zp(DIRTY));
    a.i(ORA, Imm(D_SHADOW));
    a.i(STA, Zp(DIRTY));
    a.i(JMP, Abs(found.into()));
    a.bind(look);
    frame_value(a, ly, 3, F_PA, FARP, Imm(0));
    let special = a.label();
    a.i(LDY, Imm(0));
    a.i(LDA, IzY(IP));
    a.i(AND, Imm(I_VIB | I_PITCH | I_ENV));
    a.i(BNE, Rel(special));
    a.bind(plain);
    if let Some(src) = copy {
        // The table's addresses from the header into `lo` and `hi`.
        for (k, m) in src.into_iter().enumerate() {
            a.i(LDA, m);
            a.i(STA, Zp(if k < 2 { lo + k as u8 } else { hi + k as u8 - 2 }));
        }
    }
    a.i(LDA, ly.x(F_PITCH));
    a.i(CLC, Imp);
    a.i(ADC, ab(FARP));
    a.i(SEC, Imp);
    a.i(SBC, base);
    a.i(TAY, Imp);
    a.i(LDA, IzY(hi));
    a.i(CMP, Imm(0xFF));
    a.i(BEQ, Rel(none));
    a.i(STA, ab(NHI));
    a.i(LDA, IzY(lo));
    a.i(STA, ab(NLO));
    a.bind(got);
    a.i(LDA, ly.x(F_VALID));
    a.i(AND, Imm(!V_NONE));
    a.i(STA, ly.x(F_VALID));
    a.i(JMP, Abs(found.into()));
    a.bind(none);
    a.i(LDA, ly.x(F_VALID));
    a.i(ORA, Imm(V_NONE | V_STALE));
    a.i(STA, ly.x(F_VALID));
    a.i(RTS, Imp);
    // Vibrato, a pitch macro or an envelope: the instrument's own table.
    a.bind(special);
    a.i(JSR, Abs(speriod.into()));
    a.i(BCS, Rel(none));
    a.i(BCC, Rel(got));
}

/// One step of the sequence whose offset is at IP + `slot` (`Seq::step`),
/// for the lane's `pos` field; if it moved, `bit` goes into DIRTY. Without
/// the sequence, or frozen (`fb` in F_FRZ), on to `skip`. A step that
/// stays where it is will stay until the next release or note-on: frozen.
fn step_inline(a: &mut Asm, ly: Ly, slot: u8, pos: u16, bit: u8, fb: u8, skip: Label) {
    let (jump, store) = (a.label(), a.label());
    a.i(LDA, ly.x(F_FRZ));
    a.i(AND, Imm(fb));
    a.i(BNE, Rel(skip));
    a.i(LDY, Imm(slot));
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(skip));
    a.i(CLC, Imp);
    a.i(ADC, ly.x(F_REL)); // the held or the released pair
    a.i(TAY, Imp);
    a.i(LDA, ly.x(pos));
    a.i(CMP, IzY(IP)); // the stop
    a.i(BCS, Rel(jump));
    a.i(ADC, Imm(1)); // C clear: pos + 1
    a.i(JMP, Abs(store.into()));
    a.bind(jump);
    a.i(INY, Imp);
    a.i(LDA, IzY(IP)); // the jump
    a.i(CMP, ly.x(pos));
    a.i(BNE, Rel(store));
    a.i(LDA, ly.x(F_FRZ));
    a.i(ORA, Imm(fb));
    a.i(STA, ly.x(F_FRZ));
    a.i(JMP, Abs(skip.into()));
    a.bind(store);
    a.i(STA, ly.x(pos));
    a.i(LDA, Imm(bit));
    a.i(ORA, Zp(DIRTY));
    a.i(STA, Zp(DIRTY));
}

/// If the instrument has the sequence whose offset is at IP + `slot`, sets
/// the lane's `pos` field to `routine(offset in Y, pos in T1)` and `bit`
/// in DIRTY if it moved; else skips to `skip`.
fn seq_call(a: &mut Asm, ly: Ly, slot: u8, pos: u16, routine: Label, skip: Label, bit: u8) {
    a.i(LDY, Imm(slot));
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(skip));
    a.i(TAY, Imp);
    a.i(LDA, ly.x(pos));
    a.i(STA, Zp(T1));
    a.i(JSR, Abs(routine.into()));
    a.i(CMP, ly.x(pos));
    a.i(BEQ, Rel(skip));
    a.i(STA, ly.x(pos));
    a.i(LDA, Imm(bit));
    a.i(ORA, Zp(DIRTY));
    a.i(STA, Zp(DIRTY));
}

/// FVOL = the volume macro's value: inline (`inline`), or the shared copy.
fn vol_value(a: &mut Asm, ly: Ly, inline: bool, fvol: Label) {
    if inline {
        frame_value(a, ly, 2, F_PV, FVOL, Imm(15));
    } else {
        a.i(JSR, Abs(fvol.into()));
    }
}

/// `dst` = the sequence's value at the lane's `pos`, or `default` if the
/// instrument has no such sequence (MacroState::frame).
fn frame_value(a: &mut Asm, ly: Ly, slot: u8, pos: u16, dst: u16, default: Am) {
    let (def, set) = (a.label(), a.label());
    a.i(LDY, Imm(slot));
    a.i(LDA, IzY(IP));
    a.i(BEQ, Rel(def));
    a.i(CLC, Imp);
    a.i(ADC, Imm(S_DATA));
    a.i(ADC, ly.x(pos));
    a.i(TAY, Imp);
    a.i(LDA, IzY(IP));
    a.i(JMP, Abs(set.into()));
    a.bind(def);
    a.i(LDA, default);
    a.bind(set);
    a.i(STA, ab(dst));
}
