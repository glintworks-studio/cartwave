//! Transport + frame-tick scheduling around `Synth` and `Driver`.
//!
//! The song position is a continuous function of emulated CPU time:
//! `pos(cycle) = pos0 + (cycle - cycle0) * ticks_per_cycle`, wrapped at the
//! loop end. So it is sample accurate, and the engine can publish it for any
//! buffer. The driver samples it on frame ticks (every 29780.5 CPU cycles),
//! which is where note events are quantised.
//!
//! BPM -> ticks: 960 ticks per quarter note, so ticks per second =
//! BPM / 60 x 960, and per frame tick = that / 60.0988. At 150 BPM a frame
//! tick is 39.93 ticks, a 1/16 note (240 ticks) is 6.01 frames.

use crate::blep::MAX_FRAMES;
use crate::driver::{Driver, Song, Writes};
use crate::engine6502::compile::FrameTick;
use crate::engine6502::console::{Console, Queued, TimelineTick};
use crate::engine6502::{reg_index, Snapshot, SOUND_REGS};
use crate::samples;
use crate::synth::Synth;
use crate::tables::{CPU_CYCLES_PER_FRAME_X2, CPU_HZ_NTSC};
use crate::tempo;

pub const PPQ: f64 = 960.0;

/// Wraps a song position into the loop `start..end`. Positions before the
/// loop end pass through; past it they continue from the loop start. A loop
/// start at or past the end counts as 0.
pub fn wrap_loop(t: f64, start: f64, end: f64) -> f64 {
    if end <= 0.0 || t < end {
        return t;
    }
    let start = effective_start(start, end);
    // `t >= end > start` here, so the remainder is never negative (no_std: no rem_euclid).
    start + (t - start) % (end - start)
}

/// The loop start a wrap goes to: one at or past the end counts as 0.
fn effective_start(start: f64, end: f64) -> f64 {
    if start < end { start.max(0.0) } else { 0.0 }
}

/// The last whole tick before the loop `start..end` (-1 for a loop from 0):
/// notes start on whole ticks, so `note start > before_loop` is exactly
/// `note start >= loop start`.
fn before_loop(start: f64, end: f64) -> f64 {
    let start = effective_start(start, end);
    let floor = start as u64 as f64; // no_std: no ceil
    if floor < start { floor } else { floor - 1.0 }
}

/// The sound register at `reg_index` `i`.
fn reg_addr(i: usize) -> u16 {
    match i {
        0..=23 => 0x4000 + i as u16,
        24..=27 => 0x9000 + (i - 24) as u16,
        28..=30 => 0xA000 + (i - 28) as u16,
        _ => 0xB000 + (i - 31) as u16,
    }
}

/// Called by `Player::render_with` on the console's clock.
pub trait TickHook {
    /// A frame tick at CPU cycle `cycle` (before the console's own), with
    /// the song positions the driver gets (`prev`: the previous tick's,
    /// `None` after a seek or start; just before the loop start after a loop
    /// wrap). `wrapped` is set on the first tick after a wrap: the position
    /// a note must end after to sound (the loop start: up to a frame before
    /// `pos`), instead of `pos`.
    fn tick(&mut self, rom: &[u8; crate::dmc::ROM_SIZE], cycle: u64, prev: Option<f64>, pos: f64, wrapped: Option<f64>, playing: bool);
    /// The console has rendered `out`, up to (excluding) CPU cycle `end`.
    fn chunk(&mut self, rom: &[u8; crate::dmc::ROM_SIZE], end: u64, out: &mut [f32]);
}

/// The hook that does nothing (plain `render`).
pub struct NoHook;

impl TickHook for NoHook {
    #[inline]
    fn tick(&mut self, _: &[u8; crate::dmc::ROM_SIZE], _: u64, _: Option<f64>, _: f64, _: Option<f64>, _: bool) {}
    #[inline]
    fn chunk(&mut self, _: &[u8; crate::dmc::ROM_SIZE], _: u64, _: &mut [f32]) {}
}

/// `Clone` copies the whole emulator state (the seamless-loop export latches
/// it at the start of the second loop pass and replays every later pass from it).
#[derive(Clone)]
pub struct Player {
    pub synth: Synth,
    pub driver: Driver,
    writes: Writes,
    /// Next frame tick, in half CPU cycles (a frame is 29780.5 cycles).
    next_tick_x2: u64,
    playing: bool,
    bpm: f64,
    /// Playback loops over `loop_start..loop_end` (start 0 = the whole song
    /// up to the end).
    loop_start: f64,
    loop_end: f64,
    /// Position (ticks) at `cycle0`.
    pos0: f64,
    cycle0: u64,
    ticks_per_cycle: f64,
    /// Position at the previous frame tick (`None` after start or seek).
    prev_tick_pos: Option<f64>,
    /// The loop end was moved before the position since that tick: the
    /// position jumped into the loop and didn't come from its end.
    jumped: bool,
    /// Tempo automation: the song's map, while it has one.
    tempo: tempo::Clock,
    /// Our 6502 engine with the song compiled (T49): its register writes
    /// play, each at its cycle, while they equal the driver's
    /// (`engine6502::console`). `None`: the driver's, at the tick.
    pub console: Option<Console>,
    /// The last value written to each sound register (`reg_index`), by the
    /// driver or the engine: what a seek compares the engine's state with.
    regs: [Option<u8>; SOUND_REGS],
}

impl Player {
    pub fn new(sample_rate: f64) -> Self {
        let mut synth = Synth::new(sample_rate);
        let refs = samples::build(&mut synth.rom);
        let mut p = Self {
            synth,
            driver: Driver::new(refs),
            writes: Writes::default(),
            next_tick_x2: 0,
            playing: false,
            bpm: 150.0,
            loop_start: 0.0,
            loop_end: 32.0 * 4.0 * PPQ,
            pos0: 0.0,
            cycle0: 0,
            ticks_per_cycle: 0.0,
            prev_tick_pos: None,
            jumped: false,
            tempo: tempo::Clock::OFF,
            console: None,
            regs: [None; SOUND_REGS],
        };
        p.set_bpm(150.0);
        p
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn bpm(&self) -> f64 {
        self.bpm
    }

    pub fn loop_end(&self) -> f64 {
        self.loop_end
    }

    pub fn loop_start(&self) -> f64 {
        self.loop_start
    }

    fn wrap(&self, t: f64) -> f64 {
        wrap_loop(t, self.loop_start, self.loop_end)
    }

    pub fn position_at(&self, cycle: u64) -> f64 {
        if self.playing {
            if self.tempo.id != 0 {
                return self.mapped_position(cycle);
            }
            self.wrap(self.pos0 + (cycle - self.cycle0) as f64 * self.ticks_per_cycle)
        } else {
            self.pos0
        }
    }

    /// `position_at` under a tempo map. At `cycle0` it is exactly the
    /// position set (a note that starts there isn't a rounding error late).
    #[cold]
    fn mapped_position(&self, cycle: u64) -> f64 {
        if cycle == self.cycle0 {
            return self.pos0;
        }
        self.tempo.position(cycle - self.cycle0).unwrap_or(self.pos0)
    }

    /// Takes the song's tempo map (or its absence) and moves on in it to the
    /// end of what has been rendered. Without a map, before and now, nothing.
    pub fn sync_tempo(&mut self, song: &Song) {
        if song.tempo.id != 0 || self.tempo.id != 0 {
            self.follow_tempo(song);
        }
    }

    #[cold]
    fn follow_tempo(&mut self, song: &Song) {
        if song.tempo.id != self.tempo.id {
            // A new map: it goes on from where the old one is.
            self.rebase();
            self.tempo.id = song.tempo.id;
        }
        if self.tempo.id != 0 && self.playing {
            self.tempo.advance(&song.tempo, self.pos0, self.synth.cycle - self.cycle0, (self.loop_start, self.loop_end));
        }
    }

    /// Song position at the end of what has been rendered.
    pub fn position(&self) -> f64 {
        self.position_at(self.synth.cycle)
    }

    /// Song ticks per output sample at the current tempo.
    pub fn ticks_per_sample(&self) -> f64 {
        match self.tempo.tpc() {
            Some(tpc) if self.tempo.id != 0 => tpc * CPU_HZ_NTSC / self.synth.sample_rate(),
            _ => self.bpm / 60.0 * PPQ / self.synth.sample_rate(),
        }
    }

    fn rebase(&mut self) {
        self.pos0 = self.position();
        self.cycle0 = self.synth.cycle;
        self.tempo.moved();
    }

    pub fn set_bpm(&mut self, bpm: f64) {
        self.rebase();
        self.bpm = bpm;
        self.ticks_per_cycle = bpm / 60.0 * PPQ / CPU_HZ_NTSC;
    }

    pub fn set_loop_end(&mut self, ticks: f64) {
        self.rebase();
        self.loop_end = ticks.max(PPQ);
        let pos = self.wrap(self.pos0);
        self.jumped |= pos != self.pos0;
        self.pos0 = pos;
    }

    /// Loop start (ticks). Takes effect at the next wrap; a start at or past
    /// the loop end is ignored by the wrap (it falls back to 0).
    pub fn set_loop_start(&mut self, ticks: f64) {
        self.rebase();
        self.loop_start = ticks.max(0.0);
    }

    pub fn play(&mut self) {
        if !self.playing {
            self.rebase();
            self.playing = true;
            self.prev_tick_pos = None;
            // No audition during playback.
            self.driver.preview = [None; crate::driver::LANES];
        }
    }

    /// Stops in place; notes are released at the next frame tick.
    pub fn stop(&mut self) {
        self.rebase();
        self.playing = false;
    }

    pub fn seek(&mut self, ticks: f64) {
        self.pos0 = self.wrap(ticks.max(0.0));
        self.cycle0 = self.synth.cycle;
        self.prev_tick_pos = None;
        self.tempo.moved();
    }

    pub fn set_vrc6(&mut self, on: bool) {
        self.synth.set_vrc6(on);
        self.driver.vrc6 = on;
    }

    /// The (previous, current) song positions the next frame tick sees, and
    /// on the first one after a loop wrap the position a note must end after
    /// to sound (`TickHook::tick`).
    fn tick_positions(&self) -> (Option<f64>, f64, Option<f64>) {
        let pos = self.position();
        match self.prev_tick_pos {
            // Wrapped at the loop end: everything from the loop start on
            // counts as new, nothing before it (it may have ended long ago).
            // A note that runs across the loop start and ends before this
            // tick still gets its frame, unless a moved loop end put the
            // position past it.
            Some(p) if pos < p => {
                let start = effective_start(self.loop_start, self.loop_end);
                let from = if self.jumped { pos } else { start.min(pos) };
                (Some(before_loop(self.loop_start, self.loop_end)), pos, Some(from))
            }
            p => (p, pos, None),
        }
    }

    /// The next frame tick's positions: the console's timeline's while it
    /// has one queued and the transport plays (live playback, T49b: the
    /// compiled ticks exactly; the clock follows them), else the clock's.
    fn next_positions(&mut self, cycle: u64) -> (Option<f64>, f64, Option<f64>) {
        let queued = match self.console.as_mut() {
            Some(c) if self.playing => c.pop_tick(),
            _ => None,
        };
        let Some(q) = queued else { return self.tick_positions() };
        if q.back {
            self.loop_back(q);
        }
        // The clock goes on from this tick (and from here if the timeline ends).
        self.pos0 = q.tick.pos;
        self.cycle0 = cycle;
        self.jumped = false;
        self.tempo.moved();
        (q.tick.prev, q.tick.pos, q.tick.wrapped)
    }

    /// The song's loop goes back to frame `q.frame`: the console and the
    /// driver take the state they had before it (the loop point).
    #[cold]
    fn loop_back(&mut self, q: Queued) {
        let Some(c) = self.console.as_mut() else { return };
        let Some(lp) = c.loop_point.as_ref() else { return };
        let snap = lp.engine;
        self.driver.take_play_state(&lp.driver);
        if c.join(q.frame, Some(&snap)) {
            let regs = c.regs();
            self.write_changed(&regs);
        }
    }

    /// Writes every register in `regs` whose value differs from the last
    /// one written (`None`: leave it).
    fn write_changed(&mut self, regs: &[Option<u8>; SOUND_REGS]) {
        for (i, v) in regs.iter().enumerate() {
            if let Some(v) = *v {
                if self.regs[i] != Some(v) {
                    self.write(reg_addr(i), v);
                }
            }
        }
    }

    fn write(&mut self, a: u16, v: u8) {
        if let Some(i) = reg_index(a) {
            self.regs[i] = Some(v);
        }
        self.synth.write(a, v);
    }

    /// Seeking (spec §6.1, T49b): the console and the driver take the state
    /// of a run from the song's start just before compiled frame `k`, from
    /// `from` (the engine's snapshot before frame `f` and the driver's state
    /// then; `None`: power-on, frame 0), each running silently over `ticks`
    /// (the frames from `f` to `k`); the APU's registers take the engine's
    /// values where they differ. The next frame tick should be frame `k`'s.
    /// Returns whether the engine runs. Bounded work, no allocation.
    pub fn join_console(&mut self, song: &Song, k: usize, from: (Option<&Snapshot>, &Driver), ticks: &[TimelineTick]) -> bool {
        let Some(c) = self.console.as_mut() else { return false };
        self.driver.take_play_state(from.1);
        // The silent run isn't heard: the frame-tick and note-on counters
        // (the UI's channel lights) don't count it.
        let (ticks_run, note_ons) = (self.driver.ticks, self.driver.note_ons);
        for t in ticks {
            let f = t.frame_tick();
            self.writes.clear();
            self.driver.tick_from(song, f.prev, f.pos, f.from, true, &mut self.writes);
        }
        (self.driver.ticks, self.driver.note_ons) = (ticks_run, note_ons);
        self.writes.clear();
        if !c.join(k, from.0) {
            return false;
        }
        let regs = c.regs();
        self.write_changed(&regs);
        true
    }

    fn frame_tick(&mut self, song: &Song, cycle: u64, (prev, pos, wrapped): (Option<f64>, f64, Option<f64>)) {
        self.jumped = false;
        self.writes.clear();
        let from = wrapped.unwrap_or(pos);
        self.driver.tick_from(song, prev, pos, from, self.playing, &mut self.writes);
        let engine = match self.console.as_mut() {
            Some(c) => c.tick(&FrameTick { prev, pos, from, playing: self.playing }, self.writes.as_slice(), cycle),
            None => false,
        };
        for i in 0..self.writes.len() {
            let (a, v) = self.writes.as_slice()[i];
            if !(engine && self.console.as_ref().is_some_and(|c| c.covers(a))) {
                self.write(a, v);
            }
        }
        self.prev_tick_pos = if self.playing { Some(pos) } else { None };
    }

    /// Renders mono samples, running frame ticks at their exact cycles.
    pub fn render(&mut self, song: &Song, out: &mut [f32]) {
        self.render_with(song, out, &mut NoHook);
    }

    /// `render`, telling `hook` about every frame tick (just before the
    /// console's, with the positions its driver gets) and every rendered
    /// chunk: the studio voices run on the console's clock this way. With a
    /// hook that does nothing this is exactly `render`.
    pub fn render_with<H: TickHook>(&mut self, song: &Song, out: &mut [f32], hook: &mut H) {
        for chunk in out.chunks_mut(MAX_FRAMES) {
            let end = self.synth.cycle_for_samples(chunk.len());
            while self.next_tick_x2 / 2 < end {
                let t = self.next_tick_x2 / 2;
                self.engine_writes_until(t);
                self.synth.run_until(t);
                self.sync_tempo(song);
                let (prev, pos, wrapped) = self.next_positions(t);
                hook.tick(&self.synth.rom, t, prev, pos, wrapped, self.playing);
                self.frame_tick(song, t, (prev, pos, wrapped));
                self.next_tick_x2 += CPU_CYCLES_PER_FRAME_X2;
            }
            self.engine_writes_until(end);
            self.synth.render(chunk);
            self.sync_tempo(song);
            hook.chunk(&self.synth.rom, end, chunk);
        }
    }

    /// Plays the engine's queued writes made before CPU cycle `end`, each at
    /// its cycle.
    fn engine_writes_until(&mut self, end: u64) {
        if let Some(c) = self.console.as_mut() {
            while let Some((at, a, v)) = c.next_before(end) {
                self.synth.run_until(at);
                if let Some(i) = reg_index(a) {
                    self.regs[i] = Some(v);
                }
                self.synth.write(a, v);
            }
        }
    }

    /// The register writes of the last frame tick, in order (read-only: the
    /// authenticity A/B pass logs them, Batch 4c §4).
    pub fn tick_writes(&self) -> &[(u16, u8)] {
        self.writes.as_slice()
    }

    /// The last value written to each sound register (`engine6502::reg_index`).
    pub fn regs(&self) -> &[Option<u8>; SOUND_REGS] {
        &self.regs
    }

    /// CPU cycle of the next frame tick (for tests and latency accounting).
    pub fn next_tick_cycle(&self) -> u64 {
        self.next_tick_x2 / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::{Note, LANES};
    use std::boxed::Box;
    use std::vec;

    #[test]
    fn frame_ticks_at_60_0988_hz() {
        let mut p = Box::new(Player::new(48_000.0));
        let mut buf = vec![0f32; 480];
        // 10 s of audio.
        for _ in 0..1000 {
            p.render(&Song::EMPTY, &mut buf);
        }
        // Ticks at 0, 29780.5, ... up to the rendered cycle.
        let secs = p.synth.cycle as f64 / CPU_HZ_NTSC;
        assert!((secs - 10.0).abs() < 1e-3);
        let expect = (p.synth.cycle as f64 / 29780.5).ceil() as u64;
        assert_eq!(p.driver.ticks, expect);
        assert!((p.driver.ticks as f64 / secs - 60.0988).abs() < 0.2);
    }

    #[test]
    fn position_is_sample_accurate_and_wraps() {
        let mut p = Box::new(Player::new(48_000.0));
        p.set_bpm(120.0);
        p.play();
        let mut buf = vec![0f32; 4800];
        p.render(&Song::EMPTY, &mut buf); // 0.1 s
        // 120 BPM = 1920 ticks/s -> 192 ticks.
        assert!((p.position() - 192.0).abs() < 0.05, "{}", p.position());
        p.set_loop_end(960.0);
        for _ in 0..5 {
            p.render(&Song::EMPTY, &mut buf);
        }
        // 0.6 s -> 1152 ticks -> wraps to 192.
        assert!((p.position() - 192.0).abs() < 0.05, "{}", p.position());
    }

    #[test]
    fn loop_range() {
        assert_eq!(wrap_loop(500.0, 0.0, 1000.0), 500.0);
        assert_eq!(wrap_loop(1200.0, 0.0, 1000.0), 200.0);
        assert_eq!(wrap_loop(1200.0, 800.0, 1000.0), 800.0);
        assert_eq!(wrap_loop(1100.0, 800.0, 1000.0), 900.0);
        assert_eq!(wrap_loop(1100.0, 2000.0, 1000.0), 100.0, "bad start: whole song");
        let mut p = Box::new(Player::new(48_000.0));
        p.set_bpm(120.0); // 1920 ticks/s
        p.set_loop_start(960.0);
        p.set_loop_end(1920.0);
        p.seek(1800.0);
        p.play();
        let mut buf = vec![0f32; 4800]; // 0.1 s = 192 ticks -> 1992 -> 960 + 72
        p.render(&Song::EMPTY, &mut buf);
        assert!((p.position() - 1032.0).abs() < 0.05, "{}", p.position());
    }

    /// B7: a loop wrap starts the notes from the loop start on (also one
    /// shorter than a frame, exactly there), and never replays one that ended
    /// before it.
    #[test]
    fn a_loop_wrap_with_a_late_start_replays_no_ended_note() {
        let mut p = Box::new(Player::new(48_000.0));
        p.set_bpm(150.0); // 2400 ticks/s: the loop is 0.4 s
        p.set_loop_start(960.0);
        p.set_loop_end(1920.0);
        let ended = [Note::new(480, 600, 69)];
        let at_start = [Note::new(960, 970, 69)];
        let mut lanes: [&[Note]; LANES] = [&[]; LANES];
        lanes[0] = &ended;
        lanes[1] = &at_start;
        let song = Song::plain(lanes);
        p.seek(960.0);
        p.play();
        let mut buf = vec![0f32; 480];
        // 1.4 s: passes 1 to 3 and half of pass 4.
        for _ in 0..140 {
            p.render(&song, &mut buf);
        }
        assert_eq!(p.driver.note_ons[1], 4, "the note at the loop start plays in every pass");
        assert_eq!(p.driver.note_ons[0], 0, "the note that ended before the loop start never plays");
    }

    /// Plays `notes` on the first lane from the loop start for `secs` at 150
    /// BPM over `start..end` and returns (note-ons, frames with a note).
    fn loop_lane(notes: &[Note], start: f64, end: f64, secs: f64) -> (u32, u32) {
        let mut p = Box::new(Player::new(48_000.0));
        p.set_bpm(150.0);
        p.set_loop_start(start);
        p.set_loop_end(end);
        let mut lanes: [&[Note]; LANES] = [&[]; LANES];
        lanes[0] = notes;
        let song = Song::plain(lanes);
        p.seek(start);
        p.play();
        let mut frames = 0;
        let mut buf = [0f32; 64];
        let mut next = p.next_tick_cycle();
        for _ in 0..(secs * 750.0) as usize {
            p.render(&song, &mut buf);
            if p.next_tick_cycle() != next {
                next = p.next_tick_cycle();
                frames += p.driver.lane_note(0).is_some() as u32;
            }
        }
        (p.driver.note_ons[0], frames)
    }

    /// B7: a note that runs across the loop start sounds at every wrap,
    /// however little of it is left: for one frame if that is less than one.
    #[test]
    fn a_loop_wrap_drops_no_note_with_less_than_a_frame_left() {
        // 4.3 s: the start and ten wraps. A frame is 39.93 ticks; the first
        // tick of the passes of this loop falls 1.5 to 36.7 ticks after its start.
        for left in [1, 10, 20, 30, 39, 40, 60] {
            let (ons, frames) = loop_lane(&[Note::new(480, 960 + left, 69)], 960.0, 1936.0, 4.3);
            assert_eq!(ons, 11, "{left} ticks left: in every pass");
            if left < 40 {
                assert_eq!(frames, 11, "{left} ticks left: one frame a pass");
            }
        }
    }

    /// B7: one that ended at or before the loop start never plays, also with
    /// a loop start between two ticks.
    #[test]
    fn a_loop_wrap_replays_no_note_that_ended_at_the_loop_start() {
        for end in [600, 959, 960] {
            assert_eq!(loop_lane(&[Note::new(480, end, 69)], 960.0, 1936.0, 4.3), (0, 0), "ended at {end}");
        }
        assert_eq!(loop_lane(&[Note::new(480, 960, 69)], 960.5, 1936.5, 4.3), (0, 0));
        assert_eq!(loop_lane(&[Note::new(480, 961, 69)], 960.5, 1936.5, 4.3).0, 11);
    }

    /// B7: moving the loop end before the playhead jumps into the loop; a
    /// note that ended before the place it lands on stays silent.
    #[test]
    fn moving_the_loop_end_replays_no_note_across_the_loop_start() {
        let mut p = Box::new(Player::new(48_000.0));
        p.set_bpm(150.0);
        p.set_loop_start(960.0);
        p.set_loop_end(9600.0);
        let notes = [Note::new(480, 970, 69)];
        let mut lanes: [&[Note]; LANES] = [&[]; LANES];
        lanes[0] = &notes;
        let song = Song::plain(lanes);
        p.seek(3400.0);
        p.play();
        let mut buf = [0f32; 480];
        for _ in 0..4 {
            p.render(&song, &mut buf);
        }
        p.set_loop_end(1920.0); // lands around 1576
        for _ in 0..5 {
            p.render(&song, &mut buf);
        }
        assert!(p.position() > 1500.0 && p.position() < 1920.0, "{}", p.position());
        assert_eq!(p.driver.note_ons[0], 0);
    }

    #[test]
    fn note_starts_quantised_to_frame_ticks() {
        let mut p = Box::new(Player::new(48_000.0));
        p.set_bpm(150.0);
        // A pulse note at 1 beat (960 ticks = 0.4 s at 150 BPM).
        let notes = [Note::new(960, 1920, 69)];
        let mut lanes: [&[Note]; LANES] = [&[]; LANES];
        lanes[0] = &notes;
        let song = Song::plain(lanes);
        p.play();
        let mut buf = vec![0f32; 48];
        let mut on_at = None;
        for i in 0..2000 {
            p.render(&song, &mut buf);
            if on_at.is_none() && p.driver.note_ons[0] == 1 {
                on_at = Some(i);
            }
        }
        // The note-on happens at the first frame tick at or after 0.4 s.
        let first_tick = (0.4 * CPU_HZ_NTSC / 29780.5).ceil() * 29780.5 / CPU_HZ_NTSC;
        let at = on_at.unwrap() as f64 * 48.0 / 48_000.0;
        assert!(at <= first_tick + 0.001 && at >= first_tick - 0.002, "{at} vs {first_tick}");
    }
}
