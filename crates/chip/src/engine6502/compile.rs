//! The song compiler (phase A spec §6.1): from the driver's song (notes,
//! instruments, channel controls) and the frame ticks the player's clock
//! produces (`crate::player`: tempo, tempo automation and the song position
//! stay in Rust), to the data our 6502 engine reads.
//!
//! **Per lane, one event stream.** The compiler decides, frame by frame and
//! with the driver's own rule (`Driver::note_from`, kits resolved, notes the
//! channel can't play left out), which note should sound; the stream says
//! only when that changes: a note-on (with its instrument and volume when
//! they change), a release, a hold (the same note wanted again during its
//! release tail), and waits in between. Everything else (macros, release
//! tails, periods, volumes, which registers to write) the engine computes.
//!
//! **VRC6** (T48): a song with notes on an audible VRC6 lane is compiled
//! for the VRC6 build of the engine (`engine::build_for(true)`: eight lanes,
//! the header's VRC6 layout); any other song for the 2A03 build.
//!
//! **Layout** at the song's address: the header (`engine::Header`), the
//! streams, the instrument table and instruments, the period tables.
//! Instruments are compiled per channel kind (pulse duty pre-mapped to its
//! four values, the noise "duty" to its mode bit, the noise arpeggio clamped
//! to ±16, which changes no result since the index is clamped to 0..=15).
//!
//! `no_std`, no allocation: the output goes into the caller's buffer.

use super::engine::*;
use crate::driver::{saw_rate_for_volume, Driver, Note, ParamId, Params, Song, LANES, LANE_DMC, LANE_NOISE, LANE_P1, LANE_P2, LANE_SAW, LANE_TRI, LANE_V1, LANE_V2};
use crate::instrument::{duty_2a03, duty_vrc6, Instrument, MacroState, Seq, NONE, SEQ_LEN};
use crate::pitch::{self, Osc};
use crate::samples::{sample_for_pitch, SampleRef, SAMPLE_COUNT};

/// The 2A03's lanes.
pub const ENGINE_LANES: usize = 5;

/// One frame tick as the player computed it (`player::TickHook::tick`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameTick {
    /// The previous tick's position (`None` after a seek or start).
    pub prev: Option<f64>,
    pub pos: f64,
    /// A note is still running if it ends after this (the loop start on
    /// the first tick after a wrap, else `pos`).
    pub from: f64,
    /// `false`: stopped; every lane releases (its tail plays out), as the
    /// driver does with no note auditioned (`Driver::preview`, which only
    /// the editor has).
    pub playing: bool,
}

/// What the compiler reads besides the frame ticks.
#[derive(Clone, Copy)]
pub struct Input<'a> {
    pub song: &'a Song<'a>,
    /// The channel controls (`Driver::params`).
    pub params: &'a Params,
    pub mute: u8,
    pub solo: u8,
    /// Where each DPCM sample is (`Driver::samples`).
    pub samples: &'a [SampleRef; SAMPLE_COUNT],
    /// The VRC6 is present (`Driver::vrc6`).
    pub vrc6: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompileError {
    /// The song uses something the engine doesn't do yet (T47b), or
    /// can't hold in its tables.
    Unsupported(&'static str),
    /// The output buffer is too small, or the song data would pass $FFFF
    /// (the end of the 6502's address space) from its load address.
    TooBig,
}

/// What the compiler measured, for the report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub bytes: usize,
    pub stream_bytes: usize,
    pub instruments: usize,
    pub table_bytes: usize,
    pub note_ons: u32,
    /// Compiled for the VRC6 build of the engine.
    pub vrc6: bool,
}

/// A pointer in the song data (EE2: the data as a game's linker places
/// it): its low byte at `lo` and its high byte at `hi` (offsets from the
/// data's start; a word's are next to each other, a stream's start is
/// split across the header's two rows), holding the address of the data's
/// byte `to`. `to` may be below 0 or past the end: an instrument's table
/// address less twice its first index (`I_PTAB`, `I_ETAB`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reloc {
    pub lo: u16,
    pub hi: u16,
    pub to: i32,
}

struct Out<'o> {
    buf: &'o mut [u8],
    len: usize,
    /// The data's load address.
    base: u16,
    /// Byte ranges (offsets from `base`, sorted, apart) the data must not
    /// use: the DPCM samples, a ROM's shell and vectors (spec D-03).
    holes: &'o [(usize, usize)],
    /// The pointers written, when the caller asked for them
    /// ([`compile_relocatable`]), and how many.
    rel: Option<&'o mut [Reloc]>,
    n_rel: usize,
}

impl Out<'_> {
    /// The first hole that `[from, to)` touches.
    fn hole_in(&self, from: usize, to: usize) -> Option<(usize, usize)> {
        self.holes.iter().copied().find(|&(s, e)| s < to && from < e)
    }

    /// Writes a block that must be in one piece (an instrument, a table)
    /// with `f`, from the current end; if it touched a hole, again after
    /// it (the block's addresses are computed by `f` from where it is).
    /// Returns where it went. What a try left in a hole is the caller's
    /// to overwrite (the samples go there).
    fn place<F: FnMut(&mut Self) -> Result<(), CompileError>>(&mut self, mut f: F) -> Result<usize, CompileError> {
        loop {
            let (at, n_rel) = (self.len, self.n_rel);
            f(self)?;
            match self.hole_in(at, self.len) {
                None => return Ok(at),
                Some((_, e)) => (self.len, self.n_rel) = (e, n_rel),
            }
        }
    }

    /// Notes a pointer (`Reloc`) when the caller asked for them.
    fn rel(&mut self, lo: usize, hi: usize, to: i32) -> Result<(), CompileError> {
        if let Some(r) = self.rel.as_deref_mut() {
            let slot = r.get_mut(self.n_rel).ok_or(CompileError::Unsupported("more pointers than the list has room for"))?;
            *slot = Reloc { lo: lo as u16, hi: hi as u16, to };
            self.n_rel += 1;
        }
        Ok(())
    }

    /// Where a stream may start: room for an event and a jump before the
    /// next hole, else after it.
    fn stream_start(&mut self) {
        while let Some((_, e)) = self.hole_in(self.len, self.len + 4) {
            self.len = e;
        }
    }

    /// One stream event, whole: if it and a jump wouldn't fit before the
    /// next hole, the stream first jumps over the hole (`EV_LOOP` to its
    /// end: the lane reads on from there in the same frame).
    fn ev(&mut self, bytes: &[u8]) -> Result<(), CompileError> {
        while let Some((_, e)) = self.hole_in(self.len, self.len + bytes.len() + 3) {
            let to = at_addr(self.base, e)?;
            self.push(EV_LOOP)?;
            self.push(to as u8)?;
            self.push((to >> 8) as u8)?;
            self.rel(self.len - 2, self.len - 1, e as i32)?;
            self.len = e;
        }
        for &b in bytes {
            self.push(b)?;
        }
        Ok(())
    }

    fn push(&mut self, b: u8) -> Result<(), CompileError> {
        let slot = self.buf.get_mut(self.len).ok_or(CompileError::TooBig)?;
        *slot = b;
        self.len += 1;
        Ok(())
    }
    fn set(&mut self, at: usize, b: u8) {
        self.buf[at] = b;
    }
    fn set16(&mut self, at: usize, v: u16) {
        self.buf[at] = v as u8;
        self.buf[at + 1] = (v >> 8) as u8;
    }
}

const MAX_INST: usize = 64;
/// Instruments (per channel kind) played from envelopes.
const MAX_ENV: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pulse,
    Tri,
    Noise,
    Dmc,
    /// VRC6 pulse.
    V6,
    Saw,
}

fn kind(lane: usize) -> Kind {
    match lane {
        LANE_P1 | LANE_P2 => Kind::Pulse,
        LANE_TRI => Kind::Tri,
        LANE_NOISE => Kind::Noise,
        LANE_V1 | LANE_V2 => Kind::V6,
        LANE_SAW => Kind::Saw,
        _ => Kind::Dmc,
    }
}

/// The instruments used, per channel kind, with the notes (+ arpeggio)
/// a vibrato instrument plays (its period block's columns).
struct Insts {
    keys: [(u8, Kind); MAX_INST],
    range: [Option<Range>; MAX_INST],
    /// A pitch macro's sums seen (lowest, highest).
    acc: [Option<Range>; MAX_INST],
    /// Played from envelopes: the slot in `env`.
    slot: [u8; MAX_INST],
    /// Per slot and note: the frames its envelope must cover (0: not played).
    env: [[u16; 128]; MAX_ENV],
    n_env: usize,
    n: usize,
}

impl Insts {
    fn index(&mut self, inst: u8, k: Kind) -> Result<u8, CompileError> {
        // The DMC plays no macros: one plain instrument serves it.
        let key = if k == Kind::Dmc { (NONE, k) } else { (inst, k) };
        if let Some(i) = self.keys[..self.n].iter().position(|x| *x == key) {
            return Ok(i as u8);
        }
        if self.n == MAX_INST {
            return Err(CompileError::Unsupported("more than 64 instruments"));
        }
        self.keys[self.n] = key;
        self.n += 1;
        Ok(self.n as u8 - 1)
    }
}

fn check_seq(s: &Seq) -> Result<(), CompileError> {
    let n = s.len as usize;
    if n > SEQ_LEN || (s.loop_at != NONE && s.loop_at as usize >= n) || (s.release_at != NONE && s.release_at as usize >= n) {
        return Err(CompileError::Unsupported("a malformed macro"));
    }
    Ok(())
}

/// Checks an instrument the engine is to play on a lane of kind `k`.
fn check_inst(i: &Instrument, k: Kind) -> Result<(), CompileError> {
    if has_pitch(i, k) && has_vib(i) && (i.pitch.release_at != NONE || i.arp.release_at != NONE) {
        return Err(CompileError::Unsupported("a pitch macro with vibrato and a release point on the pitch or arpeggio"));
    }
    if has_vib(i) && vib_phases(i) > 127 {
        return Err(CompileError::Unsupported("a vibrato of more than 127 phases (2 × delay + period)"));
    }
    for s in [&i.volume, &i.arp, &i.duty, &i.pitch] {
        check_seq(s)?;
    }
    Ok(())
}

/// The pitch macro moves the period: on a channel with one (the noise's
/// period and the DPCM don't read it).
fn has_pitch(i: &Instrument, k: Kind) -> bool {
    !i.pitch.is_empty() && matches!(k, Kind::Pulse | Kind::Tri | Kind::V6 | Kind::Saw)
}

/// The period per frame comes from the note's envelope (`I_ENV`): a pitch
/// macro with vibrato, whose sum the driver adds to the vibrato's sine in
/// floating point. With no release point on the pitch or arpeggio, the
/// period depends only on the note and the frames since its note-on
/// (`MacroState::advance` steps them alike held and released).
///
/// Also a pitch macro or vibrato alone, without such a release point:
/// stepping a pointer costs the 6502 far less than the macro and the
/// table (spec §6.3), and the envelope loops once its state repeats.
fn env_mode(i: &Instrument, k: Kind) -> bool {
    has_pitch(i, k) && i.pitch.release_at == NONE && i.arp.release_at == NONE
}

/// Where an envelope can loop: (first frame, length), when the state that
/// sets the period (arpeggio and pitch positions, the sum, the arpeggio's
/// hold count, the vibrato's phase) repeats within 256 frames. Each frame's
/// state follows from the one before, so the periods repeat from there.
fn env_loop(i: &Instrument) -> Option<(usize, usize)> {
    const N: usize = 256;
    let mut keys = [(0u8, 0u8, 0i32, 0u8, 0usize); N];
    let mut mac = MacroState::note_on(i);
    for f in 0..N {
        if f > 0 {
            mac.advance(i);
        }
        let ph = if has_vib(i) { vib_phase(i, mac.frames) } else { 0 };
        let key = (mac.pos[1], mac.pos[2], mac.pitch_acc, mac.arp_hold, ph);
        if let Some(f0) = keys[..f].iter().position(|k| *k == key) {
            return Some((f0, f - f0));
        }
        keys[f] = key;
    }
    None
}

/// The vibrato's phase after `frames` frames: `MacroState::frame`'s offset
/// depends only on it (periodic once the fade is in).
fn vib_phase(i: &Instrument, frames: u32) -> usize {
    let (n, lp) = (vib_phases(i), 2 * i.vibrato.delay as usize);
    let f = frames as usize;
    if f < n {
        f
    } else {
        lp + (f - lp) % (n - lp)
    }
}



/// The vibrato moves the pitch (`MacroState::frame`).
fn has_vib(i: &Instrument) -> bool {
    i.vibrato.depth > 0 && i.vibrato.period > 0
}

/// The vibrato's phases: `delay` frames without, `delay` fading in, then
/// one period, looped (the offset depends only on `frames`, and is periodic
/// once the fade is complete).
fn vib_phases(i: &Instrument) -> usize {
    2 * i.vibrato.delay as usize + i.vibrato.period as usize
}

/// The arpeggio's smallest and largest offset (0 included).
fn arp_range(i: &Instrument) -> (i32, i32) {
    i.arp.values().iter().fold((0, 0), |(lo, hi), &v| (lo.min(v as i32), hi.max(v as i32)))
}

/// The driver plays the lane (`Driver::tick_from`: a VRC6 lane needs the chip).
fn audible(inp: &Input, lane: usize) -> bool {
    if lane >= ENGINE_LANES && !inp.vrc6 {
        return false;
    }
    let bit = 1u8 << lane;
    if inp.solo != 0 {
        inp.solo & bit != 0
    } else {
        inp.mute & bit == 0
    }
}

fn osc(lane: usize) -> Option<Osc> {
    kind_osc(kind(lane))
}

fn kind_osc(k: Kind) -> Option<Osc> {
    match k {
        Kind::Pulse => Some(Osc::Pulse),
        Kind::Tri => Some(Osc::Triangle),
        Kind::V6 => Some(Osc::Vrc6Pulse),
        Kind::Saw => Some(Osc::Saw),
        _ => None,
    }
}

/// The song needs the VRC6 build: notes on a VRC6 lane the driver plays.
pub fn uses_vrc6(inp: &Input) -> bool {
    (ENGINE_LANES..LANES).any(|l| !inp.song.lanes[l].is_empty() && audible(inp, l))
}

/// The saw's base rate for a note (`Driver::saw_rate`).
fn saw_base(inp: &Input, vol: Option<u8>) -> u8 {
    let base = vol.map_or(42, saw_rate_for_volume) as u32;
    let r = inp.params.get(LANE_SAW, ParamId::Rate) as u32;
    ((base * r + 21) / 42).min(63) as u8
}

/// The DMC sample a note plays (`Driver::dmc_sample`).
fn dmc_sample(inp: &Input, pitch: u8) -> usize {
    let sel = inp.params.get(LANE_DMC, ParamId::Sample);
    if sel < 0 {
        sample_for_pitch(pitch)
    } else {
        sel as usize
    }
}

/// A lane as the compiler tracks it (the driver's): the note sounding,
/// whether it's wanted, its macros, its instrument.
type LaneState = (Option<(u32, u8)>, bool, MacroState, Instrument);

/// The note `lane` should play at this tick, resolved: (note, instrument,
/// pitch played), as `Driver::tick_from` and `tick_lane` decide it.
fn want(inp: &Input, lane: usize, t: &FrameTick) -> Option<(Note, u8, u8)> {
    if !t.playing || !audible(inp, lane) {
        return None;
    }
    let n = Driver::note_from(inp.song.lanes[lane], t.prev, t.pos, t.from)?;
    let base = if n.inst != NONE { n.inst } else { inp.song.lane_inst[lane] };
    let (inst, pitch) = inp.song.resolve_with(base, n.pitch);
    let playable = match lane {
        LANE_DMC => inp.samples[dmc_sample(inp, pitch)].present,
        _ => osc(lane).is_none_or(|o| pitch::period_for(o, pitch).is_some()),
    };
    playable.then_some((n, inst, pitch))
}

/// Per-lane pitch range seen at note-ons (pitch + arpeggio), per oscillator.
#[derive(Clone, Copy, Debug)]
struct Range {
    lo: i32,
    hi: i32,
}

/// Compiles the song for the engine loaded with its song data at `base`
/// (`Engine::song`), over `ticks` (one per frame, from the first).
/// Returns the bytes written to `out`.
pub fn compile(inp: &Input, ticks: &[FrameTick], base: u16, out: &mut [u8]) -> Result<Stats, CompileError> {
    compile_loop(inp, ticks, None, base, out)
}

/// [`compile`], and after the last tick the song goes on as from frame
/// `loop_from` (the caller's claim: the driver plays on from there as it
/// did from `loop_from`): each lane's stream ends in a loop event to its
/// events at that frame. Refused if a lane's state after the last tick
/// differs from its state before `loop_from` (unless that frame starts a
/// note), since the engine would then not play the same.
///
/// The driver's loop is rarely a whole number of frames (its tempo against
/// NTSC's 60.0988 Hz), so its later passes fall on frames differently; a
/// loop is exact only where the caller's claim holds.
pub fn compile_loop(inp: &Input, ticks: &[FrameTick], loop_from: Option<usize>, base: u16, out: &mut [u8]) -> Result<Stats, CompileError> {
    compile_around(inp, ticks, loop_from, base, &[], out)
}

/// The most holes [`compile_around`] takes (one per DPCM sample, and a
/// ROM's shell).
pub const MAX_HOLES: usize = SAMPLE_COUNT + 1;

/// [`compile_loop`], with the data around `holes` (address ranges
/// `[start, end)`: the DPCM samples, a ROM's shell and vectors) instead of
/// stopping at the first (spec D-03: the song may spill around the
/// samples). Streams jump over a hole (an `EV_LOOP` to its end); a table
/// or an instrument goes in one piece after it. `Stats::bytes` is the
/// data's extent from `base`, holes included; what is in the holes is the
/// caller's (it overwrites them). The header must come before any hole.
pub fn compile_around(inp: &Input, ticks: &[FrameTick], loop_from: Option<usize>, base: u16, holes: &[(u16, u16)], out: &mut [u8]) -> Result<Stats, CompileError> {
    // Offsets from `base`, sorted, touching ones merged.
    let mut hs = [(0usize, 0usize); MAX_HOLES];
    let mut n = 0;
    for &(a, b) in holes.iter().filter(|h| h.1 > h.0 && h.1 > base) {
        if n == MAX_HOLES {
            return Err(CompileError::Unsupported("more holes than samples"));
        }
        hs[n] = ((a.max(base) - base) as usize, (b - base) as usize);
        n += 1;
    }
    let hs = &mut hs[..n];
    hs.sort_unstable();
    let mut m = 0;
    for i in 0..hs.len() {
        if m > 0 && hs[i].0 <= hs[m - 1].1 {
            hs[m - 1].1 = hs[m - 1].1.max(hs[i].1);
        } else {
            hs[m] = hs[i];
            m += 1;
        }
    }
    compile_in(inp, ticks, loop_from, base, &hs[..m], None, None, out, None).map(|(st, _)| st)
}

/// EE2 (batch 6 spec §5.2, "GE2"): the song data for a game, which its own
/// linker places. [`compile_loop`] (no holes: a game puts the DPCM samples
/// in a segment of their own), for the engine build `vrc6` (a song that
/// plays no VRC6 lane can be compiled for the VRC6 build, to share one
/// player with VRC6 songs; the other way round is refused), with every
/// pointer the data holds listed in `relocs` ([`Reloc`]): written with a
/// label in place of `base`, the data plays wherever it is put. Returns
/// the stats and how many pointers were listed. The bytes are exactly
/// [`compile_loop`]'s when `vrc6` is the song's own build.
///
/// `dmc_map`: each DPCM slot's number in the DMC's note bytes (a game with
/// several songs reads one sample table they share, EE2); `None`: the slot.
#[allow(clippy::too_many_arguments)]
pub fn compile_relocatable(inp: &Input, ticks: &[FrameTick], loop_from: Option<usize>, base: u16, vrc6: bool, dmc_map: Option<&[u8; SAMPLE_COUNT]>, out: &mut [u8], relocs: &mut [Reloc]) -> Result<(Stats, usize), CompileError> {
    compile_in(inp, ticks, loop_from, base, &[], Some(vrc6), dmc_map, out, Some(relocs))
}

#[allow(clippy::too_many_arguments)]
fn compile_in(inp: &Input, ticks: &[FrameTick], loop_from: Option<usize>, base: u16, holes: &[(usize, usize)], build: Option<bool>, dmc_map: Option<&[u8; SAMPLE_COUNT]>, out: &mut [u8], rel: Option<&mut [Reloc]>) -> Result<(Stats, usize), CompileError> {
    if loop_from.is_some_and(|f| f >= ticks.len()) {
        return Err(CompileError::Unsupported("a loop to a frame past the end"));
    }
    for lane in 0..LANES {
        if !inp.song.auto[lane].is_empty() && audible(inp, lane) && !inp.song.lanes[lane].is_empty() {
            return Err(CompileError::Unsupported("automation (T47b)"));
        }
    }
    let vrc6 = match build {
        Some(false) if uses_vrc6(inp) => return Err(CompileError::Unsupported("a VRC6 song for the 2A03 build")),
        Some(b) => b,
        None => uses_vrc6(inp),
    };
    let h = Header::new(vrc6);
    let lanes = h.lanes as usize;
    // Nothing past $FFFF: the data must fit the address space from `base`.
    let room = (0x10000 - base as usize).min(out.len());
    let mut o = Out { buf: &mut out[..room], len: 0, base, holes, rel, n_rel: 0 };
    for _ in 0..h.len {
        o.push(0)?;
    }
    if o.hole_in(0, o.len).is_some() {
        return Err(CompileError::TooBig);
    }
    let p = inp.params;
    // Channel constants.
    for lane in 0..lanes {
        let level = p.get(lane, ParamId::Volume) as u8;
        let env = lane_env(inp, lane);
        let mode = match env {
            0 => 0x80,
            1 => 0x00,
            _ => 0x20,
        };
        let duty = match kind(lane) {
            Kind::Pulse => (p.get(lane, ParamId::Duty) as u8) << 6,
            Kind::Noise => ((p.get(lane, ParamId::NoiseMode) != 0) as u8) << 7,
            Kind::Dmc => (p.get(lane, ParamId::Loop) != 0) as u8,
            Kind::V6 => match p.get(lane, ParamId::Duty) {
                d @ 0..=7 => (d as u8) << 4,
                _ => 0xF0,
            },
            Kind::Tri | Kind::Saw => 0,
        };
        let s = p.get(lane, ParamId::Sweep);
        let sweep = if s == 0 { 0x08 } else { 0x80 | ((p.get(lane, ParamId::SweepRate) as u8) << 4) | if s < 0 { 0x08 } else { 0 } | s.unsigned_abs() as u8 };
        o.set((h.level as usize) + lane, level);
        o.set((h.mode as usize) + lane, mode);
        o.set((h.duty as usize) + lane, duty);
        o.set((h.sweep as usize) + lane, sweep);
    }
    // DPCM samples: control (loop, rate), address, length.
    let rate = p.get(LANE_DMC, ParamId::Rate) as u8;
    let lp = ((p.get(LANE_DMC, ParamId::Loop) != 0) as u8) << 6;
    for (i, s) in inp.samples.iter().enumerate() {
        let at = h.samp as usize + 3 * i;
        o.set(at, lp | s.rate.unwrap_or(rate));
        o.set(at + 1, s.addr_reg);
        o.set(at + 2, s.len_reg);
    }

    let mut insts = Insts { keys: [(0, Kind::Dmc); MAX_INST], range: [None; MAX_INST], acc: [None; MAX_INST], slot: [NONE; MAX_INST], env: [[0; 128]; MAX_ENV], n_env: 0, n: 0 };
    let mut ranges = [None::<Range>; 4]; // pulse, triangle, VRC6 pulse, saw
    // The saw's rate rows: the base rates its notes use.
    let mut saw_rows = [0u8; 16];
    let mut n_rows = 0usize;
    let mut stats = Stats::default();
    let stream_start = o.len;
    for lane in 0..lanes {
        o.stream_start();
        let start = o.len;
        let rel_start = o.n_rel;
        let level = p.get(lane, ParamId::Volume) as u8;
        let env = lane_env(inp, lane);
        // The lane's state as the driver keeps it.
        let mut cur: Option<(u32, u8)> = None;
        let mut wanting = false;
        let mut instr = Instrument::PLAIN;
        let mut mac = MacroState::default();
        let mut cur_idx = 0usize;
        let mut cur_pitch = 0u8;
        // What the engine holds already.
        let (mut sent_inst, mut sent_vol) = (None::<u8>, None::<u8>);
        let mut wait: u32 = 0;
        let mut any = false;
        let flush = |o: &mut Out, wait: &mut u32| -> Result<(), CompileError> {
            while *wait > 0 {
                let n = (*wait).min(255);
                o.ev(&[EV_WAIT, n as u8])?;
                *wait -= n;
            }
            Ok(())
        };
        // At the loop's frame: where its events start, the lane's state
        // before it, and whether it starts a note there.
        let mut mark: Option<(usize, LaneState, bool)> = None;
        for (k, t) in ticks.iter().enumerate() {
            let w = want(inp, lane, t);
            if loop_from == Some(k) {
                flush(&mut o, &mut wait)?;
                let starts = matches!(w, Some((n, _, _)) if cur != Some((n.start, n.pitch)));
                mark = Some((o.len, (cur, wanting, mac, instr), starts));
                // Sent again after the loop's frame (the end may differ).
                (sent_inst, sent_vol) = (None, None);
            }
            match w {
                Some((n, inst, pitch)) if cur != Some((n.start, n.pitch)) => {
                    let i = song_inst(inp.song, inst);
                    check_inst(&i, kind(lane))?;
                    let idx = insts.index(inst, kind(lane))?;
                    cur_idx = idx as usize;
                    cur_pitch = pitch;
                    flush(&mut o, &mut wait)?;
                    any = true;
                    if sent_inst != Some(idx) {
                        // The instrument's index until its address is known (`patch_insts`).
                        o.ev(&[EV_INST, idx, 0])?;
                        sent_inst = Some(idx);
                    }
                    let byte = match kind(lane) {
                        Kind::Saw => {
                            // The note's rate row (its offset in the rows).
                            let b = saw_base(inp, n.volume);
                            let row = match saw_rows[..n_rows].iter().position(|&x| x == b) {
                                Some(r) => r,
                                None => {
                                    saw_rows[n_rows] = b; // at most 16 bases: 16 volumes
                                    n_rows += 1;
                                    n_rows - 1
                                }
                            };
                            let v = (row * 16) as u8;
                            if sent_vol != Some(v) {
                                o.ev(&[EV_VOL, v])?;
                                sent_vol = Some(v);
                            }
                            pitch
                        }
                        Kind::Pulse | Kind::Noise | Kind::V6 => {
                            // The volume the engine scales (Driver::env_bits).
                            // × 16 where the engine scales it; as is for a hardware decay's speed.
                            let v = if !i.volume.is_empty() || env == 0 { n.volume.map_or(15, |v| v.min(15)) << 4 } else { n.volume.map_or(level, |v| v.min(15)) };
                            if sent_vol != Some(v) {
                                o.ev(&[EV_VOL, v])?;
                                sent_vol = Some(v);
                            }
                            if kind(lane) == Kind::Noise {
                                let np = p.get(LANE_NOISE, ParamId::NoisePeriod);
                                if np < 0 { pitch::noise_index_for(pitch) } else { np as u8 }
                            } else {
                                pitch
                            }
                        }
                        Kind::Tri => pitch,
                        Kind::Dmc => {
                            let s = dmc_sample(inp, pitch);
                            dmc_map.map_or(s as u8, |m| m[s])
                        }
                    };
                    if let Some(k) = match kind(lane) {
                        Kind::Pulse => Some(0),
                        Kind::Tri => Some(1),
                        Kind::V6 => Some(2),
                        Kind::Saw => Some(3),
                        _ => None,
                    } {
                        let (alo, ahi) = arp_range(&i);
                        let (lo, hi) = (pitch as i32 + alo, pitch as i32 + ahi);
                        let own = has_vib(&i) || has_pitch(&i, kind(lane));
                        let (lo, hi) = if env_mode(&i, kind(lane)) { (pitch as i32, pitch as i32) } else { (lo, hi) };
                        let r = if own { &mut insts.range[idx as usize] } else { &mut ranges[k] };
                        *r = Some(match *r {
                            Some(r) => Range { lo: r.lo.min(lo), hi: r.hi.max(hi) },
                            None => Range { lo, hi },
                        });
                    }
                    if byte > EV_NOTE_MAX {
                        return Err(CompileError::Unsupported("a note above 127"));
                    }
                    o.ev(&[byte])?;
                    stats.note_ons += 1;
                    cur = Some((n.start, n.pitch));
                    wanting = true;
                    instr = i;
                    mac = MacroState::note_on(&instr);
                    see(&mut insts, cur_idx, &instr, kind(lane), &mac, cur_pitch)?;
                }
                Some(_) => {
                    if !wanting {
                        flush(&mut o, &mut wait)?;
                        o.ev(&[EV_HOLD])?;
                        wanting = true;
                    } else {
                        wait += 1;
                    }
                    mac.advance(&instr);
                    see(&mut insts, cur_idx, &instr, kind(lane), &mac, cur_pitch)?;
                }
                None if cur.is_some() => {
                    if wanting {
                        flush(&mut o, &mut wait)?;
                        o.ev(&[EV_REL])?;
                        wanting = false;
                    } else {
                        wait += 1;
                    }
                    // The tail as the engine will play it, to know when it ends.
                    if instr.has_release() && lane != LANE_DMC {
                        if mac.released {
                            mac.advance(&instr);
                            see(&mut insts, cur_idx, &instr, kind(lane), &mac, cur_pitch)?;
                        } else {
                            mac.release(&instr);
                        }
                        if mac.done(&instr) {
                            cur = None;
                        }
                    } else {
                        cur = None;
                    }
                }
                None => wait += 1,
            }
        }
        if any {
            match mark {
                Some((at, before, starts)) => {
                    if !starts && before != (cur, wanting, mac, instr) {
                        return Err(CompileError::Unsupported("a loop where a lane's state differs from the loop's start"));
                    }
                    flush(&mut o, &mut wait)?;
                    let to = at_addr(base, at)?;
                    o.ev(&[EV_LOOP, to as u8, (to >> 8) as u8])?;
                    o.rel(o.len - 2, o.len - 1, at as i32)?;
                }
                None => o.ev(&[EV_END])?,
            }
            let addr = at_addr(base, start)?;
            o.set(h.spl as usize + lane, addr as u8);
            o.set(h.sph as usize + lane, (addr >> 8) as u8);
            o.rel(h.spl as usize + lane, h.sph as usize + lane, start as i32)?;
        } else {
            (o.len, o.n_rel) = (start, rel_start);
        }
    }
    stats.stream_bytes = o.len - stream_start;

    // Instruments, then their addresses into the streams.
    let mut blocks = [0usize; MAX_INST];
    let mut addrs = [0u16; MAX_INST];
    for k in 0..insts.n {
        let (inst, kd) = insts.keys[k];
        let at = o.place(|o| write_inst(o, &song_inst(inp.song, inst), kd, insts.range[k]))?;
        addrs[k] = at_addr(base, at)?;
        blocks[k] = at + I_VIB_BLOCK as usize;
    }
    stats.instruments = insts.n;
    patch_insts(&mut o, &h, base, &addrs)?;
    // Vibrato blocks.
    for k in 0..insts.n {
        let (inst, kd) = insts.keys[k];
        let i = song_inst(inp.song, inst);
        let Some(osc) = kind_osc(kd) else { continue };
        let Some(r) = insts.range[k].filter(|_| has_vib(&i) && !env_mode(&i, kd)) else { continue };
        let at = o.place(|o| write_vib_block(o, &i, osc, r, base))?;
        o.set16(blocks[k], at_addr(base, at)?);
        o.rel(blocks[k], blocks[k] + 1, at as i32)?;
        let head = blocks[k] - I_VIB_BLOCK as usize;
        o.set(head + I_VIB_BASE as usize, r.lo as u8);
        stats.table_bytes += o.len - at;
    }

    // Pitch macro tables: per instrument, the period of every 1/16 semitone
    // from its lowest note and sum to its highest (low byte, high byte; none: $FF).
    for k in 0..insts.n {
        let (inst, kd) = insts.keys[k];
        let i = song_inst(inp.song, inst);
        let (Some(osc), Some(r), Some(acc)) = (kind_osc(kd), insts.range[k], insts.acc[k]) else { continue };
        if !has_pitch(&i, kd) || env_mode(&i, kd) {
            continue;
        }
        let head = blocks[k] - I_VIB_BLOCK as usize;
        let n = 16 * (r.hi - r.lo) + (acc.hi - acc.lo) + 1;
        let at = o.place(|o| {
            for j in 0..n {
                let t = pitch::period_for_f(osc, (16 * r.lo + acc.lo + j) as f64 / 16.0);
                o.push(t.map_or(0, |t| t as u8))?;
                o.push(t.map_or(0xFF, |t| (t >> 8) as u8))?;
            }
            Ok(())
        })?;
        o.set16(head + I_PTAB as usize, (base as i32 + at as i32 - 2 * acc.lo) as u16);
        o.rel(head + I_PTAB as usize, head + I_PTAB as usize + 1, at as i32 - 2 * acc.lo)?;
        stats.table_bytes += o.len - at;
    }

    // Envelopes: per note played, its period at each frame from the
    // note-on (`MacroState::frame` and `Driver::period`, exactly), as many
    // frames as the engine plays it, or up to a loop marker; and the table
    // of their addresses.
    for k in 0..insts.n {
        if insts.slot[k] == NONE {
            continue;
        }
        let (inst, kd) = insts.keys[k];
        let i = song_inst(inp.song, inst);
        let (Some(osc), Some(r)) = (kind_osc(kd), insts.range[k]) else { continue };
        let lens = &insts.env[insts.slot[k] as usize];
        let head = blocks[k] - I_VIB_BLOCK as usize;
        let lp = env_loop(&i);
        let at = o.place(|o| {
            let at = o.len;
            for _ in r.lo..=r.hi {
                o.push(0)?;
                o.push(0)?;
            }
            for note in r.lo..=r.hi {
                let n = lens[note as usize] as usize;
                if n == 0 {
                    continue;
                }
                let entries = at_addr(base, o.len)?;
                let (slot, e_at) = (at + 2 * (note - r.lo) as usize, o.len);
                o.set16(slot, entries);
                o.rel(slot, slot + 1, e_at as i32)?;
                let (count, back) = match lp {
                    Some((f0, len)) if n > f0 + len => (f0 + len, Some(f0)),
                    _ => (n, None),
                };
                let mut mac = MacroState::note_on(&i);
                for f in 0..count {
                    if f > 0 {
                        mac.advance(&i);
                    }
                    let fr = mac.frame(&i);
                    let t = driver_period(osc, note as u8, fr.arp, fr.fine);
                    o.push(t.map_or(0, |t| t as u8))?;
                    o.push(t.map_or(0xFF, |t| (t >> 8) as u8))?;
                }
                if let Some(f0) = back {
                    let to = entries.checked_add(2 * f0 as u16).ok_or(CompileError::TooBig)?;
                    let lo = o.len;
                    o.push(to as u8)?;
                    o.push(E_LOOP)?;
                    o.push((to >> 8) as u8)?;
                    o.rel(lo, lo + 2, (e_at + 2 * f0) as i32)?;
                }
            }
            Ok(())
        })?;
        o.set16(head + I_ETAB as usize, (base as i32 + at as i32 - 2 * r.lo) as u16);
        o.rel(head + I_ETAB as usize, head + I_ETAB as usize + 1, at as i32 - 2 * r.lo)?;
        stats.table_bytes += o.len - at;
    }

    // Period tables (pitch + arpeggio -> period; none: high byte $FF).
    let tables_at = o.len;
    let vib_bytes = stats.table_bytes;
    // (the tables' addresses, their first note's offset)
    let tabs = [(h.pt_pulse, h.pt_pulse_first, Osc::Pulse), (h.pt_tri, h.pt_tri_first, Osc::Triangle), (h.pt_v6, h.pt_v6 + 4, Osc::Vrc6Pulse), (h.pt_saw, h.pt_saw + 4, Osc::Saw)];
    for (k, (h, first, osc)) in tabs.into_iter().enumerate() {
        let Some(r) = ranges[k] else { continue };
        let count = (r.hi - r.lo + 1) as usize;
        if count > 256 {
            return Err(CompileError::Unsupported("an arpeggio range above 256 notes"));
        }
        let lo_at = o.place(|o| {
            for v in r.lo..=r.hi {
                o.push(pitch::period_for_f(osc, v as f64).map_or(0, |t| t as u8))?;
            }
            for v in r.lo..=r.hi {
                o.push(pitch::period_for_f(osc, v as f64).map_or(0xFF, |t| (t >> 8) as u8))?;
            }
            Ok(())
        })?;
        let hi_at = lo_at + count;
        o.set16(h as usize, at_addr(base, lo_at)?);
        o.set16(h as usize + 2, at_addr(base, hi_at)?);
        o.rel(h as usize, h as usize + 1, lo_at as i32)?;
        o.rel(h as usize + 2, h as usize + 3, hi_at as i32)?;
        o.set(first as usize, r.lo as u8);
    }
    // The saw's rate rows: per base rate b, the rate at each volume macro
    // value v (`Driver::apply`: (b × v + 7) / 15; at 15, b itself).
    if n_rows > 0 {
        let at = o.place(|o| {
            for &b in &saw_rows[..n_rows] {
                for v in 0..16u32 {
                    o.push(((b as u32 * v + 7) / 15) as u8)?;
                }
            }
            Ok(())
        })?;
        o.set16(h.sawt as usize, at_addr(base, at)?);
        o.rel(h.sawt as usize, h.sawt as usize + 1, at as i32)?;
    }
    stats.table_bytes = vib_bytes + o.len - tables_at;
    stats.bytes = o.len;
    stats.vrc6 = vrc6;
    Ok((stats, o.n_rel))
}

/// The address of the song data's byte `at` loaded at `base`; past $FFFF,
/// `TooBig`.
fn at_addr(base: u16, at: usize) -> Result<u16, CompileError> {
    u16::try_from(at).ok().and_then(|a| base.checked_add(a)).ok_or(CompileError::TooBig)
}

/// Replaces each `EV_INST`'s index with the instrument's address, walking
/// every lane's stream from the header (over a hole: an `EV_LOOP` forward;
/// the song's loop goes back, and ends the stream).
fn patch_insts(o: &mut Out, h: &Header, base: u16, addrs: &[u16; MAX_INST]) -> Result<(), CompileError> {
    for lane in 0..h.lanes as usize {
        let hi = o.buf[h.sph as usize + lane];
        if hi == 0 {
            continue;
        }
        let mut at = (u16::from_le_bytes([o.buf[h.spl as usize + lane], hi]) - base) as usize;
        loop {
            match o.buf[at] {
                EV_LOOP => {
                    let to = (u16::from_le_bytes([o.buf[at + 1], o.buf[at + 2]]) - base) as usize;
                    if to <= at {
                        break;
                    }
                    at = to;
                }
                EV_END => break,
                EV_INST => {
                    let to = addrs[o.buf[at + 1] as usize];
                    o.set16(at + 1, to);
                    o.rel(at + 1, at + 2, (to - base) as i32)?;
                    at += 3;
                }
                EV_VOL | EV_WAIT => at += 2,
                _ => at += 1,
            }
        }
    }
    Ok(())
}

/// The lane's envelope mode: the control on the 2A03 pulse and noise;
/// constant volume (0) on the VRC6 pulse, which has no envelope.
fn lane_env(inp: &Input, lane: usize) -> i32 {
    match kind(lane) {
        Kind::Pulse | Kind::Noise => inp.params.get(lane, ParamId::Envelope),
        _ => 0,
    }
}

/// `Song::instrument`, with `NONE` (or out of range) as the plain one.
fn song_inst(song: &Song, idx: u8) -> Instrument {
    *song.instrument(idx)
}

fn write_inst(o: &mut Out, i: &Instrument, k: Kind, vib_range: Option<Range>) -> Result<(), CompileError> {
    let start = o.len;
    let vol = k != Kind::Dmc && !i.volume.is_empty();
    let env = env_mode(i, k);
    // An envelope holds the arpeggio, the pitch macro and the vibrato.
    let arp = matches!(k, Kind::Pulse | Kind::Tri | Kind::Noise | Kind::V6 | Kind::Saw) && !i.arp.is_empty() && !env;
    let duty = matches!(k, Kind::Pulse | Kind::Noise | Kind::V6) && !i.duty.is_empty();
    let rel = vol && i.volume.has_release();
    let vib = matches!(k, Kind::Pulse | Kind::Tri | Kind::V6 | Kind::Saw) && has_vib(i) && !env;
    let pitch = has_pitch(i, k) && !env;
    let bit = |on: bool, b: u8| if on { b } else { 0 };
    let flags = bit(vol, I_VOL) | bit(arp, I_ARP) | bit(duty, I_DUTY) | bit(rel, I_RELEASE) | bit(vib, I_VIB) | bit(pitch, I_PITCH) | bit(env, I_ENV);
    o.push(flags)?;
    // The speed only matters with an arpeggio (the engine's fast path).
    o.push(if arp { i.arp_speed.clamp(1, crate::instrument::ARP_SPEED_MAX) } else { 1 })?;
    let offs = o.len;
    for _ in 2..I_HEADER {
        o.push(0)?;
    }
    if vib {
        // The phase (× 2), looping after the fade.
        o.set(start + I_VIB_LOOP as usize, 4 * i.vibrato.delay);
        o.set(start + I_VIB_PHASES as usize, 2 * vib_phases(i) as u8);
        // Per phase: the same periods as every phase that can come before
        // it (the one before; the last one too, for the loop's start).
        o.set(start + I_VIB_SAME as usize, (o.len - start) as u8);
        let (n, lp) = (vib_phases(i), 2 * i.vibrato.delay as usize);
        let osc = kind_osc(k).unwrap_or(Osc::Saw);
        let same = |a: usize, b: usize| vib_range.is_some_and(|r| (r.lo..=r.hi).all(|v| vib_period(osc, v, vib_fine(i, a)) == vib_period(osc, v, vib_fine(i, b))));
        for ph in 0..n {
            let s = (ph == 0 || same(ph, ph - 1)) && (ph != lp || same(ph, n - 1));
            o.push(s as u8)?;
        }
    }
    let seqs: [(bool, &Seq); 4] = [(vol, &i.volume), (arp, &i.arp), (duty, &i.duty), (pitch, &i.pitch)];
    for (slot, (on, s)) in seqs.into_iter().enumerate() {
        if !on {
            continue;
        }
        let off = o.len - start;
        o.set(if slot == 3 { start + I_PSEQ as usize } else { offs + slot }, off as u8);
        if slot == 3 {
            o.set(start + I_PBASE as usize, vib_range.map_or(0, |r| r.lo as u8));
        }
        // Seq::step, release_pos and finished, decided here once.
        let (lp, rl, last) = (s.loop_at, s.release_at, s.len - 1);
        let held = if lp != NONE && lp <= rl { lp } else { rl };
        let end_held = if lp != NONE { lp } else { last };
        let end_rel = if lp != NONE && (rl == NONE || lp > rl) { lp } else { last };
        let (stop_h, jump_h) = if rl != NONE { (rl, held) } else { (last, end_held) };
        let relpos = if rl != NONE && rl + 1 < s.len { rl + 1 } else { NONE };
        let can_end = !(lp != NONE && rl != NONE && lp > rl);
        for b in [stop_h, jump_h, last, end_rel, relpos, can_end as u8] {
            o.push(b)?;
        }
        for &v in s.values() {
            let b = match slot {
                0 => v.clamp(0, 15) as u8,
                1 if k == Kind::Noise => v.clamp(-16, 16) as u8,
                1 | 3 => v as u8,
                2 if k == Kind::Noise => ((v.clamp(0, 16) != 0) as u8) << 7,
                2 if k == Kind::V6 => duty_vrc6(v.clamp(0, 16) as u8) << 4,
                _ => duty_2a03(v.clamp(0, 16) as u8) << 6,
            };
            o.push(b)?;
        }
    }
    if o.len - start > 255 {
        return Err(CompileError::Unsupported("an instrument above 255 bytes"));
    }
    Ok(())
}

/// The periods under vibrato: per phase, a row of `r`'s notes (each its
/// low and high byte; none: $FF high), each exactly the driver's `period`
/// (`MacroState::frame`'s float offset). Identical rows are stored once.
fn write_vib_block(o: &mut Out, i: &Instrument, osc: Osc, r: Range, base: u16) -> Result<(), CompileError> {
    let phases = vib_phases(i);
    let notes = (r.hi - r.lo + 1) as usize;
    if notes > 128 {
        return Err(CompileError::Unsupported("an arpeggio range above 128 notes under vibrato"));
    }
    let ptrs = o.len;
    for _ in 0..2 * phases {
        o.push(0)?;
    }
    let mut rows = [0usize; 128];
    for ph in 0..phases {
        let fine = vib_fine(i, ph);
        let mut new = [0u8; 256];
        for (k, v) in (r.lo..=r.hi).enumerate() {
            let t = vib_period(osc, v, fine);
            new[2 * k] = t.map_or(0, |t| t as u8);
            new[2 * k + 1] = t.map_or(0xFF, |t| (t >> 8) as u8);
        }
        let new = &new[..2 * notes];
        // The same row as an earlier phase (no vibrato yet, or a repeat): share it.
        let row = match rows[..ph].iter().copied().find(|&p| &o.buf[p..p + 2 * notes] == new) {
            Some(p) => p,
            None => {
                let at = o.len;
                for &b in new {
                    o.push(b)?;
                }
                at
            }
        };
        rows[ph] = row;
        o.set16(ptrs + 2 * ph, at_addr(base, row)?);
        o.rel(ptrs + 2 * ph, ptrs + 2 * ph + 1, row as i32)?;
    }
    Ok(())
}

/// Records, for a frame the engine plays, the pitch macro's sum where the
/// engine looks a period up; or, from an envelope, that the note's
/// envelope reaches this frame.
fn see(insts: &mut Insts, idx: usize, i: &Instrument, k: Kind, mac: &MacroState, pitch: u8) -> Result<(), CompileError> {
    if env_mode(i, k) {
        if insts.slot[idx] == NONE {
            if insts.n_env == MAX_ENV {
                return Err(CompileError::Unsupported("more than 16 instruments with a pitch macro and vibrato"));
            }
            insts.slot[idx] = insts.n_env as u8;
            insts.n_env += 1;
        }
        let n = &mut insts.env[insts.slot[idx] as usize][pitch as usize];
        let f = u16::try_from(mac.frames + 1).map_err(|_| CompileError::Unsupported("a note of more than 65,535 frames"))?;
        *n = (*n).max(f);
    } else if has_pitch(i, k) {
        let s = mac.pitch_acc;
        let r = &mut insts.acc[idx];
        *r = Some(r.map_or(Range { lo: s, hi: s }, |r| Range { lo: r.lo.min(s), hi: r.hi.max(s) }));
    }
    Ok(())
}

/// `Driver::period` (a console channel has no detune).
fn driver_period(osc: Osc, pitch: u8, arp: i32, fine: f64) -> Option<u16> {
    if arp == 0 && fine == 0.0 {
        return pitch::period_for(osc, pitch);
    }
    pitch::period_for_f(osc, pitch as f64 + arp as f64 + fine)
}

/// The vibrato's fine pitch at `phase` (`MacroState::frame`).
fn vib_fine(i: &Instrument, phase: usize) -> f64 {
    MacroState { frames: phase as u32, ..MacroState::default() }.frame(i).fine
}

/// `Driver::period` for note + arpeggio `v` with the fine offset `fine`.
fn vib_period(osc: Osc, v: i32, fine: f64) -> Option<u16> {
    if fine == 0.0 {
        // Exactly the plain table's value (a sounding note is playable).
        pitch::period_for_f(osc, v as f64)
    } else {
        pitch::period_for_f(osc, v as f64 + fine)
    }
}
