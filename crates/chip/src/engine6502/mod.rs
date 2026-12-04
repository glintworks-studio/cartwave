//! Our 6502 sound engine for the 2A03 and the VRC6, and the song compiler
//! (phase A spec §6.1, tickets T47 and T48; VISION.md "Editor = export").
//!
//! - [`asm`]: a small 6502 assembler in Rust (no external tool).
//! - [`engine`]: the engine, written by us from the NESdev APU pages and
//!   Cartwave's own driver; no other engine's source was read.
//! - [`compile`]: the song compiler (driver song + frame ticks -> data).
//! - [`Machine`]: runs the engine on our 6502 core ([`crate::cpu6502`])
//!   with a bus that logs every write to the APU and the VRC6 with its
//!   cycle, as an NSF player would call it (INIT once, PLAY once per frame).
//!
//! The proof (tests here and `crates/ui/tests/engine6502.rs`): per frame,
//! the engine's APU and VRC6 writes (register, value, order) equal the Rust
//! driver's; only their cycle within the frame differs.
//!
//! Not wired into playback (T49) or export (T50, T51). `no_std`, no
//! allocation.

pub mod asm;
pub mod compile;
pub mod engine;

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

/// 2 KiB of RAM, 32 KiB of ROM at $8000, and the caller stub.
struct Mem {
    ram: [u8; 0x800],
    rom: [u8; 0x8000],
    shell: [u8; 6],
    log: [(u16, u8, u32); MAX_WRITES],
    n: usize,
    start: u64,
    /// A write the engine must never make (ROM, or past the log).
    stray: Option<(u16, u8)>,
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
        if self.n < MAX_WRITES && is_sound_reg(addr) {
            self.log[self.n] = (addr, v, (cycle - self.start) as u32);
            self.n += 1;
        } else if self.stray.is_none() {
            self.stray = Some((addr, v));
        }
    }
}

/// The APU's registers ($4000-$4017) and the VRC6's ($9000-$9003,
/// $A000-$A002, $B000-$B002).
pub fn is_sound_reg(addr: u16) -> bool {
    matches!(addr, 0x4000..=0x4017 | 0x9000..=0x9003 | 0xA000..=0xA002 | 0xB000..=0xB002)
}

/// One call's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// CPU cycles from the caller's JSR to the routine's RTS, both included.
    pub cycles: u32,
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
            mem: Mem { ram: [0; 0x800], rom, shell: [0; 6], log: [(0, 0, 0); MAX_WRITES], n: 0, start: 0, stray: None },
        }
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
        loop {
            let pc = self.cpu.pc;
            let c = self.cpu.step(&mut self.mem).map_err(RunError::Cpu)?;
            each(pc, c);
            if let Some((a, v)) = self.mem.stray {
                return Err(RunError::Stray(a, v));
            }
            if self.cpu.pc == SHELL + 3 {
                return Ok(Call { cycles: (self.cpu.cycle - start) as u32 });
            }
            if self.cpu.cycle - start > MAX_CALL_CYCLES {
                return Err(RunError::NoReturn);
            }
        }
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
