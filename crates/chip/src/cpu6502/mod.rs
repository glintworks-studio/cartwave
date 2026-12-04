//! A clean-room 6502 core, as found in the NTSC 2A03 (phase A spec §6.2).
//!
//! Written from the public documentation only: the NESdev wiki pages
//! [CPU](https://www.nesdev.org/wiki/CPU), "CPU addressing modes",
//! "CPU interrupts", "CPU power up state", "Status flags" and
//! [DMA](https://www.nesdev.org/wiki/DMA). No emulator source was read.
//!
//! - **Official opcodes only.** We only run our own code, so an unofficial
//!   opcode stops the core with [`CpuError::Unofficial`].
//! - **Cycle-exact at the bus.** Every cycle is exactly one bus access,
//!   dummy reads and dummy writes included, in the documented order, so a
//!   write to $4000-$4017 lands on the cycle the hardware would make it.
//!   [`Bus::write`] receives that cycle number.
//! - **No decimal mode** (the 2A03 has none): the D flag can be set and
//!   pushed, but ADC and SBC are always binary.
//! - **Interrupts:** NMI (edge) and IRQ (level) are polled at the end of an
//!   instruction's second-to-last cycle, with the one-cycle detector lag,
//!   the branch polling quirks and NMI hijacking of BRK/IRQ.
//! - **DMC DMA:** the bus can ask for a sample byte ([`Bus::dmc_dma`]); the
//!   CPU halts on its next read cycle, then a dummy cycle, an alignment
//!   cycle if needed and the get: 3 or 4 cycles, after any write-cycle delay.
//!
//! `no_std`, no allocation. Not wired into playback (ticket T49).

#[cfg(test)]
mod tests;

pub const FLAG_C: u8 = 0x01;
pub const FLAG_Z: u8 = 0x02;
pub const FLAG_I: u8 = 0x04;
pub const FLAG_D: u8 = 0x08;
pub const FLAG_B: u8 = 0x10;
pub const FLAG_U: u8 = 0x20;
pub const FLAG_V: u8 = 0x40;
pub const FLAG_N: u8 = 0x80;

pub const NMI_VECTOR: u16 = 0xFFFA;
pub const RESET_VECTOR: u16 = 0xFFFC;
pub const IRQ_VECTOR: u16 = 0xFFFE;

/// What the CPU is connected to. Every method gets the CPU cycle the access
/// happens on (counted from construction, see [`Cpu::cycle`]).
pub trait Bus {
    /// One read cycle.
    fn read(&mut self, addr: u16, cycle: u64) -> u8;
    /// One write cycle.
    fn write(&mut self, addr: u16, v: u8, cycle: u64);
    /// The /IRQ line is asserted (low) during `cycle`.
    #[inline]
    fn irq(&mut self, _cycle: u64) -> bool {
        false
    }
    /// The /NMI line is asserted (low) during `cycle`. Edge-detected.
    #[inline]
    fn nmi(&mut self, _cycle: u64) -> bool {
        false
    }
    /// Asked before every CPU read cycle: `Some(addr)` if the DMC wants a
    /// sample byte from `addr` now. The CPU then halts (only reads can be
    /// halted, so write cycles delay it), and the get's value goes to
    /// [`Bus::dmc_dma_fill`]. The request should be withdrawn once filled.
    #[inline]
    fn dmc_dma(&mut self, _cycle: u64) -> Option<u16> {
        None
    }
    /// The DMC DMA's get cycle read `v`, on `cycle`.
    #[inline]
    fn dmc_dma_fill(&mut self, _v: u8, _cycle: u64) {}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuError {
    /// An unofficial opcode `opcode` was fetched from `pc`. The core stays
    /// stopped (every later step returns the same error) until [`Cpu::reset`].
    Unofficial { opcode: u8, pc: u16 },
}

/// Addressing modes that compute an effective address.
#[derive(Clone, Copy)]
enum Mode {
    Zp,
    ZpX,
    ZpY,
    Abs,
    AbsX,
    AbsY,
    IzX,
    IzY,
}

#[derive(Clone, Copy, Debug)]
pub struct Cpu {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub s: u8,
    pub p: u8,
    pub pc: u16,
    /// CPU cycles run so far (DMA stall cycles included).
    pub cycle: u64,
    /// Cycles with this parity (`cycle & 1`) are DMA "get" cycles; the other
    /// parity are "put" cycles. Random at power-on on hardware; fixed here.
    pub get_parity: u8,
    /// Cycles the DMC DMA has stalled the CPU, in total.
    pub dma_cycles: u64,
    stopped: Option<CpuError>,
    // Interrupt detection (NESdev "CPU interrupts").
    nmi_line: bool,
    nmi_sig: bool,
    irq_sig: bool,
    poll_now: bool,
    poll_prev: bool,
    /// The poll result at the end of the last instruction: run the
    /// interrupt sequence before the next one.
    int_pending: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    /// The power-up register state (NESdev "CPU power up state"), before
    /// the reset sequence: A, X, Y = 0, S = 0 (reset leaves it at $FD),
    /// P = $34 with I set.
    pub const fn new() -> Self {
        Self {
            a: 0,
            x: 0,
            y: 0,
            s: 0,
            p: 0x34,
            pc: 0,
            cycle: 0,
            get_parity: 0,
            dma_cycles: 0,
            stopped: None,
            nmi_line: false,
            nmi_sig: false,
            irq_sig: false,
            poll_now: false,
            poll_prev: false,
            int_pending: false,
        }
    }

    /// The error that stopped the core, if any.
    pub fn stopped(&self) -> Option<CpuError> {
        self.stopped
    }

    /// The reset sequence: 7 cycles, the stack pushes are reads (S drops
    /// by 3), I is set and PC is loaded from $FFFC.
    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        self.stopped = None;
        self.int_pending = false;
        self.nmi_sig = false;
        let pc = self.pc;
        self.rd(bus, pc);
        self.rd(bus, pc);
        for _ in 0..3 {
            self.rd(bus, 0x100 | self.s as u16);
            self.s = self.s.wrapping_sub(1);
        }
        self.p |= FLAG_I;
        let lo = self.rd(bus, RESET_VECTOR);
        let hi = self.rd(bus, RESET_VECTOR + 1);
        self.pc = u16::from_le_bytes([lo, hi]);
    }

    /// Runs one instruction, or the interrupt sequence if one is pending.
    /// Returns the cycles taken (DMA stalls included).
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> Result<u32, CpuError> {
        if let Some(e) = self.stopped {
            return Err(e);
        }
        let start = self.cycle;
        if self.int_pending {
            self.interrupt(bus, false);
        } else {
            self.exec(bus)?;
        }
        self.int_pending = self.poll_prev;
        Ok((self.cycle - start) as u32)
    }

    /// Steps until `self.cycle >= target`.
    pub fn run_until<B: Bus>(&mut self, bus: &mut B, target: u64) -> Result<(), CpuError> {
        while self.cycle < target {
            self.step(bus)?;
        }
        Ok(())
    }

    // ---- cycles ------------------------------------------------------------

    /// End of a CPU cycle: the poll on this cycle (using the detectors'
    /// signals raised from the previous cycle), then the detectors sample
    /// the lines for the next one.
    #[inline(always)]
    fn tick<B: Bus>(&mut self, bus: &mut B) {
        self.poll_prev = self.poll_now;
        self.poll_now = self.nmi_sig || (self.irq_sig && self.p & FLAG_I == 0);
        self.detect(bus);
    }

    #[inline(always)]
    fn detect<B: Bus>(&mut self, bus: &mut B) {
        let c = self.cycle;
        let n = bus.nmi(c);
        if n && !self.nmi_line {
            self.nmi_sig = true;
        }
        self.nmi_line = n;
        self.irq_sig = bus.irq(c);
        self.cycle = c + 1;
    }

    #[inline(always)]
    fn rd<B: Bus>(&mut self, bus: &mut B, addr: u16) -> u8 {
        if let Some(src) = bus.dmc_dma(self.cycle) {
            self.dmc_dma(bus, addr, src);
        }
        let v = bus.read(addr, self.cycle);
        self.tick(bus);
        v
    }

    #[inline(always)]
    fn wr<B: Bus>(&mut self, bus: &mut B, addr: u16, v: u8) {
        bus.write(addr, v, self.cycle);
        self.tick(bus);
    }

    /// The CPU is halted on its read of `addr`: halt and dummy cycles (both
    /// repeat that read), an alignment cycle if the next cycle is a put,
    /// then the get from `src`. NESdev "DMA", DMC DMA.
    #[cold]
    fn dmc_dma<B: Bus>(&mut self, bus: &mut B, addr: u16, src: u16) {
        let start = self.cycle;
        bus.read(addr, self.cycle); // halt
        self.detect(bus);
        bus.read(addr, self.cycle); // dummy
        self.detect(bus);
        if (self.cycle & 1) as u8 != self.get_parity {
            bus.read(addr, self.cycle); // alignment
            self.detect(bus);
        }
        let v = bus.read(src, self.cycle);
        bus.dmc_dma_fill(v, self.cycle);
        self.detect(bus);
        self.dma_cycles += self.cycle - start;
    }

    #[inline(always)]
    fn fetch<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let v = self.rd(bus, self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    #[inline(always)]
    fn push<B: Bus>(&mut self, bus: &mut B, v: u8) {
        self.wr(bus, 0x100 | self.s as u16, v);
        self.s = self.s.wrapping_sub(1);
    }

    #[inline(always)]
    fn pull<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.s = self.s.wrapping_add(1);
        self.rd(bus, 0x100 | self.s as u16)
    }

    /// The dummy read of the stack before a pull.
    #[inline(always)]
    fn peek_stack<B: Bus>(&mut self, bus: &mut B) {
        self.rd(bus, 0x100 | self.s as u16);
    }

    // ---- addressing --------------------------------------------------------

    /// The effective address. `always` takes the fix-up cycle even without
    /// a page cross (stores and read-modify-write); reads take it only on
    /// a page cross. The fix-up cycle reads the unfixed address.
    #[inline(always)]
    fn ea<B: Bus>(&mut self, bus: &mut B, m: Mode, always: bool) -> u16 {
        match m {
            Mode::Zp => self.fetch(bus) as u16,
            Mode::ZpX | Mode::ZpY => {
                let base = self.fetch(bus);
                self.rd(bus, base as u16);
                let i = if matches!(m, Mode::ZpX) {
                    self.x
                } else {
                    self.y
                };
                base.wrapping_add(i) as u16
            }
            Mode::Abs => {
                let lo = self.fetch(bus);
                let hi = self.fetch(bus);
                u16::from_le_bytes([lo, hi])
            }
            Mode::AbsX | Mode::AbsY => {
                let lo = self.fetch(bus);
                let hi = self.fetch(bus);
                let i = if matches!(m, Mode::AbsX) {
                    self.x
                } else {
                    self.y
                };
                self.indexed(bus, lo, hi, i, always)
            }
            Mode::IzX => {
                let ptr = self.fetch(bus);
                self.rd(bus, ptr as u16);
                let ptr = ptr.wrapping_add(self.x);
                let lo = self.rd(bus, ptr as u16);
                let hi = self.rd(bus, ptr.wrapping_add(1) as u16);
                u16::from_le_bytes([lo, hi])
            }
            Mode::IzY => {
                let ptr = self.fetch(bus);
                let lo = self.rd(bus, ptr as u16);
                let hi = self.rd(bus, ptr.wrapping_add(1) as u16);
                let y = self.y;
                self.indexed(bus, lo, hi, y, always)
            }
        }
    }

    #[inline(always)]
    fn indexed<B: Bus>(&mut self, bus: &mut B, lo: u8, hi: u8, i: u8, always: bool) -> u16 {
        let (l, carry) = lo.overflowing_add(i);
        if carry || always {
            self.rd(bus, u16::from_le_bytes([l, hi]));
        }
        u16::from_le_bytes([l, hi.wrapping_add(carry as u8)])
    }

    #[inline(always)]
    fn read_op<B: Bus>(&mut self, bus: &mut B, m: Mode) -> u8 {
        let a = self.ea(bus, m, false);
        self.rd(bus, a)
    }

    #[inline(always)]
    fn store<B: Bus>(&mut self, bus: &mut B, m: Mode, v: u8) {
        let a = self.ea(bus, m, true);
        self.wr(bus, a, v);
    }

    /// Read, write the old value back (the dummy write), write the result.
    #[inline(always)]
    fn rmw<B: Bus>(&mut self, bus: &mut B, m: Mode, f: fn(&mut Self, u8) -> u8) {
        let a = self.ea(bus, m, true);
        let v = self.rd(bus, a);
        self.wr(bus, a, v);
        let r = f(self, v);
        self.wr(bus, a, r);
    }

    /// Two-cycle implied instructions read the next byte and discard it.
    #[inline(always)]
    fn implied<B: Bus>(&mut self, bus: &mut B) {
        self.rd(bus, self.pc);
    }

    // ---- flags and ALU -----------------------------------------------------

    #[inline(always)]
    fn set_flag(&mut self, f: u8, on: bool) {
        if on {
            self.p |= f;
        } else {
            self.p &= !f;
        }
    }

    #[inline(always)]
    fn nz(&mut self, v: u8) -> u8 {
        self.p = (self.p & !(FLAG_N | FLAG_Z)) | (v & FLAG_N) | (((v == 0) as u8) << 1);
        v
    }

    /// Binary add with carry; SBC is this with the operand inverted.
    #[inline(always)]
    fn adc(&mut self, v: u8) {
        let a = self.a;
        let s = a as u16 + v as u16 + (self.p & FLAG_C) as u16;
        let r = s as u8;
        self.set_flag(FLAG_C, s > 0xFF);
        self.set_flag(FLAG_V, (!(a ^ v) & (a ^ r) & 0x80) != 0);
        self.a = self.nz(r);
    }

    #[inline(always)]
    fn compare(&mut self, reg: u8, v: u8) {
        self.set_flag(FLAG_C, reg >= v);
        self.nz(reg.wrapping_sub(v));
    }

    fn asl(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_C, v & 0x80 != 0);
        self.nz(v << 1)
    }
    fn lsr(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_C, v & 1 != 0);
        self.nz(v >> 1)
    }
    fn rol(&mut self, v: u8) -> u8 {
        let c = self.p & FLAG_C;
        self.set_flag(FLAG_C, v & 0x80 != 0);
        self.nz(v << 1 | c)
    }
    fn ror(&mut self, v: u8) -> u8 {
        let c = self.p & FLAG_C;
        self.set_flag(FLAG_C, v & 1 != 0);
        self.nz(v >> 1 | c << 7)
    }
    fn inc(&mut self, v: u8) -> u8 {
        self.nz(v.wrapping_add(1))
    }
    fn dec(&mut self, v: u8) -> u8 {
        self.nz(v.wrapping_sub(1))
    }

    /// The status byte as pulled by PLP and RTI: B is not a real flag,
    /// bit 5 always reads 1.
    #[inline(always)]
    fn set_p_pulled(&mut self, v: u8) {
        self.p = (v & !FLAG_B) | FLAG_U;
    }

    // ---- control flow ------------------------------------------------------

    /// Conditional branch: 2 cycles, 3 if taken, 4 if taken across a page.
    /// Polling (NESdev "CPU interrupts"): always at the end of cycle 1; a
    /// taken branch does not poll on cycle 2, and one that crosses a page
    /// also polls on cycle 3.
    #[inline(always)]
    fn branch<B: Bus>(&mut self, bus: &mut B, taken: bool) {
        let off = self.fetch(bus) as i8;
        if !taken {
            return;
        }
        let first = self.poll_prev;
        self.rd(bus, self.pc);
        let new = self.pc.wrapping_add(off as u16);
        if new & 0xFF00 != self.pc & 0xFF00 {
            self.rd(bus, (self.pc & 0xFF00) | (new & 0x00FF));
            self.poll_prev |= first;
        } else {
            self.poll_prev = first;
        }
        self.pc = new;
    }

    /// The 7-cycle BRK / IRQ / NMI sequence. `brk`: the opcode was BRK
    /// (its padding byte is skipped and B is pushed set). The vector is
    /// chosen after cycle 4, so an NMI seen by then hijacks it.
    fn interrupt<B: Bus>(&mut self, bus: &mut B, brk: bool) {
        if brk {
            self.fetch(bus);
        } else {
            self.rd(bus, self.pc);
            self.rd(bus, self.pc);
        }
        let pc = self.pc;
        self.push(bus, (pc >> 8) as u8);
        self.push(bus, pc as u8);
        let vector = if self.nmi_sig {
            self.nmi_sig = false;
            NMI_VECTOR
        } else {
            IRQ_VECTOR
        };
        let b = if brk { FLAG_B } else { 0 };
        self.push(bus, self.p | FLAG_U | b);
        let lo = self.rd(bus, vector);
        self.p |= FLAG_I;
        let hi = self.rd(bus, vector + 1);
        self.pc = u16::from_le_bytes([lo, hi]);
    }

    // ---- the instruction set -----------------------------------------------

    fn exec<B: Bus>(&mut self, bus: &mut B) -> Result<(), CpuError> {
        use Mode::*;
        let at = self.pc;
        let op = self.fetch(bus);
        match op {
            // Loads
            0xA9 => {
                let v = self.fetch(bus);
                self.a = self.nz(v);
            }
            0xA5 | 0xB5 | 0xAD | 0xBD | 0xB9 | 0xA1 | 0xB1 => {
                let m = match op {
                    0xA5 => Zp,
                    0xB5 => ZpX,
                    0xAD => Abs,
                    0xBD => AbsX,
                    0xB9 => AbsY,
                    0xA1 => IzX,
                    _ => IzY,
                };
                let v = self.read_op(bus, m);
                self.a = self.nz(v);
            }
            0xA2 => {
                let v = self.fetch(bus);
                self.x = self.nz(v);
            }
            0xA6 | 0xB6 | 0xAE | 0xBE => {
                let m = match op {
                    0xA6 => Zp,
                    0xB6 => ZpY,
                    0xAE => Abs,
                    _ => AbsY,
                };
                let v = self.read_op(bus, m);
                self.x = self.nz(v);
            }
            0xA0 => {
                let v = self.fetch(bus);
                self.y = self.nz(v);
            }
            0xA4 | 0xB4 | 0xAC | 0xBC => {
                let m = match op {
                    0xA4 => Zp,
                    0xB4 => ZpX,
                    0xAC => Abs,
                    _ => AbsX,
                };
                let v = self.read_op(bus, m);
                self.y = self.nz(v);
            }

            // Stores
            0x85 | 0x95 | 0x8D | 0x9D | 0x99 | 0x81 | 0x91 => {
                let m = match op {
                    0x85 => Zp,
                    0x95 => ZpX,
                    0x8D => Abs,
                    0x9D => AbsX,
                    0x99 => AbsY,
                    0x81 => IzX,
                    _ => IzY,
                };
                let v = self.a;
                self.store(bus, m, v);
            }
            0x86 | 0x96 | 0x8E => {
                let m = match op {
                    0x86 => Zp,
                    0x96 => ZpY,
                    _ => Abs,
                };
                let v = self.x;
                self.store(bus, m, v);
            }
            0x84 | 0x94 | 0x8C => {
                let m = match op {
                    0x84 => Zp,
                    0x94 => ZpX,
                    _ => Abs,
                };
                let v = self.y;
                self.store(bus, m, v);
            }

            // The eight-mode ALU group: ORA AND EOR ADC CMP SBC
            0x09 | 0x29 | 0x49 | 0x69 | 0xC9 | 0xE9 => {
                let v = self.fetch(bus);
                self.alu(op >> 5, v);
            }
            0x05 | 0x15 | 0x0D | 0x1D | 0x19 | 0x01 | 0x11 | 0x25 | 0x35 | 0x2D | 0x3D | 0x39
            | 0x21 | 0x31 | 0x45 | 0x55 | 0x4D | 0x5D | 0x59 | 0x41 | 0x51 | 0x65 | 0x75 | 0x6D
            | 0x7D | 0x79 | 0x61 | 0x71 | 0xC5 | 0xD5 | 0xCD | 0xDD | 0xD9 | 0xC1 | 0xD1 | 0xE5
            | 0xF5 | 0xED | 0xFD | 0xF9 | 0xE1 | 0xF1 => {
                let m = match op & 0x1F {
                    0x01 => IzX,
                    0x05 => Zp,
                    0x0D => Abs,
                    0x11 => IzY,
                    0x15 => ZpX,
                    0x19 => AbsY,
                    _ => AbsX,
                };
                let v = self.read_op(bus, m);
                self.alu(op >> 5, v);
            }
            0xE0 => {
                let v = self.fetch(bus);
                self.compare(self.x, v);
            }
            0xE4 | 0xEC => {
                let v = self.read_op(bus, if op == 0xE4 { Zp } else { Abs });
                self.compare(self.x, v);
            }
            0xC0 => {
                let v = self.fetch(bus);
                self.compare(self.y, v);
            }
            0xC4 | 0xCC => {
                let v = self.read_op(bus, if op == 0xC4 { Zp } else { Abs });
                self.compare(self.y, v);
            }
            0x24 | 0x2C => {
                let v = self.read_op(bus, if op == 0x24 { Zp } else { Abs });
                self.set_flag(FLAG_Z, self.a & v == 0);
                self.p = (self.p & !(FLAG_N | FLAG_V)) | (v & (FLAG_N | FLAG_V));
            }

            // Shifts and increments
            0x0A | 0x4A | 0x2A | 0x6A => {
                self.implied(bus);
                let a = self.a;
                self.a = match op {
                    0x0A => self.asl(a),
                    0x4A => self.lsr(a),
                    0x2A => self.rol(a),
                    _ => self.ror(a),
                };
            }
            0x06 | 0x16 | 0x0E | 0x1E | 0x46 | 0x56 | 0x4E | 0x5E | 0x26 | 0x36 | 0x2E | 0x3E
            | 0x66 | 0x76 | 0x6E | 0x7E | 0xE6 | 0xF6 | 0xEE | 0xFE | 0xC6 | 0xD6 | 0xCE | 0xDE => {
                let m = match op & 0x1F {
                    0x06 => Zp,
                    0x16 => ZpX,
                    0x0E => Abs,
                    _ => AbsX,
                };
                let f: fn(&mut Self, u8) -> u8 = match op >> 5 {
                    0 => Self::asl,
                    1 => Self::rol,
                    2 => Self::lsr,
                    3 => Self::ror,
                    6 => Self::dec,
                    _ => Self::inc,
                };
                self.rmw(bus, m, f);
            }
            0xE8 => {
                self.implied(bus);
                self.x = self.nz(self.x.wrapping_add(1));
            }
            0xC8 => {
                self.implied(bus);
                self.y = self.nz(self.y.wrapping_add(1));
            }
            0xCA => {
                self.implied(bus);
                self.x = self.nz(self.x.wrapping_sub(1));
            }
            0x88 => {
                self.implied(bus);
                self.y = self.nz(self.y.wrapping_sub(1));
            }

            // Transfers
            0xAA => {
                self.implied(bus);
                self.x = self.nz(self.a);
            }
            0xA8 => {
                self.implied(bus);
                self.y = self.nz(self.a);
            }
            0x8A => {
                self.implied(bus);
                self.a = self.nz(self.x);
            }
            0x98 => {
                self.implied(bus);
                self.a = self.nz(self.y);
            }
            0xBA => {
                self.implied(bus);
                self.x = self.nz(self.s);
            }
            0x9A => {
                self.implied(bus);
                self.s = self.x;
            }

            // Flags
            0x18 | 0x38 | 0x58 | 0x78 | 0xB8 | 0xD8 | 0xF8 => {
                self.implied(bus);
                match op {
                    0x18 => self.p &= !FLAG_C,
                    0x38 => self.p |= FLAG_C,
                    0x58 => self.p &= !FLAG_I,
                    0x78 => self.p |= FLAG_I,
                    0xB8 => self.p &= !FLAG_V,
                    0xD8 => self.p &= !FLAG_D,
                    _ => self.p |= FLAG_D,
                }
            }
            0xEA => self.implied(bus),

            // Stack
            0x48 => {
                self.implied(bus);
                let a = self.a;
                self.push(bus, a);
            }
            0x08 => {
                self.implied(bus);
                let p = self.p | FLAG_B | FLAG_U;
                self.push(bus, p);
            }
            0x68 => {
                self.implied(bus);
                self.peek_stack(bus);
                let v = self.pull(bus);
                self.a = self.nz(v);
            }
            0x28 => {
                self.implied(bus);
                self.peek_stack(bus);
                let v = self.pull(bus);
                self.set_p_pulled(v);
            }

            // Branches
            0x10 => self.branch(bus, self.p & FLAG_N == 0),
            0x30 => self.branch(bus, self.p & FLAG_N != 0),
            0x50 => self.branch(bus, self.p & FLAG_V == 0),
            0x70 => self.branch(bus, self.p & FLAG_V != 0),
            0x90 => self.branch(bus, self.p & FLAG_C == 0),
            0xB0 => self.branch(bus, self.p & FLAG_C != 0),
            0xD0 => self.branch(bus, self.p & FLAG_Z == 0),
            0xF0 => self.branch(bus, self.p & FLAG_Z != 0),

            // Jumps, calls, returns
            0x4C => {
                let lo = self.fetch(bus);
                let hi = self.rd(bus, self.pc);
                self.pc = u16::from_le_bytes([lo, hi]);
            }
            0x6C => {
                let lo = self.fetch(bus);
                let hi = self.fetch(bus);
                // The pointer's high byte comes from the same page.
                let lo2 = self.rd(bus, u16::from_le_bytes([lo, hi]));
                let hi2 = self.rd(bus, u16::from_le_bytes([lo.wrapping_add(1), hi]));
                self.pc = u16::from_le_bytes([lo2, hi2]);
            }
            0x20 => {
                let lo = self.fetch(bus);
                self.peek_stack(bus);
                let pc = self.pc;
                self.push(bus, (pc >> 8) as u8);
                self.push(bus, pc as u8);
                let hi = self.rd(bus, self.pc);
                self.pc = u16::from_le_bytes([lo, hi]);
            }
            0x60 => {
                self.implied(bus);
                self.peek_stack(bus);
                let lo = self.pull(bus);
                let hi = self.pull(bus);
                self.pc = u16::from_le_bytes([lo, hi]);
                self.fetch(bus);
            }
            0x40 => {
                self.implied(bus);
                self.peek_stack(bus);
                let p = self.pull(bus);
                self.set_p_pulled(p);
                let lo = self.pull(bus);
                let hi = self.pull(bus);
                self.pc = u16::from_le_bytes([lo, hi]);
            }
            0x00 => self.interrupt(bus, true),

            _ => {
                let e = CpuError::Unofficial { opcode: op, pc: at };
                self.stopped = Some(e);
                return Err(e);
            }
        }
        Ok(())
    }

    /// ORA AND EOR ADC (STA) LDA CMP SBC by the opcode's top three bits.
    #[inline(always)]
    fn alu(&mut self, aaa: u8, v: u8) {
        match aaa {
            0 => self.a = self.nz(self.a | v),
            1 => self.a = self.nz(self.a & v),
            2 => self.a = self.nz(self.a ^ v),
            3 => self.adc(v),
            6 => self.compare(self.a, v),
            _ => self.adc(!v),
        }
    }

    /// Whether `op` is one of the 151 official opcodes.
    pub fn is_official(op: u8) -> bool {
        OFFICIAL[op as usize >> 3] & (1 << (op & 7)) != 0
    }
}

/// Bit `op & 7` of byte `op >> 3` is set for each official opcode.
const OFFICIAL: [u8; 32] = {
    const OPS: [u8; 151] = [
        0x69, 0x65, 0x75, 0x6D, 0x7D, 0x79, 0x61, 0x71, // ADC
        0x29, 0x25, 0x35, 0x2D, 0x3D, 0x39, 0x21, 0x31, // AND
        0x0A, 0x06, 0x16, 0x0E, 0x1E, // ASL
        0x90, 0xB0, 0xF0, 0x30, 0xD0, 0x10, 0x50, 0x70, // branches
        0x24, 0x2C, 0x00, // BIT, BRK
        0x18, 0xD8, 0x58, 0xB8, // CLC CLD CLI CLV
        0xC9, 0xC5, 0xD5, 0xCD, 0xDD, 0xD9, 0xC1, 0xD1, // CMP
        0xE0, 0xE4, 0xEC, 0xC0, 0xC4, 0xCC, // CPX CPY
        0xC6, 0xD6, 0xCE, 0xDE, 0xCA, 0x88, // DEC DEX DEY
        0x49, 0x45, 0x55, 0x4D, 0x5D, 0x59, 0x41, 0x51, // EOR
        0xE6, 0xF6, 0xEE, 0xFE, 0xE8, 0xC8, // INC INX INY
        0x4C, 0x6C, 0x20, // JMP JSR
        0xA9, 0xA5, 0xB5, 0xAD, 0xBD, 0xB9, 0xA1, 0xB1, // LDA
        0xA2, 0xA6, 0xB6, 0xAE, 0xBE, // LDX
        0xA0, 0xA4, 0xB4, 0xAC, 0xBC, // LDY
        0x4A, 0x46, 0x56, 0x4E, 0x5E, 0xEA, // LSR NOP
        0x09, 0x05, 0x15, 0x0D, 0x1D, 0x19, 0x01, 0x11, // ORA
        0x48, 0x08, 0x68, 0x28, // PHA PHP PLA PLP
        0x2A, 0x26, 0x36, 0x2E, 0x3E, // ROL
        0x6A, 0x66, 0x76, 0x6E, 0x7E, // ROR
        0x40, 0x60, // RTI RTS
        0xE9, 0xE5, 0xF5, 0xED, 0xFD, 0xF9, 0xE1, 0xF1, // SBC
        0x38, 0xF8, 0x78, // SEC SED SEI
        0x85, 0x95, 0x8D, 0x9D, 0x99, 0x81, 0x91, // STA
        0x86, 0x96, 0x8E, 0x84, 0x94, 0x8C, // STX STY
        0xAA, 0xA8, 0xBA, 0x8A, 0x9A, 0x98, // transfers
    ];
    let mut t = [0u8; 32];
    let mut i = 0;
    while i < OPS.len() {
        t[OPS[i] as usize >> 3] |= 1 << (OPS[i] & 7);
        i += 1;
    }
    t
};
