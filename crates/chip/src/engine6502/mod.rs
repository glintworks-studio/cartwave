//! Our 6502 sound engine for the 2A03 and the VRC6, and the song compiler
//! (phase A spec §6.1, tickets T47 and T48; VISION.md "Editor = export").
//!
//! - [`asm`]: a small 6502 assembler in Rust (no external tool).
//! - [`engine`]: the engine, written by us from the NESdev APU pages and
//!   Cartwave's own driver; no other engine's source was read.
//! - [`compile`]: the song compiler (driver song + frame ticks -> data).
//! - [`notes`]: the names and comments the player's ca65 source carries
//!   (the export prints it in `ui`'s `game_code`).
//! - [`Machine`]: runs the engine on our 6502 core ([`crate::cpu6502`])
//!   with a bus that logs every write to the APU and the VRC6 with its
//!   cycle, as an NSF player would call it (INIT once, PLAY once per frame,
//!   each at its frame's cycle: [`frame_cycle`]; the engine makes a
//!   frame's writes in one burst at the start of its PLAY: [`engine`], "the
//!   flush"). The bus's DMC reader fetches a sample byte whenever its
//!   buffer empties, and the core halts for it (DMC DMA, spec D-05): PLAY's
//!   cycles include those stalls.
//!
//! The proof (tests here and `crates/ui/tests/engine6502.rs`): per frame,
//! the engine's APU and VRC6 writes (register, value, order) equal the Rust
//! driver's; only their cycle within the frame differs.
//!
//! Offline renders, the WAV and game exports and live playback in the
//! editor play through it ([`console`], T49 and T49b: the editor follows the
//! compiled run's frame ticks and seeks from snapshots); the
//! NSF and the ROM are T50 and T51. `no_std`, no allocation.

pub mod asm;
pub mod compile;
pub mod console;
pub mod engine;
pub mod notes;

#[cfg(test)]
mod tests;

use crate::cpu6502::{Bus, Cpu, CpuError};
use crate::driver::Song;
use crate::player::{Player, TickHook};
use compile::FrameTick;

/// Where the machine's caller stub lives (outside RAM, the APU and the ROM).
const SHELL: u16 = 0x6000;
/// The most writes one call may log.
pub const MAX_WRITES: usize = 128;
/// A call that runs longer than this has gone wrong.
const MAX_CALL_CYCLES: u64 = 200_000;

/// The DMC's memory reader, for the DMA it asks of the CPU (NESdev "APU
/// DMC"): its output unit takes a byte from the buffer every 8 timer
/// clocks, and an empty buffer with bytes left is a fetch. Only the timing
/// is modelled (the sample's bits don't matter to the CPU). Public for
/// the NSF player (`ui::nsf::Player`), which counts the same stalls (S-03).
#[derive(Clone, Copy, Default)]
pub struct DmcReader {
    rate: u8,
    looping: bool,
    start: u16,
    len: u16,
    addr: u16,
    left: u16,
    full: bool,
    bits: u8,
    /// The cycle of the output unit's next clock.
    next: u64,
}

impl DmcReader {
    /// At power-up: silent, its bit counter at the start of an output byte.
    pub fn new() -> Self {
        Self { bits: 8, ..Self::default() }
    }

    /// The output unit up to `cycle`.
    fn run_to(&mut self, cycle: u64) {
        while self.next <= cycle {
            self.bits = if self.bits <= 1 { 8 } else { self.bits - 1 };
            if self.bits == 8 {
                self.full = false;
            }
            self.next += crate::tables::DMC_RATE_NTSC[self.rate as usize] as u64;
        }
    }

    /// A write to $4010-$4013 or $4015 at `cycle` (others are ignored).
    pub fn write(&mut self, addr: u16, v: u8, cycle: u64) {
        self.run_to(cycle);
        match addr {
            0x4010 => {
                self.rate = v & 0x0F;
                self.looping = v & 0x40 != 0;
            }
            0x4012 => self.start = 0xC000 | ((v as u16) << 6),
            0x4013 => self.len = ((v as u16) << 4) + 1,
            0x4015 if v & 0x10 == 0 => self.left = 0,
            0x4015 if self.left == 0 => {
                self.addr = self.start;
                self.left = self.len;
            }
            _ => {}
        }
    }

    /// The address to fetch at `cycle`, if the reader wants a byte.
    pub fn wants(&mut self, cycle: u64) -> Option<u16> {
        self.run_to(cycle);
        (!self.full && self.left > 0).then_some(self.addr)
    }

    /// From `from` to `to` with nobody to halt: each byte fetched when wanted.
    pub fn idle(&mut self, from: u64, to: u64) {
        let mut c = from;
        loop {
            if self.wants(c).is_some() {
                self.fetched();
            }
            if self.next > to {
                break;
            }
            c = self.next;
        }
    }

    /// The byte it wanted was read.
    pub fn fetched(&mut self) {
        self.full = true;
        self.addr = if self.addr == 0xFFFF { 0x8000 } else { self.addr + 1 };
        self.left -= 1;
        if self.left == 0 && self.looping {
            self.addr = self.start;
            self.left = self.len;
        }
    }
}

/// 2 KiB of RAM, 32 KiB of ROM at $8000, and the caller stub.
#[derive(Clone)]
struct Mem {
    ram: [u8; 0x800],
    rom: [u8; 0x8000],
    shell: [u8; 6],
    log: [(u16, u8, u32); MAX_WRITES],
    n: usize,
    start: u64,
    /// A write the engine must never make (ROM, or past the log).
    stray: Option<(u16, u8)>,
    dmc: DmcReader,
    /// Each sound register's last value (`reg_index`).
    regs: [Option<u8>; SOUND_REGS],
}

/// The APU's 24 registers and the VRC6's 10 ($9003 included).
pub const SOUND_REGS: usize = 34;

/// A sound register's index in [`Snapshot::regs`]: $4000-$4017 are 0-23,
/// then $9000-$9003, $A000-$A002, $B000-$B002.
pub fn reg_index(addr: u16) -> Option<usize> {
    match addr {
        0x4000..=0x4017 => Some((addr - 0x4000) as usize),
        0x9000..=0x9003 => Some(24 + (addr - 0x9000) as usize),
        0xA000..=0xA002 => Some(28 + (addr - 0xA000) as usize),
        0xB000..=0xB002 => Some(31 + (addr - 0xB000) as usize),
        _ => None,
    }
}

/// The engine's state before a frame (spec §6.1, seeking in the editor):
/// its zero page and RAM, and the last value written to each sound
/// register. Load it and run PLAY on: the writes are those of a run from
/// the song's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snapshot {
    /// The frame it is taken before.
    pub frame: usize,
    pub zp: [u8; engine::ZP_BYTES],
    /// The engine's RAM from [`engine::RAM`] (its first `ram_bytes`).
    pub ram: [u8; SNAP_RAM],
    /// `None`: never written.
    pub regs: [Option<u8>; SOUND_REGS],
}

/// RAM a snapshot holds (the VRC6 build's, the larger).
pub const SNAP_RAM: usize = engine::RAM_BYTES_VRC6;

/// The frames at which the song position first reaches each multiple of
/// `every` ticks after the start (4 bars: the caller's meter and PPQ), for
/// [`Machine::snapshot`]; returns how many went into `out`.
pub fn snapshot_frames(ticks: &[FrameTick], every: f64, out: &mut [usize]) -> usize {
    let mut n = 0;
    let mut next = every;
    for (k, t) in ticks.iter().enumerate() {
        if n == out.len() || every <= 0.0 {
            break;
        }
        if t.pos >= next {
            out[n] = k;
            n += 1;
            while next <= t.pos {
                next += every;
            }
        }
    }
    n
}

impl Bus for Mem {
    fn read(&mut self, addr: u16, _cycle: u64) -> u8 {
        match addr {
            0x0000..=0x1FFF => self.ram[addr as usize & 0x7FF],
            SHELL..=0x6005 => self.shell[(addr - SHELL) as usize],
            0x8000..=0xFFFF => self.rom[addr as usize - 0x8000],
            _ => 0,
        }
    }

    fn write(&mut self, addr: u16, v: u8, cycle: u64) {
        if addr < 0x2000 {
            self.ram[addr as usize & 0x7FF] = v;
            return;
        }
        if let Some(i) = reg_index(addr) {
            self.regs[i] = Some(v);
        }
        if matches!(addr, 0x4010..=0x4013 | 0x4015) {
            self.dmc.write(addr, v, cycle);
        }
        if self.n < MAX_WRITES && is_sound_reg(addr) {
            self.log[self.n] = (addr, v, (cycle - self.start) as u32);
            self.n += 1;
        } else if self.stray.is_none() {
            self.stray = Some((addr, v));
        }
    }

    fn dmc_dma(&mut self, cycle: u64) -> Option<u16> {
        self.dmc.wants(cycle)
    }

    fn dmc_dma_fill(&mut self, _v: u8, _cycle: u64) {
        self.dmc.fetched();
    }
}

/// CPU cycles per NTSC frame, × 2 (29,780.5).
const FRAME_CYCLES_X2: u64 = 59_561;

/// The cycle frame `k`'s PLAY starts at (frame 0's: right after INIT).
pub fn frame_cycle(k: usize) -> u64 {
    k as u64 * FRAME_CYCLES_X2 / 2
}

/// The APU's registers ($4000-$4017) and the VRC6's ($9000-$9003,
/// $A000-$A002, $B000-$B002).
pub fn is_sound_reg(addr: u16) -> bool {
    matches!(addr, 0x4000..=0x4017 | 0x9000..=0x9003 | 0xA000..=0xA002 | 0xB000..=0xB002)
}

/// One call's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// CPU cycles from the caller's JSR to the routine's RTS, both included
    /// (DMC DMA stalls too).
    pub cycles: u32,
    /// Of those, the CPU halted for the DMC's sample fetches.
    pub stall: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunError {
    Cpu(CpuError),
    /// The routine didn't return within `MAX_CALL_CYCLES`.
    NoReturn,
    /// It wrote outside RAM, the APU and the VRC6, or more than `MAX_WRITES` times.
    Stray(u16, u8),
}

/// The console as an NSF player sees it, running our engine.
#[derive(Clone)]
pub struct Machine {
    pub cpu: Cpu,
    mem: Mem,
}

impl Machine {
    /// The engine's code at $8000 and the song data at `engine.song`.
    pub fn new(engine: &engine::Engine, song: &[u8]) -> Self {
        let mut rom = [0u8; 0x8000];
        let code = engine.code();
        rom[..code.len()].copy_from_slice(code);
        let at = (engine.song - 0x8000) as usize;
        rom[at..at + song.len()].copy_from_slice(song);
        let mut cpu = Cpu::new();
        cpu.s = 0xFD;
        Self {
            cpu,
            mem: Mem { ram: [0; 0x800], rom, shell: [0; 6], log: [(0, 0, 0); MAX_WRITES], n: 0, start: 0, stray: None, dmc: DmcReader::new(), regs: [None; SOUND_REGS] },
        }
    }

    /// Power-on again with the same ROM: RAM cleared, the CPU at cycle 0,
    /// the DMC's reader idle, no register written. No allocation.
    pub fn reset(&mut self) {
        let mut cpu = Cpu::new();
        cpu.s = 0xFD;
        self.cpu = cpu;
        let m = &mut self.mem;
        m.ram = [0; 0x800];
        m.n = 0;
        m.start = 0;
        m.stray = None;
        m.dmc = DmcReader { bits: 8, ..DmcReader::default() };
        m.regs = [None; SOUND_REGS];
    }

    /// Calls the routine at `addr` with A and X set; the writes it made
    /// are in [`Machine::writes`] until the next call.
    pub fn call(&mut self, addr: u16, a: u8, x: u8) -> Result<Call, RunError> {
        self.call_with(addr, a, x, |_, _| {})
    }

    /// [`Machine::call`], handing each instruction's address and cycles to
    /// `each` (a profile of the engine).
    pub fn call_with<F: FnMut(u16, u32)>(&mut self, addr: u16, a: u8, x: u8, mut each: F) -> Result<Call, RunError> {
        // JSR addr; JMP * (the return lands on the JMP).
        self.mem.shell = [0x20, addr as u8, (addr >> 8) as u8, 0x4C, 0x03, 0x60];
        self.mem.n = 0;
        self.mem.start = self.cpu.cycle;
        self.cpu.pc = SHELL;
        self.cpu.a = a;
        self.cpu.x = x;
        let start = self.cpu.cycle;
        let dma = self.cpu.dma_cycles;
        loop {
            let pc = self.cpu.pc;
            let c = self.cpu.step(&mut self.mem).map_err(RunError::Cpu)?;
            each(pc, c);
            if let Some((a, v)) = self.mem.stray {
                return Err(RunError::Stray(a, v));
            }
            if self.cpu.pc == SHELL + 3 {
                return Ok(Call { cycles: (self.cpu.cycle - start) as u32, stall: (self.cpu.dma_cycles - dma) as u32 });
            }
            if self.cpu.cycle - start > MAX_CALL_CYCLES {
                return Err(RunError::NoReturn);
            }
        }
    }

    /// The CPU idles (outside the engine) until `cycle`, if it is later: the
    /// DMC's reader fetches what it needs meanwhile (those halts aren't the
    /// engine's).
    pub fn wait_until(&mut self, cycle: u64) {
        if cycle > self.cpu.cycle {
            self.mem.dmc.idle(self.cpu.cycle, cycle);
            self.cpu.cycle = cycle;
        }
    }

    /// The engine's state now, as the snapshot before `frame`.
    pub fn snapshot(&self, frame: usize) -> Snapshot {
        let mut zp = [0; engine::ZP_BYTES];
        zp.copy_from_slice(&self.mem.ram[..engine::ZP_BYTES]);
        let mut ram = [0; SNAP_RAM];
        let at = engine::RAM as usize;
        ram.copy_from_slice(&self.mem.ram[at..at + SNAP_RAM]);
        Snapshot { frame, zp, ram, regs: self.mem.regs }
    }

    /// Loads a snapshot's engine state (the registers are the caller's to
    /// write to its APU: [`Snapshot::regs`]).
    pub fn restore(&mut self, s: &Snapshot) {
        self.mem.ram[..engine::ZP_BYTES].copy_from_slice(&s.zp);
        let at = engine::RAM as usize;
        self.mem.ram[at..at + SNAP_RAM].copy_from_slice(&s.ram);
        self.mem.regs = s.regs;
    }

    /// The last value written to each sound register (`reg_index`), INIT
    /// and every PLAY so far (or since the snapshot loaded).
    pub fn regs(&self) -> [Option<u8>; SOUND_REGS] {
        self.mem.regs
    }

    /// The last call's APU and VRC6 writes: (register, value, cycle from the call).
    pub fn writes(&self) -> &[(u16, u8, u32)] {
        &self.mem.log[..self.mem.n]
    }

    /// A RAM byte (for tests and the RAM measure).
    pub fn ram(&self, addr: u16) -> u8 {
        self.mem.ram[addr as usize & 0x7FF]
    }
}

/// Runs `player` (set up and playing) over `song` for `frames` frame ticks
/// and hands each tick's positions and register writes to `f`: the
/// reference the engine is compared with, and the compiler's input.
pub fn trace_player<F: FnMut(&FrameTick, &[(u16, u8)])>(player: &mut Player, song: &Song, frames: usize, mut f: F) {
    struct Hook(Option<FrameTick>);
    impl TickHook for Hook {
        fn tick(&mut self, _: &[u8; crate::dmc::ROM_SIZE], _: u64, prev: Option<f64>, pos: f64, wrapped: Option<f64>, playing: bool) {
            self.0 = Some(FrameTick { prev, pos, from: wrapped.unwrap_or(pos), playing });
        }
        fn chunk(&mut self, _: &[u8; crate::dmc::ROM_SIZE], _: u64, _: &mut [f32]) {}
    }
    // 64 samples is far less than a frame: at most one tick per chunk.
    let mut buf = [0f32; 64];
    let mut hook = Hook(None);
    let mut n = 0;
    while n < frames {
        player.render_with(song, &mut buf, &mut hook);
        if let Some(t) = hook.0.take() {
            f(&t, player.tick_writes());
            n += 1;
        }
    }
}
