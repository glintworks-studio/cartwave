//! Audio effects on the engine side (batch 4, the device chain; VISION.md
//! "The device chain"): a studio track runs its voices, then its audio
//! effects left to right; Main runs its effects after the whole mix, before
//! its gain.
//!
//! - **One trait, four devices.** [`Fx`] is what an effect does: process a
//!   stereo block in place, follow a sample-rate change, clear its tail.
//!   [`Effect`] holds one of the four (Compressor, Limiter, Delay, Reverb);
//!   each lives in its own file. They pass the signal through until their
//!   tickets fill them in (DC10-DC13).
//! - **Built on the UI thread.** A [`Chain`] and every buffer in it are
//!   allocated by [`Chain::new`] / [`Effect::new`], sized for [`MAX_RATE`],
//!   and handed to the audio thread whole (`Command::TrackFx`,
//!   `Command::MainFx`). A sample-rate change only recomputes coefficients;
//!   nothing on the audio thread allocates, frees or locks.
//! - **Parameters** are in the parameter's own units ([`ParamSpec`]). The UI
//!   sets them through each device's [`DeviceCtl`] (atomics); an envelope in
//!   the song snapshot (`AutoTarget::FxParam`, `AutoTarget::FxActive`)
//!   overrides the control while it exists, as a track's fader does.
//! - **Smoothing per block.** The chain runs in control blocks of [`BLOCK`]
//!   samples on the absolute sample clock. At each block start the targets
//!   are read; a smoothed parameter ramps linearly to a new target over
//!   about [`SMOOTH_MS`] ms (whole blocks), and inside a block its value is a
//!   straight line between the block's two ends ([`Block::value`]). Since the
//!   blocks sit on the sample clock, not on the host's buffers, a render is
//!   the same with any buffer size.
//! - **On/off** (the device's activator) is a switch, as the device-chain
//!   spec (§6) has it: it steps at the next block boundary. A device that is
//!   off is skipped (no CPU, as in the reference: "off is like a temporary
//!   delete"; disabling every device equals deleting every device) and is
//!   cleared when it comes back on. Switch-like parameters
//!   (`ParamSpec::smooth` false) step at the boundary too.
//! - **Determinism.** Effects use `chip::math` (not the platform's libm), a
//!   fixed order (devices left to right, tracks in rack order) and no
//!   unseeded randomness. Feedback paths use [`flush`] so a decaying tail
//!   never reaches the slow subnormal range, on every machine alike (no
//!   reliance on the CPU's flush-to-zero mode).

use chip::auto::AutoTarget;
use chip::tables::CPU_HZ_NTSC;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

pub mod compressor;
pub mod delay;
pub mod limiter;
pub mod reverb;

#[cfg(test)]
mod chain_tests;
#[cfg(test)]
mod mix_tests;
#[cfg(test)]
mod neutral_tests;
#[cfg(test)]
mod main_limit_tests;
#[cfg(test)]
mod tempo_tests;

/// The highest sample rate buffers are sized for (Hz). A device running
/// faster clamps its time ranges to what the buffers hold.
pub const MAX_RATE: f64 = 192_000.0;
/// The most parameters a device has: as many as the UI's device model
/// holds (`devices::Device`, 16 values), so they map index for index.
pub const MAX_PARAMS: usize = 16;
/// The control block (samples): targets are read and ramps step at each
/// multiple of it on the absolute sample clock.
pub const BLOCK: usize = 32;
/// A smoothed parameter's ramp to a new target (milliseconds, rounded to
/// whole blocks).
pub const SMOOTH_MS: u64 = 5;
/// Automation events a chain holds between a frame tick and the block that
/// applies them.
const EVENTS: usize = 256;
/// The activator's index in an event (not a parameter index).
const ON: u8 = u8::MAX;
/// Tempo changes a chain holds between a frame tick and the block that
/// takes them (only changes are queued: one per frame tick at most).
const TEMPOS: usize = 64;

/// Below this a feedback state is zero (about −600 dB): no subnormals.
pub const FLUSH: f32 = 1e-30;

/// A feedback state with its subnormal (and near-subnormal) values flushed
/// to exactly zero. Effects call it on every value they feed back.
#[inline]
pub fn flush(x: f32) -> f32 {
    if x.abs() < FLUSH {
        0.0
    } else {
        x
    }
}

/// One parameter of a device, in its own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamSpec {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Ramps to a new value (a level, a time); `false` jumps at the next
    /// block (a mode, a switch, a sync division).
    pub smooth: bool,
}

impl ParamSpec {
    /// `v` within the range (NaN: the default).
    pub fn clamp(&self, v: f32) -> f32 {
        if v.is_nan() {
            self.default
        } else {
            v.clamp(self.min, self.max)
        }
    }
}

/// What a device gets with each piece of audio: its parameters at the
/// control block's two ends, and where the piece starts in the block.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    /// The parameters at the block's start and at its end.
    pub now: [f32; MAX_PARAMS],
    pub next: [f32; MAX_PARAMS],
    /// The piece's first sample, within the block (0 … `BLOCK` − 1).
    pub offset: usize,
    /// The absolute index of the piece's first sample.
    pub sample: u64,
    pub sample_rate: f64,
    /// Song ticks per sample at this render (tempo-synced devices).
    pub ticks_per_sample: f64,
}

impl Block {
    /// Parameter `p` at sample `i` of the piece: on the straight line from
    /// the block's start to its end. Exact arithmetic on the position in the
    /// block, so a block cut in two pieces gives the same values.
    #[inline]
    pub fn value(&self, p: usize, i: usize) -> f32 {
        let x = (self.offset + i) as f32 * (1.0 / BLOCK as f32);
        self.now[p] + (self.next[p] - self.now[p]) * x
    }
}

/// An audio effect. Every method runs on the audio thread (except where
/// said): no allocation, no freeing, no locks, no I/O.
pub trait Fx {
    /// Its parameters, in the order automation and the UI index them (at
    /// most [`MAX_PARAMS`]).
    fn params(&self) -> &'static [ParamSpec];
    /// A new sample rate: coefficients and times only (buffers were sized
    /// for [`MAX_RATE`] when it was built). Clears the tail.
    fn set_sample_rate(&mut self, rate: f64);
    /// Clears the state (tails, envelopes): when the device comes back on.
    fn reset(&mut self);
    /// The delay it adds (samples); 0 for every device so far.
    fn latency(&self) -> usize {
        0
    }
    /// Processes one piece (at most one control block) in place.
    fn process(&mut self, b: &Block, l: &mut [f32], r: &mut [f32]);
    /// Its meter since the last call (gain reduction, linear; 1.0 = none),
    /// then resets it. Devices without one return 1.0.
    fn take_meter(&mut self) -> f32 {
        1.0
    }
}

/// The audio effects (the browser's Audio Effects folder).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FxKind {
    Compressor,
    Limiter,
    Delay,
    Reverb,
    /// Tests only: a gain (parameter 0, linear), to check smoothing,
    /// automation and the activator without a real effect's sound.
    #[cfg(test)]
    Probe,
}

impl FxKind {
    pub const ALL: [FxKind; 4] = [Self::Compressor, Self::Limiter, Self::Delay, Self::Reverb];

    /// Its parameters (the same list the device returns).
    pub fn params(self) -> &'static [ParamSpec] {
        match self {
            Self::Compressor => compressor::PARAMS,
            Self::Limiter => limiter::PARAMS,
            Self::Delay => delay::PARAMS,
            Self::Reverb => reverb::PARAMS,
            #[cfg(test)]
            Self::Probe => chain_tests::PROBE_PARAMS,
        }
    }

    /// The parameters' defaults.
    pub fn defaults(self) -> [f32; MAX_PARAMS] {
        let mut v = [0.0; MAX_PARAMS];
        for (d, p) in v.iter_mut().zip(self.params()) {
            *d = p.default;
        }
        v
    }

    /// Tests only: the defaults with the parameters that make the effect
    /// change nothing (the Compressor at 1:1, the Limiter's ceiling at full
    /// scale and no gain, Delay and Reverb at Mix 0 %), so the engine's
    /// plumbing tests (the null against the shared path, swaps without
    /// allocation) hold whatever the effects sound like. A stub without the
    /// parameter keeps its defaults; `neutral_tests` checks that a kind with
    /// parameters names every one listed here.
    #[cfg(test)]
    pub(crate) fn neutral_params(self) -> [f32; MAX_PARAMS] {
        let mut v = self.defaults();
        for &(name, value) in self.neutral_settings() {
            if let Some(i) = self.params().iter().position(|p| p.name == name) {
                v[i] = value;
            }
        }
        v
    }

    /// Tests only: which parameters `neutral_params` sets, by name.
    #[cfg(test)]
    pub(crate) fn neutral_settings(self) -> &'static [(&'static str, f32)] {
        match self {
            Self::Compressor => &[("Ratio", 1.0)],
            Self::Limiter => &[("Ceiling", 0.0), ("Gain", 0.0)],
            Self::Delay | Self::Reverb => &[("Mix", 0.0)],
            Self::Probe => &[],
        }
    }
}

/// One effect's state.
#[derive(Clone)]
pub enum Effect {
    Compressor(compressor::Compressor),
    Limiter(limiter::Limiter),
    Delay(delay::Delay),
    Reverb(reverb::Reverb),
    #[cfg(test)]
    Probe(chain_tests::Probe),
}

impl Effect {
    /// A new effect (UI thread: its buffers are allocated here).
    pub fn new(kind: FxKind, rate: f64) -> Self {
        match kind {
            FxKind::Compressor => Self::Compressor(compressor::Compressor::new(rate)),
            FxKind::Limiter => Self::Limiter(limiter::Limiter::new(rate)),
            FxKind::Delay => Self::Delay(delay::Delay::new(rate)),
            FxKind::Reverb => Self::Reverb(reverb::Reverb::new(rate)),
            #[cfg(test)]
            FxKind::Probe => Self::Probe(chain_tests::Probe::default()),
        }
    }

    pub fn kind(&self) -> FxKind {
        match self {
            Self::Compressor(_) => FxKind::Compressor,
            Self::Limiter(_) => FxKind::Limiter,
            Self::Delay(_) => FxKind::Delay,
            Self::Reverb(_) => FxKind::Reverb,
            #[cfg(test)]
            Self::Probe(_) => FxKind::Probe,
        }
    }

    pub fn fx(&mut self) -> &mut dyn Fx {
        match self {
            Self::Compressor(x) => x,
            Self::Limiter(x) => x,
            Self::Delay(x) => x,
            Self::Reverb(x) => x,
            #[cfg(test)]
            Self::Probe(x) => x,
        }
    }
}

/// One device's live controls and meters, shared by the UI and the audio
/// thread (lock-free): the UI writes the activator and the parameters
/// whenever it likes; the meters go the other way.
#[derive(Debug)]
pub struct DeviceCtl {
    on: AtomicBool,
    params: [AtomicU32; MAX_PARAMS],
    /// Peak levels into and out of the device since the UI last took them
    /// (f32 bits, max-merged; 1.0 = 0 dBFS).
    peak_in: AtomicU32,
    peak_out: AtomicU32,
    /// The device's own meter's lowest value since the UI last took it
    /// (gain reduction, linear; f32 bits).
    meter: AtomicU32,
}

impl DeviceCtl {
    /// On, with `kind`'s defaults.
    pub fn new(kind: FxKind) -> Self {
        Self::with(true, kind.defaults())
    }

    pub fn with(on: bool, params: [f32; MAX_PARAMS]) -> Self {
        Self {
            on: AtomicBool::new(on),
            params: params.map(|v| AtomicU32::new(v.to_bits())),
            peak_in: AtomicU32::new(0),
            peak_out: AtomicU32::new(0),
            meter: AtomicU32::new(1f32.to_bits()),
        }
    }

    pub fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
    }
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }
    /// Sets parameter `i` (its units; clamped by the device).
    pub fn set_param(&self, i: usize, v: f32) {
        if let Some(p) = self.params.get(i) {
            p.store(v.to_bits(), Ordering::Relaxed);
        }
    }
    pub fn param(&self, i: usize) -> f32 {
        self.params.get(i).map_or(0.0, |p| f32::from_bits(p.load(Ordering::Relaxed)))
    }
    /// Takes (and clears) the peaks into and out of the device.
    pub fn take_peaks(&self) -> (f32, f32) {
        (f32::from_bits(self.peak_in.swap(0, Ordering::Relaxed)), f32::from_bits(self.peak_out.swap(0, Ordering::Relaxed)))
    }
    /// Takes (and resets) the device's meter (1.0: nothing).
    pub fn take_meter(&self) -> f32 {
        f32::from_bits(self.meter.swap(1f32.to_bits(), Ordering::Relaxed))
    }
    fn merge(&self, pin: f32, pout: f32, meter: f32) {
        self.peak_in.fetch_max(pin.max(0.0).to_bits(), Ordering::Relaxed);
        self.peak_out.fetch_max(pout.max(0.0).to_bits(), Ordering::Relaxed);
        // Positive floats order as their bits: the lowest is the smallest.
        self.meter.fetch_min(meter.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }
}

/// A value that ramps to its target in whole control blocks.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Smooth {
    /// At the current block's start and at its end.
    now: f32,
    next: f32,
    target: f32,
    step: f32,
    left: u32,
}

impl Smooth {
    fn at(v: f32) -> Self {
        Self { now: v, next: v, target: v, step: 0.0, left: 0 }
    }

    /// A block starts: the value moves on toward `target` (`ramp` blocks
    /// for a new target; at once when `ramp` is 0).
    fn advance(&mut self, target: f32, ramp: u32) {
        self.now = self.next;
        if target != self.target {
            self.target = target;
            if ramp == 0 {
                self.left = 0;
                self.now = target;
            } else {
                self.left = ramp;
                self.step = (target - self.now) / ramp as f32;
            }
        }
        self.next = match self.left {
            0 => self.target,
            1 => {
                self.left = 0;
                self.target
            }
            _ => {
                self.left -= 1;
                self.now + self.step
            }
        };
    }
}

/// One device in a chain: the UI's id for it (stable across moves), its
/// effect, its controls and its parameters' ramps.
#[derive(Clone)]
pub struct Device {
    pub id: u32,
    pub effect: Effect,
    pub ctl: Arc<DeviceCtl>,
    params: &'static [ParamSpec],
    vals: [Smooth; MAX_PARAMS],
    /// The activator (0 off, 1 on), stepped at a block boundary. Kept as a
    /// ramp-able value so a cross-fade is one argument away if listening
    /// asks for it (`boundary`).
    mix: Smooth,
    /// Parameters an envelope drives (bit per parameter), and their values;
    /// the activator's likewise.
    auto: u32,
    auto_vals: [f32; MAX_PARAMS],
    auto_on: Option<bool>,
    /// Parameters given an envelope at the frame tick in progress, and at
    /// the one before (an envelope that is gone hands back to the control).
    ticked: u32,
    armed: u32,
    /// Skipped while off: cleared before it plays again.
    asleep: bool,
}

/// The activator's bit in `ticked` / `armed`.
const ON_BIT: u32 = 1 << 31;

impl Device {
    /// A device of `kind` (UI thread), starting from its control's values.
    pub fn new(id: u32, kind: FxKind, ctl: Arc<DeviceCtl>, rate: f64) -> Self {
        let effect = Effect::new(kind, rate);
        let params = kind.params();
        debug_assert!(params.len() <= MAX_PARAMS);
        let vals = std::array::from_fn(|i| Smooth::at(params.get(i).map_or(0.0, |p| p.clamp(ctl.param(i)))));
        let on = ctl.on();
        Self {
            id,
            effect,
            params,
            vals,
            mix: Smooth::at(if on { 1.0 } else { 0.0 }),
            auto: 0,
            auto_vals: [0.0; MAX_PARAMS],
            auto_on: None,
            ticked: 0,
            armed: 0,
            asleep: !on,
            ctl,
        }
    }

    pub fn kind(&self) -> FxKind {
        self.effect.kind()
    }

    /// The parameters' values now (at the current block's end).
    pub fn values(&self) -> [f32; MAX_PARAMS] {
        self.vals.map(|s| s.next)
    }

    /// Whether the device is (fading) on.
    pub fn sounding(&self) -> bool {
        self.mix.now > 0.0 || self.mix.next > 0.0
    }

    /// A control block starts: targets from the envelopes, else the
    /// controls; the ramps move on.
    fn boundary(&mut self, ramp: u32) {
        let on = self.auto_on.unwrap_or_else(|| self.ctl.on());
        let was_off = !self.sounding();
        // A switch: it steps at the boundary (spec §6).
        self.mix.advance(if on { 1.0 } else { 0.0 }, 0);
        if was_off && self.sounding() && self.asleep {
            self.effect.fx().reset();
            self.asleep = false;
        }
        for (i, p) in self.params.iter().enumerate() {
            let v = if self.auto & (1 << i) != 0 { self.auto_vals[i] } else { self.ctl.param(i) };
            self.vals[i].advance(p.clamp(v), if p.smooth { ramp } else { 0 });
        }
    }

    /// An envelope's value (`NaN`: the envelope is gone).
    fn apply(&mut self, param: u8, value: f32) {
        if param == ON {
            self.auto_on = (!value.is_nan()).then(|| chip::auto::quantise(value, 0, 1) != 0);
        } else if let Some(p) = self.params.get(param as usize) {
            let bit = 1u32 << param;
            if value.is_nan() {
                self.auto &= !bit;
            } else {
                self.auto |= bit;
                self.auto_vals[param as usize] = p.clamp(value);
            }
        }
    }

    /// Takes over `old`'s state (the same device moved, or the chain
    /// rebuilt around it): its effect's tail and its ramps. Audio thread;
    /// swaps, no allocation.
    fn adopt(&mut self, old: &mut Device) {
        std::mem::swap(&mut self.effect, &mut old.effect);
        self.vals = old.vals;
        self.mix = old.mix;
        self.auto = old.auto;
        self.auto_vals = old.auto_vals;
        self.auto_on = old.auto_on;
        self.armed = old.armed;
        self.asleep = old.asleep;
    }

    /// Runs one piece (inside one control block).
    fn run(&mut self, b: &mut Block, l: &mut [f32], r: &mut [f32]) {
        if !self.sounding() {
            self.asleep = true;
            return;
        }
        b.now = self.vals.map(|s| s.now);
        b.next = self.vals.map(|s| s.next);
        let peak = |l: &[f32], r: &[f32]| l.iter().chain(r.iter()).fold(0f32, |m, v| m.max(v.abs()));
        let pin = peak(l, r);
        let (m0, m1) = (self.mix.now, self.mix.next);
        let fx = self.effect.fx();
        if m0 == 1.0 && m1 == 1.0 {
            fx.process(b, l, r);
        } else {
            // Cross-fading with the dry signal (the activator moved).
            let n = l.len();
            let (mut dl, mut dr) = ([0f32; BLOCK], [0f32; BLOCK]);
            dl[..n].copy_from_slice(l);
            dr[..n].copy_from_slice(r);
            fx.process(b, l, r);
            for i in 0..n {
                let x = (b.offset + i) as f32 * (1.0 / BLOCK as f32);
                let m = m0 + (m1 - m0) * x;
                l[i] = dl[i] + (l[i] - dl[i]) * m;
                r[i] = dr[i] + (r[i] - dr[i]) * m;
            }
        }
        let meter = fx.take_meter();
        self.ctl.merge(pin, peak(l, r), meter);
    }
}

/// An envelope's value for a device, waiting for its block.
#[derive(Clone, Copy, Debug, Default)]
struct Event {
    cycle: u64,
    device: u32,
    param: u8,
    value: f32,
}

/// A track's (or Main's) audio effects, in order, with the automation
/// waiting to be applied.
#[derive(Clone)]
pub struct Chain {
    pub devices: Vec<Device>,
    events: Box<[Event; EVENTS]>,
    n_events: usize,
    sample_rate: f64,
    /// Blocks per parameter ramp at this rate.
    ramp: u32,
    /// The next sample this chain expects (a gap restarts its block).
    next_sample: Option<u64>,
    /// DC14, the tempo per control block: the song's tempo at each frame
    /// tick (`tempo`), waiting for the first block at or after the tick's
    /// sample, as automation does; the tempo the blocks get now (`None`:
    /// none given yet, so `process`'s argument); the last one queued.
    tempos: Box<[(u64, f64); TEMPOS]>,
    n_tempos: usize,
    tps: Option<f64>,
    last_tps: Option<f64>,
}

impl Chain {
    /// A chain of `devices` (UI thread), at `rate`.
    pub fn new(devices: Vec<Device>, rate: f64) -> Self {
        let mut c = Self {
            devices,
            events: Box::new([Event::default(); EVENTS]),
            n_events: 0,
            sample_rate: rate,
            ramp: 0,
            next_sample: None,
            tempos: Box::new([(0, 0.0); TEMPOS]),
            n_tempos: 0,
            tps: None,
            last_tps: None,
        };
        c.ramp = ramp_blocks(rate);
        c
    }

    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// The delay the chain adds (samples): the sum of its devices'.
    pub fn latency(&mut self) -> usize {
        self.devices.iter_mut().map(|d| d.effect.fx().latency()).sum()
    }

    /// A new sample rate (no allocation): every device's coefficients; the
    /// tails are cleared, the ramps restart at their targets.
    pub fn set_sample_rate(&mut self, rate: f64) {
        self.sample_rate = rate;
        self.ramp = ramp_blocks(rate);
        for d in self.devices.iter_mut() {
            d.effect.fx().set_sample_rate(rate);
        }
        self.n_events = 0;
        self.next_sample = None;
        // Ticks per sample depend on the rate: the next frame tick says.
        self.n_tempos = 0;
        self.tps = None;
        self.last_tps = None;
    }

    /// How long its tail rings (UI thread, offline: it clones the chain):
    /// a copy, from its state now, is given a full-scale click on both
    /// sides and then silence, and the tail is the frames until its output
    /// last reached `floor` and then stayed under it for `quiet` frames (a
    /// delay's echoes have silence between them), at most `max` (DC14: how
    /// many loop passes an export plays before its loop). The copy runs at
    /// `ticks_per_sample` (a synced Delay's time: the caller's slowest tempo,
    /// review G1) with every device on (one switched off may be switched on
    /// by its envelope, review G2: the chain exists only if one may play).
    pub fn tail(&self, max: usize, floor: f32, quiet: usize, ticks_per_sample: f64) -> usize {
        if self.devices.is_empty() {
            return 0;
        }
        let mut c = self.clone();
        c.n_tempos = 0;
        c.tps = Some(ticks_per_sample);
        c.last_tps = Some(ticks_per_sample);
        for d in c.devices.iter_mut() {
            d.auto_on = Some(true);
        }
        let (mut l, mut r) = ([0f32; BLOCK], [0f32; BLOCK]);
        let mut at = self.next_sample.unwrap_or(0);
        let (mut done, mut last) = (0, 0);
        while done < max && done - last < quiet {
            l.fill(0.0);
            r.fill(0.0);
            if done == 0 {
                (l[0], r[0]) = (1.0, 1.0);
            }
            c.process(&mut l, &mut r, at, ticks_per_sample);
            for (i, (a, b)) in l.iter().zip(r.iter()).enumerate() {
                if a.abs() > floor || b.abs() > floor {
                    last = done + i + 1;
                }
            }
            done += BLOCK;
            at += BLOCK as u64;
        }
        last.min(max)
    }

    /// The tempo its blocks run at now (`None`: none given by `tempo` yet).
    pub fn block_tempo(&self) -> Option<f64> {
        self.tps
    }

    /// Whether a device in it is (fading) on: switching every device off
    /// is like deleting them (spec §8 d).
    pub fn sounding(&self) -> bool {
        self.devices.iter().any(Device::sounding)
    }

    /// Takes over `old`'s state (audio thread, no allocation): each device
    /// with the same id and kind keeps its tail and ramps, and the
    /// automation still waiting is kept for the devices that are still here.
    pub fn adopt(&mut self, old: &mut Chain) {
        for d in self.devices.iter_mut() {
            if let Some(o) = old.devices.iter_mut().find(|o| o.id == d.id && o.kind() == d.kind()) {
                d.adopt(o);
            }
        }
        let mut n = 0;
        for i in 0..old.n_events {
            let e = old.events[i];
            if self.devices.iter().any(|d| d.id == e.device) && n < EVENTS {
                self.events[n] = e;
                n += 1;
            }
        }
        self.n_events = n;
        self.next_sample = old.next_sample;
        self.tempos.copy_from_slice(&old.tempos[..]);
        self.n_tempos = old.n_tempos;
        self.tps = old.tps;
        self.last_tps = old.last_tps;
    }

    /// The song's tempo (ticks per sample) at the frame tick at `cycle`
    /// (DC14): the blocks from the first one starting at or after that
    /// cycle's sample run at it, on the absolute sample clock like the
    /// automation, so the tempo a block gets doesn't depend on how the host
    /// cuts its buffers (the editor's callbacks, the export's blocks).
    /// Audio thread, no allocation.
    pub fn tempo(&mut self, cycle: u64, ticks_per_sample: f64) {
        if self.last_tps == Some(ticks_per_sample) {
            return;
        }
        self.last_tps = Some(ticks_per_sample);
        if self.n_tempos == TEMPOS {
            // Full (a render call longer than 64 tempo changes): the oldest
            // takes effect now.
            self.tps = Some(self.tempos[0].1);
            self.tempos.copy_within(1.., 0);
            self.n_tempos -= 1;
        }
        self.tempos[self.n_tempos] = (cycle, ticks_per_sample);
        self.n_tempos += 1;
    }

    /// A frame tick starts: the envelopes it evaluates follow (`auto`).
    pub fn begin_tick(&mut self) {
        for d in self.devices.iter_mut() {
            d.ticked = 0;
        }
    }

    /// An envelope's value at the frame tick at `cycle`: an `FxParam` or
    /// `FxActive` target (others are ignored), for the first block starting
    /// at or after that cycle's sample.
    pub fn auto(&mut self, cycle: u64, target: AutoTarget, value: f32) {
        let (device, param) = match target {
            AutoTarget::FxParam { device, param } => (device, param),
            AutoTarget::FxActive { device } => (device, ON),
            _ => return,
        };
        let Some(d) = self.devices.iter_mut().find(|d| d.id == device) else { return };
        d.ticked |= match param {
            ON => ON_BIT,
            p if (p as usize) < MAX_PARAMS => 1 << p,
            // Not a parameter of any device: nothing to hand back later.
            _ => 0,
        };
        self.push(Event { cycle, device, param, value });
    }

    /// The frame tick is over: an envelope that was there at the tick before
    /// and is gone now hands its parameter back to the control.
    pub fn end_tick(&mut self, cycle: u64) {
        for k in 0..self.devices.len() {
            let d = &mut self.devices[k];
            let gone = d.armed & !d.ticked;
            d.armed = d.ticked;
            if gone == 0 {
                continue;
            }
            let id = d.id;
            for bit in 0..32u8 {
                if gone & (1 << bit) != 0 {
                    let param = if bit == 31 { ON } else { bit };
                    self.push(Event { cycle, device: id, param, value: f32::NAN });
                }
            }
        }
    }

    /// No envelope for any device (the song has none): hands every
    /// automated parameter back to its control.
    pub fn release_all(&mut self, cycle: u64) {
        if self.devices.iter().any(|d| d.armed != 0) {
            self.begin_tick();
            self.end_tick(cycle);
        }
    }

    fn push(&mut self, e: Event) {
        if self.n_events == EVENTS {
            // Full (a pathological number of envelopes in one render call):
            // the oldest takes effect now.
            let old = self.events[0];
            self.apply(&old);
            self.events.copy_within(1.., 0);
            self.n_events -= 1;
        }
        self.events[self.n_events] = e;
        self.n_events += 1;
    }

    fn apply(&mut self, e: &Event) {
        if let Some(d) = self.devices.iter_mut().find(|d| d.id == e.device) {
            d.apply(e.param, e.value);
        }
    }

    /// The sample index of CPU cycle `cycle` (the Main automation's clock,
    /// `mixdown::MainAuto`).
    fn sample_of(&self, cycle: u64) -> u64 {
        (cycle as f64 * self.sample_rate / CPU_HZ_NTSC) as u64
    }

    /// A control block starting at sample `s`: due automation, then every
    /// device's targets and ramps (`jump`: straight to the targets).
    fn boundary(&mut self, s: u64, jump: bool) {
        let mut k = 0;
        while k < self.n_events && self.sample_of(self.events[k].cycle) <= s {
            let e = self.events[k];
            self.apply(&e);
            k += 1;
        }
        if k > 0 {
            self.events.copy_within(k..self.n_events, 0);
            self.n_events -= k;
        }
        let mut k = 0;
        while k < self.n_tempos && self.sample_of(self.tempos[k].0) <= s {
            self.tps = Some(self.tempos[k].1);
            k += 1;
        }
        if k > 0 {
            self.tempos.copy_within(k..self.n_tempos, 0);
            self.n_tempos -= k;
        }
        let ramp = if jump { 0 } else { self.ramp };
        for d in self.devices.iter_mut() {
            d.boundary(ramp);
        }
    }

    /// Processes `l` and `r` in place (the same length), whose first sample
    /// is absolute sample `start`. `ticks_per_sample`: the tempo now, for a
    /// chain that has been given none by `tempo` (each block's tempo is the
    /// last frame tick's before it).
    pub fn process(&mut self, l: &mut [f32], r: &mut [f32], start: u64, ticks_per_sample: f64) {
        debug_assert_eq!(l.len(), r.len());
        let n = l.len().min(r.len());
        if self.devices.is_empty() || n == 0 {
            self.next_sample = Some(start + n as u64);
            return;
        }
        let mut b = Block { now: [0.0; MAX_PARAMS], next: [0.0; MAX_PARAMS], offset: 0, sample: start, sample_rate: self.sample_rate, ticks_per_sample };
        // A gap (the first render, a rate change): the block this sample is
        // in starts now, at the targets (no ramp from before).
        if self.next_sample != Some(start) {
            let off = (start % BLOCK as u64) as usize;
            self.boundary(start - off as u64, true);
        }
        let mut i = 0;
        while i < n {
            let s = start + i as u64;
            let off = (s % BLOCK as u64) as usize;
            if off == 0 && (i > 0 || self.next_sample == Some(start)) {
                self.boundary(s, false);
            }
            let len = (BLOCK - off).min(n - i);
            b.offset = off;
            b.sample = s;
            b.ticks_per_sample = self.tps.unwrap_or(ticks_per_sample);
            let (pl, pr) = (&mut l[i..i + len], &mut r[i..i + len]);
            for d in self.devices.iter_mut() {
                d.run(&mut b, pl, pr);
            }
            i += len;
        }
        self.next_sample = Some(start + n as u64);
    }
}

/// Control blocks per ramp at `rate` (at least one).
fn ramp_blocks(rate: f64) -> u32 {
    let samples = (rate.max(0.0) as u64) * SMOOTH_MS / 1000;
    ((samples + BLOCK as u64 / 2) / BLOCK as u64).max(1) as u32
}
