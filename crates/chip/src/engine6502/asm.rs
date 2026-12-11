//! A small 6502 assembler, written in Rust for our own engine (no external
//! assembler, no dependency). The program is built with method calls, one
//! per instruction; labels may be used before they are bound (two passes:
//! emit, then patch). Opcodes are the official ones from the NESdev wiki's
//! CPU pages ([6502 instructions](https://www.nesdev.org/wiki/Instruction_reference)).
//!
//! `no_std`, no allocation: the output and the label tables are fixed
//! arrays. A misuse (an addressing mode an instruction lacks, a branch out
//! of range, an unbound label) is a bug in the engine's source, so it panics
//! when the program is built; the engine's tests build it on every run.
//!
//! Besides the bytes, the assembler keeps what a source listing needs
//! (EE1): where each instruction starts, the labels' names, and which
//! operands are labels ([`Asm::abs_ref`]). None of it changes a byte.

/// The mnemonics the 6502 has (official ones only).
#[allow(clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    ADC, AND, ASL, BCC, BCS, BEQ, BIT, BMI, BNE, BPL, BRK, BVC, BVS, CLC, CLD, CLI, CLV, CMP, CPX,
    CPY, DEC, DEX, DEY, EOR, INC, INX, INY, JMP, JSR, LDA, LDX, LDY, LSR, NOP, ORA, PHA, PHP, PLA,
    PLP, ROL, ROR, RTI, RTS, SBC, SEC, SED, SEI, STA, STX, STY, TAX, TAY, TSX, TXA, TXS, TYA,
}

/// A label: an address bound once, used any number of times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Label(u16);

impl Label {
    /// The label's number, in the order labels were made.
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// An absolute operand: a constant address, or a label plus an offset.
#[derive(Clone, Copy, Debug)]
pub enum Addr {
    At(u16),
    L(Label, u16),
}

impl From<u16> for Addr {
    fn from(a: u16) -> Self {
        Addr::At(a)
    }
}

impl From<Label> for Addr {
    fn from(l: Label) -> Self {
        Addr::L(l, 0)
    }
}

/// Addressing modes (NESdev "CPU addressing modes").
#[derive(Clone, Copy, Debug)]
pub enum Am {
    /// Implied, or the accumulator form of a shift.
    Imp,
    Imm(u8),
    Zp(u8),
    ZpX(u8),
    ZpY(u8),
    Abs(Addr),
    AbsX(Addr),
    AbsY(Addr),
    /// `(zp,X)`.
    IzX(u8),
    /// `(zp),Y`.
    IzY(u8),
    /// `JMP (addr)`.
    Ind(Addr),
    /// A branch target.
    Rel(Label),
}

/// An addressing mode, without its operand (what [`decode`] finds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Imp,
    Imm,
    Zp,
    ZpX,
    ZpY,
    Abs,
    AbsX,
    AbsY,
    IzX,
    IzY,
    Ind,
    Rel,
}

use Mode as M;

/// The opcode for `op` in mode `m`, if the 6502 has it.
fn opcode(op: Op, m: M) -> Option<u8> {
    use M::*;
    use Op::*;
    // The eight "group one" instructions share one layout.
    let g1 = |base: u8| match m {
        IzX => Some(base),
        Zp => Some(base + 0x04),
        Imm => Some(base + 0x08),
        Abs => Some(base + 0x0C),
        IzY => Some(base + 0x10),
        ZpX => Some(base + 0x14),
        AbsY => Some(base + 0x18),
        AbsX => Some(base + 0x1C),
        _ => None,
    };
    // Shifts and rotates: accumulator, zp, zp,x, abs, abs,x.
    let sh = |base: u8| match m {
        Imp => Some(base + 0x0A),
        Zp => Some(base + 0x06),
        ZpX => Some(base + 0x16),
        Abs => Some(base + 0x0E),
        AbsX => Some(base + 0x1E),
        _ => None,
    };
    let imp = |code: u8| (m == Imp).then_some(code);
    let rel = |code: u8| (m == Rel).then_some(code);
    match op {
        ORA => g1(0x01),
        AND => g1(0x21),
        EOR => g1(0x41),
        ADC => g1(0x61),
        STA => if m == Imm { None } else { g1(0x81) },
        LDA => g1(0xA1),
        CMP => g1(0xC1),
        SBC => g1(0xE1),
        ASL => sh(0x00),
        ROL => sh(0x20),
        LSR => sh(0x40),
        ROR => sh(0x60),
        INC => if m == Imp { None } else { sh(0xE0) },
        DEC => if m == Imp { None } else { sh(0xC0) },
        LDX => match m {
            Imm => Some(0xA2),
            Zp => Some(0xA6),
            ZpY => Some(0xB6),
            Abs => Some(0xAE),
            AbsY => Some(0xBE),
            _ => None,
        },
        LDY => match m {
            Imm => Some(0xA0),
            Zp => Some(0xA4),
            ZpX => Some(0xB4),
            Abs => Some(0xAC),
            AbsX => Some(0xBC),
            _ => None,
        },
        STX => match m {
            Zp => Some(0x86),
            ZpY => Some(0x96),
            Abs => Some(0x8E),
            _ => None,
        },
        STY => match m {
            Zp => Some(0x84),
            ZpX => Some(0x94),
            Abs => Some(0x8C),
            _ => None,
        },
        CPX => match m {
            Imm => Some(0xE0),
            Zp => Some(0xE4),
            Abs => Some(0xEC),
            _ => None,
        },
        CPY => match m {
            Imm => Some(0xC0),
            Zp => Some(0xC4),
            Abs => Some(0xCC),
            _ => None,
        },
        BIT => match m {
            Zp => Some(0x24),
            Abs => Some(0x2C),
            _ => None,
        },
        JMP => match m {
            Abs => Some(0x4C),
            Ind => Some(0x6C),
            _ => None,
        },
        JSR => (m == Abs).then_some(0x20),
        BPL => rel(0x10),
        BMI => rel(0x30),
        BVC => rel(0x50),
        BVS => rel(0x70),
        BCC => rel(0x90),
        BCS => rel(0xB0),
        BNE => rel(0xD0),
        BEQ => rel(0xF0),
        BRK => imp(0x00),
        PHP => imp(0x08),
        CLC => imp(0x18),
        PLP => imp(0x28),
        SEC => imp(0x38),
        RTI => imp(0x40),
        PHA => imp(0x48),
        CLI => imp(0x58),
        RTS => imp(0x60),
        PLA => imp(0x68),
        SEI => imp(0x78),
        DEY => imp(0x88),
        TXA => imp(0x8A),
        TYA => imp(0x98),
        TXS => imp(0x9A),
        TAY => imp(0xA8),
        TAX => imp(0xAA),
        CLV => imp(0xB8),
        TSX => imp(0xBA),
        INY => imp(0xC8),
        DEX => imp(0xCA),
        CLD => imp(0xD8),
        INX => imp(0xE8),
        NOP => imp(0xEA),
        SED => imp(0xF8),
    }
}

/// Every mnemonic.
pub const OPS: [Op; 56] = {
    use Op::*;
    [
        ADC, AND, ASL, BCC, BCS, BEQ, BIT, BMI, BNE, BPL, BRK, BVC, BVS, CLC, CLD, CLI, CLV, CMP, CPX, CPY, DEC, DEX, DEY, EOR, INC, INX, INY, JMP, JSR, LDA, LDX, LDY, LSR, NOP, ORA, PHA, PHP, PLA, PLP, ROL, ROR, RTI, RTS, SBC, SEC, SED, SEI, STA, STX, STY, TAX, TAY, TSX, TXA, TXS, TYA,
    ]
};

const MODES: [M; 12] = [M::Imp, M::Imm, M::Zp, M::ZpX, M::ZpY, M::Abs, M::AbsX, M::AbsY, M::IzX, M::IzY, M::Ind, M::Rel];

/// The instruction at `code[at]`: its mnemonic, mode and length in bytes;
/// `None` for an opcode that isn't official or an instruction cut short.
pub fn decode(code: &[u8], at: usize) -> Option<(Op, Mode, usize)> {
    let c = *code.get(at)?;
    let (op, m) = OPS.iter().find_map(|&op| MODES.iter().find(|&&m| opcode(op, m) == Some(c)).map(|&m| (op, m)))?;
    let len = match m {
        M::Imp => 1,
        M::Abs | M::AbsX | M::AbsY | M::Ind => 3,
        _ => 2,
    };
    (at + len <= code.len()).then_some((op, m, len))
}

/// Writes the instruction at `code[at]` (loaded at `org`) as assembly
/// text, e.g. `LDA ($02),Y`; returns its length in bytes. An opcode that
/// isn't official, or cut short, is written as a data byte (length 1).
pub fn disassemble<W: core::fmt::Write>(code: &[u8], at: usize, org: u16, w: &mut W) -> Result<usize, core::fmt::Error> {
    let Some((op, m, len)) = decode(code, at) else {
        write!(w, ".byte ${:02X}", code[at])?;
        return Ok(1);
    };
    let b = code.get(at + 1).copied().unwrap_or(0);
    let wd = u16::from_le_bytes([b, code.get(at + 2).copied().unwrap_or(0)]);
    write!(w, "{op:?}")?;
    match m {
        M::Imp => {}
        M::Imm => write!(w, " #${b:02X}")?,
        M::Zp => write!(w, " ${b:02X}")?,
        M::ZpX => write!(w, " ${b:02X},X")?,
        M::ZpY => write!(w, " ${b:02X},Y")?,
        M::Abs => write!(w, " ${wd:04X}")?,
        M::AbsX => write!(w, " ${wd:04X},X")?,
        M::AbsY => write!(w, " ${wd:04X},Y")?,
        M::IzX => write!(w, " (${b:02X},X)")?,
        M::IzY => write!(w, " (${b:02X}),Y")?,
        M::Ind => write!(w, " (${wd:04X})")?,
        M::Rel => {
            let to = (org as i32 + at as i32 + 2 + b as i8 as i32) as u16;
            write!(w, " ${to:04X}")?
        }
    }
    Ok(len)
}

/// The opcode for `op` with the addressing mode of `am`, if the 6502 has it.
pub fn encoding(op: Op, am: Am) -> Option<u8> {
    let m = match am {
        Am::Imp => M::Imp,
        Am::Imm(_) => M::Imm,
        Am::Zp(_) => M::Zp,
        Am::ZpX(_) => M::ZpX,
        Am::ZpY(_) => M::ZpY,
        Am::Abs(_) => M::Abs,
        Am::AbsX(_) => M::AbsX,
        Am::AbsY(_) => M::AbsY,
        Am::IzX(_) => M::IzX,
        Am::IzY(_) => M::IzY,
        Am::Ind(_) => M::Ind,
        Am::Rel(_) => M::Rel,
    };
    opcode(op, m)
}

pub const MAX_BYTES: usize = 4096;
const MAX_LABELS: usize = 256;
const MAX_FIXUPS: usize = 1024;

#[derive(Clone, Copy)]
enum Fix {
    /// Two bytes: label + offset.
    Abs(Label, u16),
    /// One byte: the branch displacement to the label, from the byte after.
    Rel(Label),
}

/// The program being assembled, at origin `org`.
pub struct Asm {
    org: u16,
    out: [u8; MAX_BYTES],
    len: usize,
    labels: [Option<u16>; MAX_LABELS],
    names: [&'static str; MAX_LABELS],
    nlabels: usize,
    fixups: [(usize, Fix); MAX_FIXUPS],
    nfix: usize,
    /// Bit `k`: an instruction starts at byte `k` (else it is data or an operand).
    starts: [u8; MAX_BYTES / 8],
}

impl Asm {
    pub fn new(org: u16) -> Self {
        Self {
            org,
            out: [0; MAX_BYTES],
            len: 0,
            labels: [None; MAX_LABELS],
            names: [""; MAX_LABELS],
            nlabels: 0,
            fixups: [(0, Fix::Rel(Label(0))); MAX_FIXUPS],
            nfix: 0,
            starts: [0; MAX_BYTES / 8],
        }
    }

    /// Where the program is loaded.
    pub fn org(&self) -> u16 {
        self.org
    }

    /// Names `l` for a source listing (no effect on the bytes).
    pub fn name(&mut self, l: Label, name: &'static str) {
        assert!(self.names[l.0 as usize].is_empty(), "label named twice");
        self.names[l.0 as usize] = name;
    }

    /// `l`'s name ("" if it has none).
    pub fn name_of(&self, l: Label) -> &'static str {
        self.names[l.0 as usize]
    }

    /// Every label made, in order, with its address (`None`: never bound).
    pub fn labels(&self) -> impl Iterator<Item = (Label, Option<u16>)> + '_ {
        (0..self.nlabels).map(|k| (Label(k as u16), self.labels[k]))
    }

    /// Whether an instruction starts at byte `at` (from the origin).
    pub fn is_insn(&self, at: usize) -> bool {
        at < self.len && self.starts[at / 8] & (1 << (at % 8)) != 0
    }

    /// If the two bytes at `at` are an absolute operand naming a label:
    /// the label and the offset added to it.
    pub fn abs_ref(&self, at: usize) -> Option<(Label, u16)> {
        self.fixups[..self.nfix].iter().find_map(|&(p, f)| match f {
            Fix::Abs(l, off) if p == at => Some((l, off)),
            _ => None,
        })
    }

    /// The bytes assembled so far (all of them, once [`Asm::finish`] ran).
    pub fn code(&self) -> &[u8] {
        &self.out[..self.len]
    }

    /// The address the next byte goes to.
    pub fn here(&self) -> u16 {
        self.org.wrapping_add(self.len as u16)
    }

    /// A new, unbound label.
    pub fn label(&mut self) -> Label {
        assert!(self.nlabels < MAX_LABELS, "too many labels");
        self.nlabels += 1;
        Label(self.nlabels as u16 - 1)
    }

    /// Binds `l` to the current address.
    pub fn bind(&mut self, l: Label) {
        assert!(self.labels[l.0 as usize].is_none(), "label bound twice");
        self.labels[l.0 as usize] = Some(self.here());
    }

    /// A new label bound here.
    pub fn here_label(&mut self) -> Label {
        let l = self.label();
        self.bind(l);
        l
    }

    pub fn byte(&mut self, b: u8) {
        assert!(self.len < MAX_BYTES, "program too long");
        self.out[self.len] = b;
        self.len += 1;
    }

    pub fn bytes(&mut self, bs: &[u8]) {
        for &b in bs {
            self.byte(b);
        }
    }

    fn addr(&mut self, a: Addr) {
        match a {
            Addr::At(v) => {
                self.byte(v as u8);
                self.byte((v >> 8) as u8);
            }
            Addr::L(l, off) => {
                assert!(self.nfix < MAX_FIXUPS, "too many fixups");
                self.fixups[self.nfix] = (self.len, Fix::Abs(l, off));
                self.nfix += 1;
                self.byte(0);
                self.byte(0);
            }
        }
    }

    /// One instruction.
    pub fn i(&mut self, op: Op, am: Am) {
        let Some(code) = encoding(op, am) else { panic!("{op:?} has no {am:?} mode") };
        if self.len < MAX_BYTES {
            self.starts[self.len / 8] |= 1 << (self.len % 8);
        }
        self.byte(code);
        match am {
            Am::Imp => {}
            Am::Imm(v) | Am::Zp(v) | Am::ZpX(v) | Am::ZpY(v) | Am::IzX(v) | Am::IzY(v) => self.byte(v),
            Am::Abs(a) | Am::AbsX(a) | Am::AbsY(a) | Am::Ind(a) => self.addr(a),
            Am::Rel(l) => {
                assert!(self.nfix < MAX_FIXUPS, "too many fixups");
                self.fixups[self.nfix] = (self.len, Fix::Rel(l));
                self.nfix += 1;
                self.byte(0);
            }
        }
    }

    /// A branch to `l` at any distance: the opposite branch over a JMP.
    pub fn far(&mut self, op: Op, l: Label) {
        let inv = match op {
            Op::BEQ => Op::BNE,
            Op::BNE => Op::BEQ,
            Op::BCC => Op::BCS,
            Op::BCS => Op::BCC,
            Op::BPL => Op::BMI,
            Op::BMI => Op::BPL,
            Op::BVC => Op::BVS,
            Op::BVS => Op::BVC,
            _ => panic!("{op:?} is not a branch"),
        };
        let over = self.label();
        self.i(inv, Am::Rel(over));
        self.i(Op::JMP, Am::Abs(l.into()));
        self.bind(over);
    }

    /// The address `l` was bound to.
    pub fn addr_of(&self, l: Label) -> u16 {
        self.labels[l.0 as usize].expect("label never bound")
    }

    /// Patches every use of a label; returns the program's bytes.
    pub fn finish(&mut self) -> &[u8] {
        for k in 0..self.nfix {
            let (at, fix) = self.fixups[k];
            match fix {
                Fix::Abs(l, off) => {
                    let v = self.addr_of(l).wrapping_add(off);
                    self.out[at] = v as u8;
                    self.out[at + 1] = (v >> 8) as u8;
                }
                Fix::Rel(l) => {
                    let from = self.org as i32 + at as i32 + 1;
                    let d = self.addr_of(l) as i32 - from;
                    assert!((-128..=127).contains(&d), "branch at ${from:04X} to label {} out of range ({d})", l.0);
                    self.out[at] = d as i8 as u8;
                }
            }
        }
        &self.out[..self.len]
    }
}
