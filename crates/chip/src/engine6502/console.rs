//! "Editor = export" (T49, phase A spec §4, §6): the console's registers
//! written by our 6502 engine, at the cycle within the frame the 6502 makes
//! each write, as on hardware (the Rust driver writes a frame's registers
//! all at the frame tick).
//!
//! A [`Console`] holds the engine (its build and a song compiled over the
//! frame ticks the player will make: `compile`) on our 6502 core. The
//! player ([`crate::player::Player`]) hands it each frame tick with the
//! driver's writes for that tick:
//!
//! - the tick the song was compiled from (its first) starts the engine:
//!   power-on, INIT, then PLAY;
//! - every tick after it runs PLAY once. When the engine's writes equal the
//!   driver's (register, value, order: what T47 to T59 prove for every
//!   corpus song), the engine's are the ones played, each at its cycle;
//! - past the compiled frames the engine plays on as the exported file does
//!   (its loop, or its streams ended: nothing more to write), still
//!   compared with the driver frame by frame (T52b);
//! - anything else (a tick the song wasn't compiled for: a seek, a stop, an
//!   edit, a tempo change, a preview, an engine error, writes that differ
//!   from the driver's) leaves the engine until the next start, and the
//!   driver's writes play at the tick, as before. Per frame both write the
//!   same values, so the registers stay the same across that switch.
//!
//! Bounded work per frame tick: one PLAY (≤ `MAX_CALL_CYCLES` emulated
//! cycles, a few thousand in practice: spec §6.3) and a compare of at most
//! `MAX_WRITES` writes. No allocation.

use super::compile::FrameTick;
use super::{engine::Engine, frame_cycle, Machine, Snapshot, MAX_WRITES, SOUND_REGS};
use crate::driver::Driver;

/// The most writes one frame can make (INIT and PLAY on the first).
const FRAME_WRITES: usize = 2 * MAX_WRITES;

/// Writes made by the engine and not yet played: (CPU cycle, register, value).
#[derive(Clone)]
struct Pending {
    buf: [(u64, u16, u8); FRAME_WRITES],
    head: usize,
    len: usize,
}

/// What the engine did, for the report and the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConsoleStats {
    /// Frame ticks whose writes the engine made.
    pub engine_frames: u64,
    /// Frame ticks the driver's writes played (the engine not running).
    pub driver_frames: u64,
    /// Times the engine stopped because its writes differed from the driver's.
    pub differed: u32,
    /// Emulated 6502 cycles run (INIT and PLAY, DMC stalls included).
    pub cycles: u64,
    /// The most cycles one PLAY ran.
    pub peak: u32,
    /// INIT's cycles (the last start's).
    pub init: u32,
    /// The latest write, in cycles after its frame tick.
    pub max_offset: u32,
    /// Writes the engine played, and their cycles after the tick summed.
    pub writes: u64,
    pub offset_sum: u64,
    /// Writes by cycles after the tick, in steps of [`HIST_STEP`] (≈ 18 µs;
    /// the last step holds everything later).
    pub hist: [u32; HIST_STEPS],
    /// The most writes one frame tick played.
    pub peak_writes: u32,
}

/// The write-time histogram's step, in CPU cycles, and its steps.
pub const HIST_STEP: u32 = 32;
pub const HIST_STEPS: usize = 256;

impl Default for ConsoleStats {
    fn default() -> Self {
        Self { engine_frames: 0, driver_frames: 0, differed: 0, cycles: 0, peak: 0, init: 0, max_offset: 0, writes: 0, offset_sum: 0, hist: [0; HIST_STEPS], peak_writes: 0 }
    }
}

/// One frame tick of a traced run, as the player's clock gave it
/// (`player::TickHook::tick`): live playback (T49b) replays these, so the
/// player's ticks are the compiled ones exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimelineTick {
    pub prev: Option<f64>,
    pub pos: f64,
    pub wrapped: Option<f64>,
}

impl TimelineTick {
    /// The tick as the compiler and the console see it (while playing).
    pub fn frame_tick(&self) -> FrameTick {
        FrameTick { prev: self.prev, pos: self.pos, from: self.wrapped.unwrap_or(self.pos), playing: true }
    }
}

/// A queued timeline tick: compiled frame `frame`'s; `back`: the loop goes
/// back to it (the console and the driver take the loop point's state first).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Queued {
    pub tick: TimelineTick,
    pub frame: usize,
    pub back: bool,
}

/// The timeline ticks queued ahead of the player (more than one callback's).
pub const QUEUE: usize = 16;

/// The state before the frame the song's loop goes back to (the first after
/// the first wrap): the engine's snapshot and the driver's.
#[derive(Clone)]
pub struct LoopPoint {
    pub engine: Snapshot,
    pub driver: Driver,
}

/// Our engine with a compiled song, playing on the console's clock.
#[derive(Clone)]
pub struct Console {
    machine: Machine,
    init: u16,
    play: u16,
    /// The registers the engine writes: the APU's, and the VRC6's for the
    /// VRC6 build. The driver's writes to any other (the VRC6's $9003 at
    /// power-up in a 2A03 song) still play at the tick.
    vrc6: bool,
    /// The tick the song was compiled from.
    first: FrameTick,
    /// Frames compiled (a seek joins only these; the ticks after them play
    /// on as the file does).
    frames: usize,
    /// The next frame PLAY runs for; `None`: not running.
    next: Option<usize>,
    /// This frame's writes: (cycles after the frame tick, register, value).
    frame: [(u32, u16, u8); FRAME_WRITES],
    n: usize,
    pending: Pending,
    pub stats: ConsoleStats,
    /// Live playback (T49b): the compiled frames' ticks queued for the
    /// player, which plays them instead of its clock's while it has any.
    queue: [Queued; QUEUE],
    q_head: usize,
    q_len: usize,
    /// Where the song's loop goes back to, after the last compiled frame.
    pub loop_point: Option<LoopPoint>,
}

impl Console {
    /// `engine` with `song` (compiled by `compile::compile_around` over
    /// `frames` ticks from the tick `first`: its bytes from `engine.song`)
    /// loaded.
    pub fn new(engine: &Engine, song: &[u8], first: FrameTick, frames: usize) -> Self {
        Self {
            machine: Machine::new(engine, song),
            init: engine.init,
            play: engine.play,
            vrc6: engine.vrc6,
            first,
            frames,
            next: None,
            frame: [(0, 0, 0); FRAME_WRITES],
            n: 0,
            pending: Pending { buf: [(0, 0, 0); FRAME_WRITES], head: 0, len: 0 },
            stats: ConsoleStats::default(),
            queue: [Queued { tick: TimelineTick { prev: None, pos: 0.0, wrapped: None }, frame: 0, back: false }; QUEUE],
            q_head: 0,
            q_len: 0,
            loop_point: None,
        }
    }

    /// Frames compiled.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The frame PLAY runs next, while the engine is running.
    pub fn next_frame(&self) -> Option<usize> {
        self.next
    }

    /// Room left in the timeline queue.
    pub fn queue_room(&self) -> usize {
        QUEUE - self.q_len
    }

    /// The next queued timeline tick's frame, if any.
    pub fn queued_frame(&self) -> Option<usize> {
        (self.q_len > 0).then(|| self.queue[self.q_head].frame)
    }

    /// Queues a timeline tick (dropped when full).
    pub fn push_tick(&mut self, q: Queued) {
        if self.q_len < QUEUE {
            self.queue[(self.q_head + self.q_len) % QUEUE] = q;
            self.q_len += 1;
        }
    }

    /// Takes the next timeline tick.
    pub fn pop_tick(&mut self) -> Option<Queued> {
        if self.q_len == 0 {
            return None;
        }
        let q = self.queue[self.q_head];
        self.q_head = (self.q_head + 1) % QUEUE;
        self.q_len -= 1;
        Some(q)
    }

    /// Drops the queued timeline ticks (a stop, a tempo or loop change: the
    /// player's own clock goes on from the last one played).
    pub fn clear_ticks(&mut self) {
        self.q_len = 0;
    }

    /// Seeking (spec §6.1, T49b): the engine takes the state a run from the
    /// song's start has just before frame `k`, from snapshot `from` (`None`:
    /// power-on, INIT on frame 0) and PLAY run silently over the frames in
    /// between; frame `k`'s PLAY runs at the next tick. The engine stops (the
    /// driver plays) if `k` is past the compiled frames or the engine fails.
    /// Bounded work: `k - from.frame` PLAYs. No allocation.
    pub fn join(&mut self, k: usize, from: Option<&Snapshot>) -> bool {
        let f0 = match from {
            Some(s) if s.frame <= k && s.frame > 0 => {
                self.machine.reset();
                self.machine.restore(s);
                self.machine.cpu.cycle = frame_cycle(s.frame);
                s.frame
            }
            _ => {
                self.machine.reset();
                0
            }
        };
        self.next = None;
        self.pending.len = 0;
        if k >= self.frames {
            return false;
        }
        for f in f0..k {
            if !self.run(f) {
                return false;
            }
        }
        self.n = 0;
        self.next = Some(k);
        true
    }

    /// The engine's writes on the frame it played last: (register, value).
    pub fn frame_writes(&self) -> impl Iterator<Item = (u16, u8)> + '_ {
        self.frame[..self.n].iter().map(|w| (w.1, w.2))
    }

    /// The engine's state before its next frame (the snapshot a seek loads).
    pub fn snapshot(&self) -> Snapshot {
        self.machine.snapshot(self.next.unwrap_or(0))
    }

    /// The last value the engine wrote to each sound register
    /// (`engine6502::reg_index`): what the APU must hold for the engine's
    /// next writes to be a run's from the start.
    pub fn regs(&self) -> [Option<u8>; SOUND_REGS] {
        self.machine.regs()
    }

    /// Whether the engine writes `addr` (else the driver's write to it plays).
    pub fn covers(&self, addr: u16) -> bool {
        match addr {
            0x4000..=0x4017 => true,
            _ => self.vrc6 && super::is_sound_reg(addr),
        }
    }

    /// Whether the engine is running (the last tick was its).
    pub fn running(&self) -> bool {
        self.next.is_some()
    }

    /// One frame tick `t` at CPU cycle `cycle`, the driver's writes for it in
    /// `driver`. Returns whether the engine's writes play this frame (queued
    /// for [`Console::play_until`]); if not, the driver's play at the tick.
    pub fn tick(&mut self, t: &FrameTick, driver: &[(u16, u8)], cycle: u64) -> bool {
        if *t == self.first {
            self.machine.reset();
            self.next = Some(0);
        }
        let ok = match self.next {
            Some(k) => self.run(k) && self.same(driver),
            None => false,
        };
        if !ok {
            if self.next.is_some() {
                self.stats.differed += 1;
            }
            self.next = None;
            self.stats.driver_frames += 1;
            return false;
        }
        self.next = self.next.map(|k| k + 1);
        self.stats.engine_frames += 1;
        self.stats.peak_writes = self.stats.peak_writes.max(self.n as u32);
        for &(off, a, v) in &self.frame[..self.n] {
            let st = &mut self.stats;
            st.max_offset = st.max_offset.max(off);
            st.writes += 1;
            st.offset_sum += off as u64;
            st.hist[((off / HIST_STEP) as usize).min(HIST_STEPS - 1)] += 1;
            let p = &mut self.pending;
            // Cannot overflow: a frame's writes are played before the next
            // tick (they all land within a frame, `play_until`).
            if p.len < FRAME_WRITES {
                p.buf[(p.head + p.len) % FRAME_WRITES] = (cycle + off as u64, a, v);
                p.len += 1;
            }
        }
        true
    }

    /// Frame `k`'s engine call(s) into `self.frame`; `false` on an engine error.
    fn run(&mut self, k: usize) -> bool {
        self.n = 0;
        let at = frame_cycle(k);
        let mut cycles = 0;
        if k == 0 {
            if !self.call(self.init, at, &mut cycles) {
                return false;
            }
            self.stats.init = cycles;
            self.stats.cycles += cycles as u64;
            cycles = 0;
        }
        self.machine.wait_until(at);
        let ok = self.call(self.play, at, &mut cycles);
        self.stats.cycles += cycles as u64;
        self.stats.peak = self.stats.peak.max(cycles);
        ok
    }

    fn call(&mut self, addr: u16, at: u64, cycles: &mut u32) -> bool {
        let start = self.machine.cpu.cycle.max(at);
        self.machine.wait_until(start);
        let Ok(c) = self.machine.call(addr, 0, 0) else { return false };
        *cycles += c.cycles;
        let base = (start - at) as u32;
        for &(a, v, off) in self.machine.writes() {
            if self.n < FRAME_WRITES {
                self.frame[self.n] = (base + off, a, v);
                self.n += 1;
            }
        }
        true
    }

    /// The engine's writes equal the driver's on the registers it writes.
    fn same(&self, driver: &[(u16, u8)]) -> bool {
        let mut mine = self.frame[..self.n].iter().map(|w| (w.1, w.2));
        let mut theirs = driver.iter().copied().filter(|w| self.covers(w.0));
        loop {
            match (mine.next(), theirs.next()) {
                (None, None) => return true,
                (a, b) if a == b => {}
                _ => return false,
            }
        }
    }

    /// The next queued write before CPU cycle `end`, taken from the queue.
    pub fn next_before(&mut self, end: u64) -> Option<(u64, u16, u8)> {
        let p = &mut self.pending;
        if p.len == 0 || p.buf[p.head].0 >= end {
            return None;
        }
        let w = p.buf[p.head];
        p.head = (p.head + 1) % FRAME_WRITES;
        p.len -= 1;
        Some(w)
    }
}
