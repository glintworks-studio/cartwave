//! Builds the console's 6502 engine for a player about to play (T49,
//! "editor = export"; `chip::engine6502::console`). Not on the audio thread:
//! it traces the player's frame ticks on a copy and compiles the song.
//!
//! **One compilation** (T52b): the editor's engine and the exported file
//! (`ui::nsf::build`) compile the song here, by the same rules: the same
//! frame count, the same loop and the same holes around the DPCM samples
//! (phase A spec D-03). Laid out at the same addresses, the same bytes
//! make the 6502 take the same cycles (a page crossing costs one), so the
//! editor's writes land at the file's cycles, bit for bit.

use chip::driver::Song;
use chip::engine6502::compile::{compile_around, uses_vrc6, CompileError, FrameTick, Input, Stats};
use chip::engine6502::console::Console;
use chip::engine6502::engine::{self, Engine};
use chip::engine6502::trace_player;
use chip::player::{Player, TickHook};

/// How the song is compiled: the export's rules (`ui::nsf::build`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Frame ticks traced. With `looping`, the compiled frames end at the
    /// second wrap found in them (the intro and two passes of the loop).
    pub frames: usize,
    /// The song's loop is on: after the second pass the engine plays on as
    /// from the second pass's first frame (`compile_around`'s loop), when
    /// that is exact.
    pub looping: bool,
    /// The transport stops after this many output samples, if given.
    pub stop_at: Option<usize>,
    /// The last `reserve` bytes below $10000 kept free of song data (a ROM's
    /// player shell and vectors), unless a sample is there.
    pub reserve: usize,
}

/// The song compiled by [`compile_song`].
pub struct Compiled {
    /// The engine build (2A03, or VRC6 when the song uses it).
    pub engine: Engine,
    /// The frame ticks compiled.
    pub ticks: Vec<FrameTick>,
    /// The driver's register writes at each of `ticks` (every register;
    /// empty when the transport stops: `Plan::stop_at`).
    pub writes: Vec<Vec<(u16, u8)>>,
    /// The loop: after the last compiled frame the engine plays on as from
    /// this frame. `None`: it plays once and its streams end.
    pub loop_from: Option<usize>,
    /// The plan loops but the song can't loop exactly (why): it plays once.
    pub loop_refused: Option<&'static str>,
    /// The plan loops but the ticks hold fewer than two wraps.
    pub loop_too_long: bool,
    /// The DPCM samples the song can play, merged: `(first, last)`,
    /// inclusive (D-02: each from $C000 + 64 A). Empty: the DMC plays nothing.
    pub sample_ranges: Vec<(u16, u16)>,
    /// The compiler's holes, `[start, end)`: the samples, and the reserve.
    pub holes: Vec<(u16, u16)>,
    /// The compiler's result: its stats and the bytes from `engine.song`
    /// to the end of the song data or the last sample, whichever is later,
    /// the samples in their holes (what the file holds after the engine's
    /// code). `Err(TooBig)`: the data doesn't fit around the holes.
    pub data: Result<(Stats, Vec<u8>), CompileError>,
}

/// The driver's own mute/solo rule for one lane (bit per lane).
fn heard_lane(mute: u8, solo: u8, lane: usize) -> bool {
    let bit = 1u8 << lane;
    if solo != 0 {
        solo & bit != 0
    } else {
        mute & bit == 0
    }
}

/// Compiles `song` as `player` (set up and started as it will play: its
/// tempo, loop, channel controls, mute and solo) plays it, by `plan`: the
/// one compilation the editor's engine and the exported file share.
pub fn compile_song(player: &Player, song: &Song, plan: &Plan) -> Compiled {
    let mut p = Box::new(player.clone());
    p.console = None;
    let mut ticks: Vec<FrameTick> = Vec::with_capacity(plan.frames);
    let mut writes: Vec<Vec<(u16, u8)>> = Vec::new();
    match plan.stop_at {
        None => trace_player(&mut p, song, plan.frames, |t, w| {
            ticks.push(*t);
            writes.push(w.to_vec());
        }),
        Some(at) => trace_stopping(&mut p, song, plan.frames, at, &mut ticks),
    }
    let mut loop_from = None;
    let mut loop_too_long = false;
    if plan.looping {
        let wraps: Vec<usize> = (1..ticks.len()).filter(|&k| ticks[k].pos < ticks[k - 1].pos).collect();
        if let [f1, f2, ..] = wraps[..] {
            ticks.truncate(f2);
            writes.truncate(f2);
            loop_from = Some(f1);
        } else {
            loop_too_long = true;
        }
    }
    compile_ticks(player, song, ticks, writes, loop_from, plan.reserve, loop_too_long)
}

/// The compiler's part of [`compile_song`], over ticks already traced:
/// `loop_from` the loop the ticks end in (dropped if it isn't exact), the
/// DPCM holes and the reserve as the export lays them out. The live
/// console's run ([`build_live`]) compiles here too.
fn compile_ticks(player: &Player, song: &Song, ticks: Vec<FrameTick>, writes: Vec<Vec<(u16, u8)>>, mut loop_from: Option<usize>, reserve: usize, loop_too_long: bool) -> Compiled {
    let d = &player.driver;
    let inp = Input { song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
    let eng = engine::build_for(uses_vrc6(&inp));
    // The samples the DMC can play: every present one when the DMC lane is
    // heard and has notes (the song's sample table names them all). They
    // stay at the addresses the driver plays them from (so the engine's
    // $4012 writes are the driver's); the song data goes around them (D-03).
    let dmc = chip::driver::LANE_DMC;
    let dmc_plays = !song.lanes[dmc].is_empty() && heard_lane(d.mute, d.solo, dmc);
    let base = chip::dmc::ROM_BASE as u32;
    let mut ranges: Vec<(u16, u16)> = Vec::new();
    if dmc_plays {
        for s in d.samples().iter().filter(|s| s.present) {
            let at = base + s.addr_reg as u32 * 64;
            let end = (at + s.len_reg as u32 * 16 + 1).min(0x10000);
            ranges.push((at as u16, (end - 1) as u16));
        }
    }
    ranges.sort_unstable();
    // Merged; `end` inclusive while merging ($FFFF fits a u16).
    let mut merged: Vec<(u16, u16)> = Vec::new();
    for (a, b) in ranges {
        match merged.last_mut() {
            Some(m) if a as u32 <= m.1 as u32 + 1 => m.1 = m.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    // The compiler's holes: `[start, end)`; the data's room ends at $FFFF.
    let mut holes: Vec<(u16, u16)> = merged.iter().map(|&(a, b)| (a, b.saturating_add(1))).collect();
    let top = (0x10000 - reserve.min(0x8000)) as u32;
    if reserve > 0 && !merged.iter().any(|&(_, b)| b as u32 >= top) {
        holes.push((top as u16, 0xFFFF));
    }
    let mut buf = vec![0u8; 0xFFFF - eng.song as usize];
    let mut loop_refused = None;
    let run = |from: Option<usize>, buf: &mut [u8]| compile_around(&inp, &ticks, from, eng.song, &holes, buf);
    let compiled = match run(loop_from, &mut buf) {
        Err(CompileError::Unsupported(why)) if loop_from.is_some() => {
            // Not exact as a loop: once, then the streams end (the frames
            // compiled end after the second pass).
            loop_refused = Some(why);
            loop_from = None;
            run(None, &mut buf)
        }
        r => r,
    };
    let data = compiled.map(|st| {
        let song = eng.song as usize;
        let end = (song + st.bytes).max(merged.last().map_or(0, |l| l.1 as usize + 1));
        let mut out = vec![0u8; end - song];
        out[..st.bytes].copy_from_slice(&buf[..st.bytes]);
        // The holes hold nothing of the song's: zero, then the samples.
        let at = |a: u16| (a as usize).saturating_sub(song);
        for &(a, b) in &holes {
            let (a, b) = (at(a), at(b).min(out.len()));
            if a < b {
                out[a..b].fill(0);
            }
        }
        if !merged.is_empty() {
            let rom = &player.synth.rom;
            for s in d.samples().iter().filter(|s| s.present) {
                let off = s.addr_reg as usize * 64;
                let n = (s.len_reg as usize * 16 + 1).min(chip::dmc::ROM_SIZE - off);
                let to = at(chip::dmc::ROM_BASE) + off;
                out[to..to + n].copy_from_slice(&rom[off..off + n]);
            }
        }
        (st, out)
    });
    Compiled { engine: eng, ticks, writes, loop_from, loop_refused, loop_too_long, sample_ranges: merged, holes, data }
}

/// Our engine with `song` compiled by `plan` ([`compile_song`]: the
/// exported file's compilation, when the player plays the song as the
/// export does), for `player` to play through from its next tick
/// (`Player::console`). A song too big for the file is compiled without
/// the holes (the editor still plays it; there is no file to match).
/// Refused for a song with no console notes.
pub fn build(player: &Player, song: &Song, plan: &Plan) -> Result<Console, CompileError> {
    // No console notes: nothing for the engine to play (the studio tracks
    // of a console project keep their sound, power-up writes and all).
    if song.lanes.iter().all(|l| l.is_empty()) {
        return Err(CompileError::Unsupported("no console notes"));
    }
    let mut c = compile_song(player, song, plan);
    let first = *c.ticks.first().ok_or(CompileError::Unsupported("no frames"))?;
    let compiled = std::mem::replace(&mut c.data, Err(CompileError::TooBig));
    let (_, data) = console_bytes(player, song, compiled, &c.ticks, c.loop_from, &c.engine)?;
    Ok(Console::new(&c.engine, &data, first, c.ticks.len()))
}

/// The bytes the editor's engine plays: the file's (`data`), or for a song
/// too big for the file, the song compiled without the holes (the editor
/// still plays it; there is no file to match).
fn console_bytes(player: &Player, song: &Song, data: Result<(Stats, Vec<u8>), CompileError>, ticks: &[FrameTick], loop_from: Option<usize>, eng: &Engine) -> Result<(Stats, Vec<u8>), CompileError> {
    match data {
        Err(CompileError::TooBig) => {
            let d = &player.driver;
            let inp = Input { song, params: &d.params, mute: d.mute, solo: d.solo, samples: d.samples(), vrc6: d.vrc6 };
            let mut buf = vec![0u8; 0x10000 - eng.song as usize];
            let st = compile_around(&inp, ticks, loop_from, eng.song, &[], &mut buf)?;
            buf.truncate(st.bytes);
            Ok((st, buf))
        }
        r => r,
    }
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
    /// first of the first pass (intro included) at or after `pos`, else the
    /// loop's.
    pub fn frame_at(&self, pos: f64) -> Option<usize> {
        let end = self.loop_frame.unwrap_or(self.ticks.len());
        let k = self.ticks[..end].partition_point(|t| t.pos < pos);
        // Past the first pass's last frame: the next one is the loop's.
        (k < end).then_some(k).or(self.loop_frame)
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
    let mut second_wrap = false;
    let mut hook = Hook(None);
    let mut buf = [0f32; 64];
    while ticks.len() < max_frames.min(MAX_FRAMES) {
        p.render_with(song, &mut buf, &mut hook);
        let Some(t) = hook.0.take() else { continue };
        let k = ticks.len();
        if t.wrapped.is_some() {
            if loop_frame.is_some() {
                second_wrap = true;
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
    // T52b: compiled as the export compiles (`compile_ticks`): a run that
    // ends at the second wrap ends in the loop to the first wrap's frame,
    // and the data goes around the DPCM samples, so a run that is the
    // export's (the project's loop, from the top) plays the file's bytes.
    let fticks: Vec<FrameTick> = ticks.iter().map(|t| t.frame_tick()).collect();
    let first = *fticks.first().ok_or(CompileError::Unsupported("no frames"))?;
    let loop_from = if second_wrap { loop_frame } else { None };
    let c = compile_ticks(player, song, fticks, Vec::new(), loop_from, 0, false);
    let (stats, data) = console_bytes(player, song, c.data, &c.ticks, c.loop_from, &c.engine)?;
    let mut con = Console::new(&c.engine, &data, first, c.ticks.len());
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
