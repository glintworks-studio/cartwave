//! Builds the console's 6502 engine for a player about to play (T49,
//! "editor = export"; `chip::engine6502::console`). Not on the audio thread:
//! it traces the player's frame ticks on a copy and compiles the song.

use chip::driver::Song;
use chip::engine6502::compile::{compile, uses_vrc6, CompileError, FrameTick, Input};
use chip::engine6502::console::Console;
use chip::engine6502::{engine, trace_player};
use chip::player::{Player, TickHook};

/// Our engine with `song` compiled over the next `frames` frame ticks
/// `player` will make (set up and started as it will play: its tempo, loop,
/// channel controls, mute and solo), the transport stopped after
/// `stop_at` output samples if given. The player plays
/// through it from its next tick when given it (`Player::console`). Refused
/// for a song with no console notes.
pub fn build(player: &Player, song: &Song, frames: usize, stop_at: Option<usize>) -> Result<Console, CompileError> {
    // No console notes: nothing for the engine to play (the studio tracks
    // of a console project keep their sound, power-up writes and all).
    if song.lanes.iter().all(|l| l.is_empty()) {
        return Err(CompileError::Unsupported("no console notes"));
    }
    let mut p = Box::new(player.clone());
    p.console = None;
    let mut ticks: Vec<FrameTick> = Vec::with_capacity(frames);
    match stop_at {
        None => trace_player(&mut p, song, frames, |t, _| ticks.push(*t)),
        Some(at) => trace_stopping(&mut p, song, frames, at, &mut ticks),
    }
    let d = &player.driver;
    let inp = Input { song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let eng = engine::build_for(uses_vrc6(&inp));
    let mut data = vec![0u8; 0x10000 - eng.song as usize];
    let stats = compile(&inp, &ticks, eng.song, &mut data)?;
    let first = *ticks.first().ok_or(CompileError::Unsupported("no frames"))?;
    Ok(Console::new(&eng, &data[..stats.bytes], first, ticks.len()))
}

/// `trace_player`, stopping the transport after `stop_at` samples.
fn trace_stopping(p: &mut Player, song: &Song, frames: usize, stop_at: usize, ticks: &mut Vec<FrameTick>) {
    struct Hook<'a>(&'a mut Vec<FrameTick>);
    impl TickHook for Hook<'_> {
        fn tick(&mut self, _: &[u8; chip::dmc::ROM_SIZE], _: u64, prev: Option<f64>, pos: f64, wrapped: Option<f64>, playing: bool) {
            self.0.push(FrameTick { prev, pos, from: wrapped.unwrap_or(pos), playing });
        }
        fn chunk(&mut self, _: &[u8; chip::dmc::ROM_SIZE], _: u64, _: &mut [f32]) {}
    }
    let mut buf = [0f32; 64];
    let mut done = 0;
    while ticks.len() < frames {
        if done == stop_at {
            p.stop();
        }
        // Up to the stop exactly (T49b: the game export stops on any sample).
        let n = if done < stop_at { (stop_at - done).min(buf.len()) } else { buf.len() };
        p.render_with(song, &mut buf[..n], &mut Hook(ticks));
        done += n;
    }
    ticks.truncate(frames);
}

// ───────────────────────── live playback (T49b) ─────────────────────────

use chip::driver::{Driver, Params};
use chip::engine6502::console::{LoopPoint, TimelineTick};
use chip::engine6502::Snapshot;

/// A snapshot every this many frames (spec §6.1 says every 4 bars; a fixed
/// number of frames bounds the silent run a seek makes on the audio thread
/// at any tempo: at most `SNAP_EVERY - 1` PLAYs, about 0.1 ms).
pub const SNAP_EVERY: usize = 32;

/// The most frames a live console is compiled for (10 minutes).
pub const MAX_FRAMES: usize = 36_000;

/// The state of a run from the song's start just before frame `frame`:
/// the engine's (`None`: power-on, frame 0) and the driver's.
#[derive(Clone)]
pub struct Snap {
    pub frame: usize,
    pub engine: Option<Snapshot>,
    pub driver: Driver,
}

/// What a live console was built for: a run from the song's start with
/// these controls. The audio thread uses it only while its player has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setup {
    pub bpm: f64,
    pub loop_start: f64,
    pub loop_end: f64,
    pub tempo_id: u64,
    pub params: Params,
    pub mute: u8,
    pub solo: u8,
    pub vrc6: bool,
}

impl Setup {
    pub fn of(p: &Player, song: &Song) -> Self {
        let d = &p.driver;
        Self { bpm: p.bpm(), loop_start: p.loop_start(), loop_end: p.loop_end(), tempo_id: song.tempo.id, params: d.params, mute: d.mute, solo: d.solo, vrc6: d.vrc6 }
    }
}

/// Live editor playback through our 6502 engine (T49b): the console with
/// the song compiled over a run from its start (the intro, the first loop
/// pass and the second, as the loop export renders them), the run's frame
/// ticks (the timeline the player then follows), and the snapshots a seek
/// starts from. Built off the audio thread ([`build_live`]); the audio
/// thread takes it with `Command::Console` and gives the old one back as
/// garbage.
pub struct Live {
    /// Moved into the player on arrival (the old player's comes back here).
    pub console: Option<Console>,
    pub ticks: Box<[TimelineTick]>,
    /// Every `SNAP_EVERY` frames from 0, and the loop's frame.
    pub snaps: Box<[Snap]>,
    /// The first frame after the first loop wrap: where the song's loop goes
    /// back to after the last frame (`None`: no wrap in the run).
    pub loop_frame: Option<usize>,
    /// The song snapshot's version it was compiled from.
    pub version: u64,
    pub setup: Setup,
    /// Identifies the timeline (a hash of the ticks): a new console with the
    /// same one carries on at the same frame.
    pub timeline_id: u64,
    /// The compiler's statistics.
    pub stats: chip::engine6502::compile::Stats,
}

impl Live {
    /// The frame a playback starting at song position `pos` joins: the
    /// first of the first pass (intro included) at or after `pos`.
    pub fn frame_at(&self, pos: f64) -> Option<usize> {
        let end = self.loop_frame.unwrap_or(self.ticks.len());
        let k = self.ticks[..end].partition_point(|t| t.pos < pos);
        (k < end).then_some(k)
    }

    /// The last snapshot at or before frame `k`.
    pub fn snap_before(&self, k: usize) -> &Snap {
        let i = self.snaps.partition_point(|s| s.frame <= k);
        &self.snaps[i.max(1) - 1]
    }
}

/// Builds the live console for `song` (version `version`), played by a
/// player set up like `player` (its tempo, loop and controls) and started
/// from the top (a fresh player, as the offline renders start it). Not on
/// the audio thread. The run ends at the second loop wrap or after
/// `max_frames` (at most `MAX_FRAMES`). Refused for a song with no console
/// notes, or one the compiler refuses.
pub fn build_live(player: &Player, song: &Song, version: u64, max_frames: usize) -> Result<Box<Live>, CompileError> {
    if song.lanes.iter().all(|l| l.is_empty()) {
        return Err(CompileError::Unsupported("no console notes"));
    }
    let setup = Setup::of(player, song);
    let mut p = Box::new(player.clone());
    p.console = None;
    // The run: every tick until the second loop wrap (exclusive), with the
    // driver's state before each snapshot frame.
    struct Hook(Option<TimelineTick>);
    impl TickHook for Hook {
        fn tick(&mut self, _: &[u8; chip::dmc::ROM_SIZE], _: u64, prev: Option<f64>, pos: f64, wrapped: Option<f64>, _: bool) {
            self.0 = Some(TimelineTick { prev, pos, wrapped });
        }
        fn chunk(&mut self, _: &[u8; chip::dmc::ROM_SIZE], _: u64, _: &mut [f32]) {}
    }
    let mut ticks: Vec<TimelineTick> = Vec::new();
    let mut drivers: Vec<(usize, Driver)> = vec![(0, p.driver.clone())];
    let mut before = p.driver.clone();
    let mut loop_frame = None;
    let mut hook = Hook(None);
    let mut buf = [0f32; 64];
    while ticks.len() < max_frames.min(MAX_FRAMES) {
        p.render_with(song, &mut buf, &mut hook);
        let Some(t) = hook.0.take() else { continue };
        let k = ticks.len();
        if t.wrapped.is_some() {
            if loop_frame.is_some() {
                break;
            }
            loop_frame = Some(k);
            drivers.push((k, before.clone()));
        } else if k > 0 && k.is_multiple_of(SNAP_EVERY) {
            drivers.push((k, before.clone()));
        }
        ticks.push(t);
        before = p.driver.clone();
    }
    let d = &player.driver;
    let inp = Input { song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let eng = engine::build_for(uses_vrc6(&inp));
    let mut data = vec![0u8; 0x10000 - eng.song as usize];
    let fticks: Vec<FrameTick> = ticks.iter().map(|t| t.frame_tick()).collect();
    let stats = compile(&inp, &fticks, eng.song, &mut data)?;
    let mut con = Console::new(&eng, &data[..stats.bytes], fticks[0], fticks.len());
    // The engine's snapshots: one run from the start, PLAY by PLAY.
    let mut snaps = Vec::with_capacity(drivers.len());
    let mut run = con.clone();
    for (f, driver) in drivers {
        let engine = if f == 0 {
            None
        } else {
            if !run.join(f, run_from(&snaps)) {
                return Err(CompileError::Unsupported("the engine failed"));
            }
            Some(run.snapshot())
        };
        snaps.push(Snap { frame: f, engine, driver });
    }
    if let Some(w) = loop_frame {
        let s = snaps.iter().find(|s| s.frame == w).expect("the loop's snapshot");
        con.loop_point = Some(LoopPoint { engine: s.engine.expect("after frame 0"), driver: s.driver.clone() });
    }
    let timeline_id = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for t in &ticks {
            t.prev.map(f64::to_bits).hash(&mut h);
            t.pos.to_bits().hash(&mut h);
            t.wrapped.map(f64::to_bits).hash(&mut h);
        }
        h.finish()
    };
    Ok(Box::new(Live { console: Some(con), ticks: ticks.into(), snaps: snaps.into(), loop_frame, version, setup, timeline_id, stats }))
}

/// The last engine snapshot taken (the run goes on from it).
fn run_from(snaps: &[Snap]) -> Option<&Snapshot> {
    snaps.iter().rev().find_map(|s| s.engine.as_ref())
}
