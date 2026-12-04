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
/// `stop_at` output samples (a multiple of 64) if given. The player plays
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
        p.render_with(song, &mut buf, &mut Hook(ticks));
        done += buf.len();
    }
    ticks.truncate(frames);
}
