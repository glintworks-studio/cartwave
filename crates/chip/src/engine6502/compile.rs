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
//! **Layout** at the song's address: the header (`engine::H_*`), the
//! streams, the instrument table and instruments, the period tables.
//! Instruments are compiled per channel kind (pulse duty pre-mapped to its
//! four values, the noise "duty" to its mode bit, the noise arpeggio clamped
//! to ±16, which changes no result since the index is clamped to 0..=15).
//!
//! `no_std`, no allocation: the output goes into the caller's buffer.

use super::engine::*;
use crate::driver::{Driver, Note, ParamId, Params, Song, LANES, LANE_DMC, LANE_NOISE, LANE_P1, LANE_P2, LANE_TRI};
use crate::instrument::{duty_2a03, Instrument, MacroState, Seq, NONE, SEQ_LEN};
use crate::pitch::{self, Osc};
use crate::samples::{sample_for_pitch, SampleRef, SAMPLE_COUNT};

/// The 2A03's lanes the engine plays.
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
    /// The VRC6 is present (its lanes are T48's).
    pub vrc6: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompileError {
    /// The song uses something the engine doesn't do yet (T47b, T48).
    Unsupported(&'static str),
    /// The output buffer is too small.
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
}

struct Out<'o> {
    buf: &'o mut [u8],
    len: usize,
}

impl Out<'_> {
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pulse,
    Tri,
    Noise,
    Dmc,
}

fn kind(lane: usize) -> Kind {
    match lane {
        LANE_P1 | LANE_P2 => Kind::Pulse,
        LANE_TRI => Kind::Tri,
        LANE_NOISE => Kind::Noise,
        _ => Kind::Dmc,
    }
}

/// The instruments used, per channel kind, with the notes (+ arpeggio)
/// a vibrato instrument plays (its period block's columns).
struct Insts {
    keys: [(u8, Kind); MAX_INST],
    range: [Option<Range>; MAX_INST],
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

/// Checks an instrument the engine is to play.
fn check_inst(i: &Instrument) -> Result<(), CompileError> {
    if !i.pitch.is_empty() {
        return Err(CompileError::Unsupported("pitch macro (T47b)"));
    }
    if has_vib(i) && vib_phases(i) > 128 {
        return Err(CompileError::Unsupported("a vibrato delay above 63 frames"));
    }
    for s in [&i.volume, &i.arp, &i.duty] {
        check_seq(s)?;
    }
    Ok(())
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

fn audible(inp: &Input, lane: usize) -> bool {
    let bit = 1u8 << lane;
    if inp.solo != 0 {
        inp.solo & bit != 0
    } else {
        inp.mute & bit == 0
    }
}

fn osc(lane: usize) -> Option<Osc> {
    match lane {
        LANE_P1 | LANE_P2 => Some(Osc::Pulse),
        LANE_TRI => Some(Osc::Triangle),
        _ => None,
    }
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
    for lane in 0..LANES {
        if !inp.song.auto[lane].is_empty() && audible(inp, lane) && !inp.song.lanes[lane].is_empty() {
            return Err(CompileError::Unsupported("automation (T47b)"));
        }
    }
    if inp.vrc6 && (ENGINE_LANES..LANES).any(|l| !inp.song.lanes[l].is_empty() && audible(inp, l)) {
        return Err(CompileError::Unsupported("VRC6 (T48)"));
    }
    if ticks.iter().any(|t| !t.playing) {
        return Err(CompileError::Unsupported("stopping (T47b)"));
    }
    let mut o = Out { buf: out, len: 0 };
    for _ in 0..HEADER_LEN {
        o.push(0)?;
    }
    let p = inp.params;
    // Channel constants.
    for lane in 0..ENGINE_LANES {
        let level = p.get(lane, ParamId::Volume) as u8;
        let env = p.get(lane, ParamId::Envelope);
        let mode = match env {
            0 => 0x80,
            1 => 0x00,
            _ => 0x20,
        };
        let duty = match kind(lane) {
            Kind::Pulse => (p.get(lane, ParamId::Duty) as u8) << 6,
            Kind::Noise => ((p.get(lane, ParamId::NoiseMode) != 0) as u8) << 7,
            Kind::Dmc => (p.get(lane, ParamId::Loop) != 0) as u8,
            Kind::Tri => 0,
        };
        let s = p.get(lane, ParamId::Sweep);
        let sweep = if s == 0 { 0x08 } else { 0x80 | ((p.get(lane, ParamId::SweepRate) as u8) << 4) | if s < 0 { 0x08 } else { 0 } | s.unsigned_abs() as u8 };
        o.set(H_LEVEL as usize + lane, level);
        o.set(H_MODE as usize + lane, mode);
        o.set(H_DUTY as usize + lane, duty);
        o.set(H_SWEEP as usize + lane, sweep);
    }
    // DPCM samples: control (loop, rate), address, length.
    let rate = p.get(LANE_DMC, ParamId::Rate) as u8;
    let lp = ((p.get(LANE_DMC, ParamId::Loop) != 0) as u8) << 6;
    for (i, s) in inp.samples.iter().enumerate() {
        let at = H_SAMP as usize + 3 * i;
        o.set(at, lp | s.rate.unwrap_or(rate));
        o.set(at + 1, s.addr_reg);
        o.set(at + 2, s.len_reg);
    }

    let mut insts = Insts { keys: [(0, Kind::Dmc); MAX_INST], range: [None; MAX_INST], n: 0 };
    let mut ranges = [None::<Range>; 2]; // pulse, triangle
    let mut stats = Stats::default();
    let stream_start = o.len;
    for lane in 0..ENGINE_LANES {
        let start = o.len;
        let level = p.get(lane, ParamId::Volume) as u8;
        let env = p.get(lane, ParamId::Envelope);
        // The lane's state as the driver keeps it.
        let mut cur: Option<(u32, u8)> = None;
        let mut wanting = false;
        let mut instr = Instrument::PLAIN;
        let mut mac = MacroState::default();
        // What the engine holds already.
        let (mut sent_inst, mut sent_vol) = (None::<u8>, None::<u8>);
        let mut wait: u32 = 0;
        let mut any = false;
        let flush = |o: &mut Out, wait: &mut u32| -> Result<(), CompileError> {
            while *wait > 0 {
                let n = (*wait).min(255);
                o.push(EV_WAIT)?;
                o.push(n as u8)?;
                *wait -= n;
            }
            Ok(())
        };
        for t in ticks {
            let w = want(inp, lane, t);
            match w {
                Some((n, inst, pitch)) if cur != Some((n.start, n.pitch)) => {
                    let i = song_inst(inp.song, inst);
                    check_inst(&i)?;
                    let idx = insts.index(inst, kind(lane))?;
                    flush(&mut o, &mut wait)?;
                    any = true;
                    if sent_inst != Some(idx) {
                        o.push(EV_INST)?;
                        o.push(idx)?;
                        sent_inst = Some(idx);
                    }
                    let byte = match kind(lane) {
                        Kind::Pulse | Kind::Noise => {
                            // The volume the engine scales (Driver::env_bits).
                            let v = if !i.volume.is_empty() || env == 0 { n.volume.map_or(15, |v| v.min(15)) } else { n.volume.map_or(level, |v| v.min(15)) };
                            if sent_vol != Some(v) {
                                o.push(EV_VOL)?;
                                o.push(v)?;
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
                        Kind::Dmc => dmc_sample(inp, pitch) as u8,
                    };
                    if let Some(k) = match kind(lane) {
                        Kind::Pulse => Some(0),
                        Kind::Tri => Some(1),
                        _ => None,
                    } {
                        let (alo, ahi) = arp_range(&i);
                        let (lo, hi) = (pitch as i32 + alo, pitch as i32 + ahi);
                        let r = if has_vib(&i) { &mut insts.range[idx as usize] } else { &mut ranges[k] };
                        *r = Some(match *r {
                            Some(r) => Range { lo: r.lo.min(lo), hi: r.hi.max(hi) },
                            None => Range { lo, hi },
                        });
                    }
                    if byte > EV_NOTE_MAX {
                        return Err(CompileError::Unsupported("a note above 127"));
                    }
                    o.push(byte)?;
                    stats.note_ons += 1;
                    cur = Some((n.start, n.pitch));
                    wanting = true;
                    instr = i;
                    mac = MacroState::note_on(&instr);
                }
                Some(_) => {
                    if !wanting {
                        flush(&mut o, &mut wait)?;
                        o.push(EV_HOLD)?;
                        wanting = true;
                    } else {
                        wait += 1;
                    }
                    mac.advance(&instr);
                }
                None if cur.is_some() => {
                    if wanting {
                        flush(&mut o, &mut wait)?;
                        o.push(EV_REL)?;
                        wanting = false;
                    } else {
                        wait += 1;
                    }
                    // The tail as the engine will play it, to know when it ends.
                    if instr.has_release() && lane != LANE_DMC {
                        if mac.released {
                            mac.advance(&instr);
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
            o.push(EV_END)?;
            let addr = base + start as u16;
            o.set(H_SPL as usize + lane, addr as u8);
            o.set(H_SPH as usize + lane, (addr >> 8) as u8);
        } else {
            o.len = start;
        }
    }
    stats.stream_bytes = o.len - stream_start;

    // Instruments: the table, then each one.
    let itab = o.len;
    o.set16(H_ITAB as usize, base + itab as u16);
    for _ in 0..insts.n * 2 {
        o.push(0)?;
    }
    let mut blocks = [0usize; MAX_INST];
    for k in 0..insts.n {
        let (inst, kd) = insts.keys[k];
        let at = o.len;
        o.set16(itab + 2 * k, base + at as u16);
        blocks[k] = at + I_VIB_BLOCK as usize;
        write_inst(&mut o, &song_inst(inp.song, inst), kd)?;
    }
    stats.instruments = insts.n;
    // Vibrato blocks.
    for k in 0..insts.n {
        let (inst, kd) = insts.keys[k];
        let i = song_inst(inp.song, inst);
        let osc = match kd {
            Kind::Pulse => Osc::Pulse,
            Kind::Tri => Osc::Triangle,
            _ => continue,
        };
        let Some(r) = insts.range[k].filter(|_| has_vib(&i)) else { continue };
        let at = o.len;
        o.set16(blocks[k], base + at as u16);
        let head = blocks[k] - I_VIB_BLOCK as usize;
        o.set(head + I_VIB_BASE as usize, r.lo as u8);
        o.set(head + I_VIB_NOTES as usize, (r.hi - r.lo + 1) as u8);
        write_vib_block(&mut o, &i, osc, r, base)?;
        stats.table_bytes += o.len - at;
    }

    // Period tables (pitch + arpeggio -> period; none: high byte $FF).
    let tables_at = o.len;
    let vib_bytes = stats.table_bytes;
    for (k, (h, osc)) in [(H_PT_PULSE, Osc::Pulse), (H_PT_TRI, Osc::Triangle)].into_iter().enumerate() {
        let Some(r) = ranges[k] else { continue };
        let count = (r.hi - r.lo + 1) as usize;
        if count > 256 {
            return Err(CompileError::Unsupported("an arpeggio range above 256 notes"));
        }
        let lo_at = o.len;
        for v in r.lo..=r.hi {
            o.push(pitch::period_for_f(osc, v as f64).map_or(0, |t| t as u8))?;
        }
        let hi_at = o.len;
        for v in r.lo..=r.hi {
            o.push(pitch::period_for_f(osc, v as f64).map_or(0xFF, |t| (t >> 8) as u8))?;
        }
        o.set16(h as usize, base + lo_at as u16);
        o.set16(h as usize + 2, base + hi_at as u16);
        o.set(h as usize + 4, r.lo as u8);
    }
    stats.table_bytes = vib_bytes + o.len - tables_at;
    stats.bytes = o.len;
    Ok(stats)
}

/// `Song::instrument`, with `NONE` (or out of range) as the plain one.
fn song_inst(song: &Song, idx: u8) -> Instrument {
    *song.instrument(idx)
}

fn write_inst(o: &mut Out, i: &Instrument, k: Kind) -> Result<(), CompileError> {
    let start = o.len;
    let vol = k != Kind::Dmc && !i.volume.is_empty();
    let arp = matches!(k, Kind::Pulse | Kind::Tri | Kind::Noise) && !i.arp.is_empty();
    let duty = matches!(k, Kind::Pulse | Kind::Noise) && !i.duty.is_empty();
    let rel = vol && i.volume.has_release();
    let vib = matches!(k, Kind::Pulse | Kind::Tri) && has_vib(i);
    let bit = |on: bool, b: u8| if on { b } else { 0 };
    let flags = bit(vol, I_VOL) | bit(arp, I_ARP) | bit(duty, I_DUTY) | bit(rel, I_RELEASE) | bit(vib, I_VIB);
    o.push(flags)?;
    o.push(i.arp_speed.clamp(1, crate::instrument::ARP_SPEED_MAX))?;
    let offs = o.len;
    for _ in 2..I_HEADER {
        o.push(0)?;
    }
    if vib {
        // The phase: a sequence with no values, looping after the fade.
        let n = vib_phases(i);
        let lp = 2 * i.vibrato.delay;
        o.set(offs + (I_VIB_SEQ - 2) as usize, (o.len - start) as u8);
        o.set(start + I_VIB_PHASES as usize, n as u8);
        for b in [NONE, (n - 1) as u8, NONE, lp, lp, NONE, 1] {
            o.push(b)?;
        }
    }
    let seqs: [(bool, &Seq); 3] = [(vol, &i.volume), (arp, &i.arp), (duty, &i.duty)];
    for (slot, (on, s)) in seqs.into_iter().enumerate() {
        if !on {
            continue;
        }
        let off = o.len - start;
        o.set(offs + slot, off as u8);
        // Seq::step, release_pos and finished, decided here once.
        let (lp, rl, last) = (s.loop_at, s.release_at, s.len - 1);
        let held = if lp != NONE && lp <= rl { lp } else { rl };
        let end_held = if lp != NONE { lp } else { last };
        let end_rel = if lp != NONE && (rl == NONE || lp > rl) { lp } else { last };
        let relpos = if rl != NONE && rl + 1 < s.len { rl + 1 } else { NONE };
        let can_end = !(lp != NONE && rl != NONE && lp > rl);
        for b in [rl, last, held, end_held, end_rel, relpos, can_end as u8] {
            o.push(b)?;
        }
        for &v in s.values() {
            let b = match slot {
                0 => v.clamp(0, 15) as u8,
                1 if k == Kind::Noise => v.clamp(-16, 16) as u8,
                1 => v as u8,
                _ if k == Kind::Noise => ((v.clamp(0, 16) != 0) as u8) << 7,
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

/// The periods under vibrato: per phase, a row of `r`'s notes (low bytes,
/// then high bytes; none: $FF), each exactly the driver's `period`
/// (`MacroState::frame`'s float offset). Identical rows are stored once.
fn write_vib_block(o: &mut Out, i: &Instrument, osc: Osc, r: Range, base: u16) -> Result<(), CompileError> {
    let phases = vib_phases(i);
    let notes = (r.hi - r.lo + 1) as usize;
    if notes > 255 {
        return Err(CompileError::Unsupported("an arpeggio range above 256 notes"));
    }
    let ptrs = o.len;
    for _ in 0..2 * phases {
        o.push(0)?;
    }
    let mut rows = [0usize; 128];
    for ph in 0..phases {
        let mac = MacroState { frames: ph as u32, ..MacroState::default() };
        let fine = mac.frame(i).fine;
        let at = o.len;
        for v in r.lo..=r.hi {
            o.push(vib_period(osc, v, fine).map_or(0, |t| t as u8))?;
        }
        for v in r.lo..=r.hi {
            o.push(vib_period(osc, v, fine).map_or(0xFF, |t| (t >> 8) as u8))?;
        }
        // The same row as an earlier phase (no vibrato yet, or a repeat): share it.
        let row = rows[..ph].iter().copied().find(|&p| o.buf[p..p + 2 * notes] == o.buf[at..at + 2 * notes]);
        let row = match row {
            Some(p) => {
                o.len = at;
                p
            }
            None => at,
        };
        rows[ph] = row;
        let addr = base + row as u16;
        o.set(ptrs + ph, addr as u8);
        o.set(ptrs + phases + ph, (addr >> 8) as u8);
    }
    Ok(())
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
