//! Chip Arp (MIDI effect, DC5): chords into frame-locked arpeggios, one note
//! at a time.
//!
//! **Live (manual 30.1).** The Arpeggiator turns held notes into a rhythmic
//! pattern: a Style sets the order (Up, Down, Up-Down, Play Order, Random …),
//! Rate is milliseconds or a beat division, Gate a percentage of Rate, and
//! Hold keeps the pattern going after the keys are let go. Retrigger "Note"
//! restarts the pattern on each new note.
//!
//! **Ours** (the device-chain spec §3, which reduces it): Style (Up, Down,
//! Up-Down, As Played, Random seeded from the chord's start tick, so a render
//! repeats), Rate in **console frames per step** (1–16, never a beat
//! division, so the pattern is what a console sound driver plays), Gate in
//! frames (1 to Rate; above Rate it plays as Rate, legato), Octaves (0–3
//! above the chord, walked in the style's order) and Hold. Defaults are DC1's:
//! Up, 1 frame, legato, no octaves, Hold off.
//!
//! How it plays (worked out at snapshot time from the notes before it, as
//! every MIDI effect, `devices::midi`):
//! - **Runs.** Each new note start begins a run (Live's Retrigger: Note, as a
//!   console driver restarts its arpeggio on a new note): the pattern starts
//!   over from its first step on the frame that note starts on. A run ends
//!   where the next note starts.
//! - **Steps.** Step k of a run starts Rate frames after step k − 1, on the
//!   console's frame grid counted from song position 0 ([`Clock`]: 60.0988 Hz,
//!   through the tempo and its envelope), at the first tick the driver reads
//!   on that frame, so it triggers on exactly that frame in the editor and in
//!   the NSF. Each step plays one note of the notes held at its start (a note
//!   is held from its start to its end), in the style's order; the step
//!   counter keeps going when the held notes change inside a run.
//! - **Gate.** A step's note lasts Gate frames (at most Rate), and never past
//!   the run's end; with Hold off, never past the end of the note it plays.
//! - **Hold.** On, a run whose notes have all ended keeps playing the last
//!   ones until the next note starts or, for the last run, the end of the
//!   clip it starts in ([`run`]'s `hold_end`).
//! - **One pitch.** When the pattern has a single pitch (one note held, no
//!   octaves) the note isn't re-struck each step: it plays as written, cut
//!   where the next run starts (the spec: a single note passes through).
//! - **Parameters are read at each step's start** (the spec §3: automation of
//!   a MIDI effect is stepped; `Automation::midi_value`).
//! - Drum and sample rows (noise, DPCM) get no octaves (a kit row an octave
//!   up is another sound, not the same one higher).
//!
//! The output is one note at a time by construction (no two notes overlap),
//! so on a console track it never makes N-01. Notes it makes name the
//! written note they play (`source`) and this device (`made_by`); a single
//! held note passing through keeps what it was.

use std::sync::Arc;

use super::{Choice, Device, Param, Unit};
use crate::automation::AutoOwner;
use crate::checker::adapter::ChainNote;
use crate::checker::Note;
use crate::state::Arrangement;
use chip::player::PPQ;
use chip::tables::{CPU_CYCLES_PER_FRAME_X2, CPU_HZ_NTSC};
use engine::TempoMap;

pub const STYLES: &[Choice] = &[
    Choice { key: "up", name: "Up" },
    Choice { key: "down", name: "Down" },
    Choice { key: "up_down", name: "Up-Down" },
    Choice { key: "as_played", name: "As Played" },
    Choice { key: "random", name: "Random" },
];

pub const PARAMS: &[Param] = &[
    Param::choice("style", "Style", STYLES, 0),
    Param::number("rate", "Rate", 1.0, 16.0, 1.0, 1.0, Unit::Frames),
    Param::number("gate", "Gate", 1.0, 16.0, 16.0, 1.0, Unit::Frames),
    Param::number("octaves", "Octaves", 0.0, 3.0, 0.0, 1.0, Unit::Count),
    Param::switch("hold", "Hold", false),
];

/// The parameters' places in [`PARAMS`].
pub const STYLE: usize = 0;
pub const RATE: usize = 1;
pub const GATE: usize = 2;
pub const OCTAVES: usize = 3;
pub const HOLD: usize = 4;

/// The note order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Up,
    Down,
    UpDown,
    AsPlayed,
    Random,
}

impl Style {
    pub fn of(v: f32) -> Self {
        match v.round().max(0.0) as usize {
            0 => Style::Up,
            1 => Style::Down,
            2 => Style::UpDown,
            3 => Style::AsPlayed,
            _ => Style::Random,
        }
    }
}

/// The console's frame grid in song positions: frame tick n is at CPU cycle
/// ⌊n × 29780.5⌋ from position 0 (the player's `next_tick_x2 / 2`), and the
/// position there follows the song's tempo (its envelope's map when it has
/// one, else its one BPM), as the player reads it.
#[derive(Clone, Debug)]
pub struct Clock {
    /// Ticks per CPU cycle at the song's one tempo (no map).
    tpc: f64,
    map: Option<Arc<TempoMap>>,
}

impl Clock {
    /// The clock of a song at `bpm` with tempo map `map` (`tempo::map`).
    pub fn new(bpm: f32, map: Option<Arc<TempoMap>>) -> Self {
        Self { tpc: bpm as f64 / 60.0 * PPQ / CPU_HZ_NTSC, map }
    }

    fn cycle(frame: u64) -> f64 {
        (frame.saturating_mul(CPU_CYCLES_PER_FRAME_X2) / 2) as f64
    }

    /// The song position at frame tick `frame`.
    pub fn pos(&self, frame: u64) -> f64 {
        let c = Self::cycle(frame);
        match &self.map {
            Some(m) => m.view().tick_at(c),
            None => c * self.tpc,
        }
    }

    /// The frame tick a note that starts at `tick` starts on: the first
    /// whose position has reached it (the driver's `note_from`).
    pub fn frame_of(&self, tick: u64) -> u64 {
        let t = tick as f64;
        let cycles = match &self.map {
            Some(m) => m.view().cycles_at(t),
            None => t / self.tpc,
        };
        let mut n = (cycles * 2.0 / CPU_CYCLES_PER_FRAME_X2 as f64).max(0.0) as u64;
        while n > 0 && self.pos(n - 1) >= t {
            n -= 1;
        }
        while self.pos(n) < t {
            n += 1;
        }
        n
    }

    /// The first tick the driver reads on frame tick `frame`: a note that
    /// starts here starts on that frame (a frame is many ticks long: 10.7
    /// at 40 BPM, the slowest tempo).
    pub fn tick_of(&self, frame: u64) -> u64 {
        self.pos(frame) as u64
    }
}

/// The arp's settings at one step.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Settings {
    style: Style,
    rate: u64,
    gate: u64,
    octaves: u8,
    hold: bool,
}

/// A small, fixed hash (SplitMix64's finalizer) for the seeded Random style.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The pitches step `k` of a run that started at `seed` picks from, and the
/// one it plays: `held` are the indices (into `notes`) of the notes held,
/// each pitch once. Returns (note index, pitch, pattern length).
fn pick(notes: &[ChainNote], held: &[usize], s: Settings, drums: bool, seed: u64, k: u64) -> Option<(usize, u8, usize)> {
    // Each pitch once: the earliest note that holds it.
    let mut by_pitch: Vec<usize> = Vec::with_capacity(held.len());
    for &i in held {
        if !by_pitch.iter().any(|&j| notes[j].note.pitch == notes[i].note.pitch) {
            by_pitch.push(i);
        }
    }
    match s.style {
        Style::AsPlayed => by_pitch.sort_by_key(|&i| (notes[i].note.start, i)),
        _ => by_pitch.sort_by_key(|&i| notes[i].note.pitch),
    }
    let octaves = if drums { 0 } else { s.octaves };
    let mut pattern: Vec<(usize, u8)> = Vec::with_capacity(by_pitch.len() * (octaves as usize + 1));
    for o in 0..=octaves {
        for &i in &by_pitch {
            let p = notes[i].note.pitch as u32 + 12 * o as u32;
            if p <= 127 {
                pattern.push((i, p as u8));
            }
        }
    }
    if s.style != Style::AsPlayed {
        pattern.sort_by_key(|&(i, p)| (p, i));
    }
    let n = pattern.len();
    if n == 0 {
        return None;
    }
    let at = match s.style {
        Style::Up | Style::AsPlayed => (k % n as u64) as usize,
        Style::Down => n - 1 - (k % n as u64) as usize,
        Style::UpDown => {
            let cycle = if n > 2 { 2 * n - 2 } else { n };
            let j = (k % cycle as u64) as usize;
            if j < n {
                j
            } else {
                cycle - j
            }
        }
        Style::Random => (mix(seed ^ mix(k)) % n as u64) as usize,
    };
    let (i, p) = pattern[at];
    Some((i, p, n))
}

/// The device on the notes before it (`notes`, arrangement ticks, in any
/// order). `clock`: the song's frame grid; `value(param, tick)`: a parameter
/// at a step's start (its automation, else the device's); `hold_end(tick)`:
/// where Hold stops at the latest for a run that starts at `tick` with no
/// later note (the end of its clip); `drums`: the track plays drum or sample
/// rows (no octaves). Returns the notes the track plays, in time order, one
/// at a time.
pub fn arpeggiate(d: &Device, clock: &Clock, value: &dyn Fn(usize, u64) -> f32, hold_end: &dyn Fn(u64) -> u64, drums: bool, notes: Vec<ChainNote>) -> Vec<ChainNote> {
    let notes: Vec<ChainNote> = notes.into_iter().filter(|n| n.note.len > 0).collect();
    if notes.is_empty() {
        return notes;
    }
    let end = |n: &ChainNote| n.note.start.saturating_add(n.note.len);
    let mut starts: Vec<u64> = notes.iter().map(|n| n.note.start).collect();
    starts.sort_unstable();
    starts.dedup();
    let settings = |t: u64| Settings {
        style: Style::of(value(STYLE, t)),
        rate: value(RATE, t).round().max(1.0) as u64,
        gate: value(GATE, t).round().max(1.0) as u64,
        octaves: value(OCTAVES, t).round().clamp(0.0, 3.0) as u8,
        hold: value(HOLD, t) >= 0.5,
    };
    let mut out: Vec<ChainNote> = Vec::with_capacity(notes.len());
    let mut held: Vec<usize> = Vec::new();
    let last_end = notes.iter().map(end).max().unwrap_or(0);
    for (r, &s0) in starts.iter().enumerate() {
        let next = starts.get(r + 1).copied();
        let f0 = clock.frame_of(s0);
        let (mut frame, mut t, mut k) = (f0, s0, 0u64);
        let mut last: Vec<usize> = Vec::new();
        // Whether the run's previous output is a one-pitch note to extend.
        let mut single: Option<(usize, u8)> = None;
        loop {
            if next.is_some_and(|n| t >= n) {
                break;
            }
            let s = settings(t);
            held.clear();
            held.extend((0..notes.len()).filter(|&i| notes[i].note.start <= t && t < end(&notes[i])));
            let holding = held.is_empty();
            if holding {
                let limit = next.unwrap_or_else(|| hold_end(s0).max(last_end));
                if !s.hold || last.is_empty() || t >= limit {
                    break;
                }
                held.extend_from_slice(&last);
            } else {
                last.clone_from(&held);
            }
            let Some((i, pitch, n)) = pick(&notes, &held, s, drums, s0, k) else { break };
            let rate = s.rate;
            let step_end = clock.tick_of(frame + rate);
            let mut cut = next.unwrap_or(u64::MAX);
            if holding {
                cut = cut.min(next.unwrap_or_else(|| hold_end(s0).max(last_end)));
            } else if !s.hold {
                cut = cut.min(end(&notes[i]));
            }
            if n == 1 {
                // One pitch: as written, not re-struck.
                let stop = if s.hold { step_end.min(cut) } else { end(&notes[i]).min(cut) };
                match (single, out.last_mut()) {
                    (Some(prev), Some(o)) if prev == (i, pitch) && o.note.start.saturating_add(o.note.len) >= t => {
                        o.note.len = stop.max(o.note.start.saturating_add(o.note.len)) - o.note.start;
                    }
                    _ => {
                        let src = notes[i];
                        let mut note = src.note;
                        note.start = t;
                        note.len = stop - t;
                        note.pitch = pitch;
                        if note.len > 0 {
                            let made_by = if t == src.note.start && pitch == src.note.pitch { src.made_by } else { Some(d.id) };
                            out.push(ChainNote { note, source: src.source, made_by });
                        }
                    }
                }
                single = Some((i, pitch));
            } else {
                single = None;
                let gate_end = clock.tick_of(frame + s.gate.min(rate));
                let stop = gate_end.min(cut);
                if stop > t {
                    let src = notes[i];
                    let mut note = Note::new(t, stop - t, pitch);
                    note.volume = src.note.volume;
                    out.push(ChainNote { note, source: src.source, made_by: Some(d.id) });
                }
            }
            frame += rate;
            t = step_end;
            k += 1;
        }
    }
    out
}

/// The device in a track's MIDI chain (`devices::midi`): track `ix` of `a`,
/// on the song's frame grid `clock`. Parameters follow their automation
/// (read at each step); Hold stops at the end of the clip a run starts in.
pub fn run(d: &Device, a: &Arrangement, ix: usize, clock: &Clock, notes: Vec<ChainNote>) -> Vec<ChainNote> {
    let Some(lane) = a.lanes.get(ix) else { return notes };
    let owner = AutoOwner::Track(lane.id);
    let value = |p: usize, t: u64| a.automation.midi_value(owner, d, Some(p), t as f64);
    let hold_end = |t: u64| {
        a.clips
            .iter()
            .filter(|c| c.lane == ix && (c.start_ticks as u64) <= t && t < c.start_ticks as u64 + c.len_ticks as u64)
            .map(|c| c.start_ticks as u64 + c.len_ticks as u64)
            .max()
            .unwrap_or(t)
    };
    arpeggiate(d, clock, &value, &hold_end, super::scale::drum_rows(lane), notes)
}

#[cfg(test)]
#[path = "chip_arp_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "chip_arp_app_tests.rs"]
mod app_tests;

#[cfg(test)]
#[path = "chip_arp_tempo_app_tests.rs"]
mod tempo_app_tests;
