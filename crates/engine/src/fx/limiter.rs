//! Limiter (batch 4, DC11; the reference manual, 29.24 Limiter; the
//! device-chain spec §4): nothing leaves it above its ceiling. A device in
//! a chain, distinct from the engine's own safety limiter on the studio bus
//! (`mixdown::LIMIT_CEIL`, always on, not a device).
//!
//! - **Signal flow.** Gain (0 to 24 dB) drives the input; the louder of the
//!   two channels sets one gain for both (100 % link: the stereo image
//!   doesn't move); the output never goes above Ceiling (−12 to 0 dB), in
//!   samples, on every sample.
//! - **No lookahead, no latency.** The spec has a fixed 1 ms lookahead, but
//!   the engine has no delay compensation yet (every effect reports 0), so a
//!   lookahead on a track would put it 1 ms behind the others. The gain
//!   drops at once instead, on the very sample that would go over: the
//!   sample peak is exact, the price is a little distortion on hard
//!   transients (the wave's tip is turned down in one sample, not eased
//!   down over a millisecond). [`Fx::latency`] stays 0, so editor, export
//!   and the other tracks stay sample-aligned.
//! - **Hold, then release.** The gain holds while the signal keeps reaching
//!   the ceiling, and for [`HOLD_MS`] after it last did, so a loud low note is
//!   turned down by one steady gain rather than once per half-cycle (which
//!   would be heard as distortion), then it recovers toward unity: the gain
//!   reduction (1 − gain) falls by 1/e every Release (10 ms to 1 s), as the
//!   safety limiter's does.
//! - **Exact when idle.** While the gain is unity and nothing reaches the
//!   ceiling, the output is the input times Gain's linear value: at 0 dB
//!   Gain, the input bit for bit.
//! - **Audio thread.** No allocation (no buffers at all), no locks; dB to
//!   linear through `chip::auto::db_to_gain` (`chip::math`), only when a
//!   parameter moves; the state never holds a subnormal ([`GAIN_FLOOR`]).
//!
//! What a true-peak export limiter (XP1, 4× oversampled) can share:
//! [`Envelope`] (the gain computer: instant drop, hold, release) and
//! [`DbCache`]. It would feed the envelope the oversampled peak instead of
//! the sample peak, and, being offline, can add the lookahead this device
//! leaves out (the export has no other tracks to stay aligned with).

use super::{Block, Fx, ParamSpec};

/// The parameters, in their units, in the order of the UI's table
/// (`ui::devices::limiter::PARAMS`): automation and the UI index them.
pub const PARAMS: &[ParamSpec] = &[
    ParamSpec { name: "Ceiling", min: -12.0, max: 0.0, default: -1.0, smooth: true },
    ParamSpec { name: "Gain", min: 0.0, max: 24.0, default: 0.0, smooth: true },
    ParamSpec { name: "Release", min: 10.0, max: 1000.0, default: 100.0, smooth: true },
];
/// Indices into [`PARAMS`].
pub const CEILING: usize = 0;
pub const GAIN: usize = 1;
pub const RELEASE: usize = 2;

/// How long the gain holds after the signal last reached the ceiling,
/// before it releases (milliseconds; ours, not a parameter): half a cycle
/// of 50 Hz, so a held note from 50 Hz up keeps one steady gain.
pub const HOLD_MS: f64 = 10.0;
/// The lowest gain the state holds (about −600 dB): a value this small
/// never becomes subnormal; anything louder is caught by the output clamp.
pub const GAIN_FLOOR: f64 = 1e-30;
/// A sample that comes within this factor (about 0.09 dB) of the ceiling
/// at the gain now restarts the hold: a steady loud note's peaks, which
/// differ a little from cycle to cycle, keep one steady gain.
const NEAR: f64 = 1.01;
/// A gain within this of unity snaps to exactly 1.0 (the safety limiter's
/// rule), so an idle limiter multiplies by nothing.
const SNAP: f64 = 0.999_99;

/// The gain computer: drops at once to what a sample needs, holds, then
/// recovers toward unity. No lookahead; one per linked channel group.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Envelope {
    /// The gain now (linear, `GAIN_FLOOR` ..= 1). In f64: near unity an
    /// f32 can't take the release's last small steps (they round away and
    /// the gain stalls a hair under 1.0, never snapping back).
    gain: f64,
    /// Samples left before the release starts.
    hold: u32,
}

impl Default for Envelope {
    fn default() -> Self {
        Self { gain: 1.0, hold: 0 }
    }
}

impl Envelope {
    /// The gain now.
    pub fn gain(&self) -> f32 {
        self.gain as f32
    }

    /// One sample: `want` is the gain this sample needs to stay under the
    /// ceiling (1.0 when it is under already), `hold` the hold in samples,
    /// `k` the release's per-sample step (`release_step`). Returns the gain
    /// for this sample, never above `want`.
    #[inline]
    pub fn step(&mut self, want: f32, hold: u32, k: f64) -> f32 {
        let w = want as f64;
        if want < 1.0 && w <= self.gain * NEAR {
            // At (or within `NEAR` of) the ceiling at today's gain: down at
            // once if it needs it, and hold.
            if w < self.gain {
                self.gain = w.max(GAIN_FLOOR);
            }
            self.hold = hold;
        } else if self.hold > 0 {
            self.hold -= 1;
        } else {
            let g = self.gain + (1.0 - self.gain) * k;
            self.gain = if g > SNAP { 1.0 } else { g };
        }
        (self.gain as f32).min(want)
    }
}

/// The release's per-sample step for a time constant of `ms` at `rate`:
/// the gain reduction falls by 1/e in `ms`.
pub fn release_step(ms: f32, rate: f64) -> f64 {
    let n = (ms as f64 / 1000.0 * rate).max(1.0);
    1.0 - chip::math::exp(-1.0 / n)
}

/// dB to linear gain, remembering the last two values (a ramp's block end
/// is the next block's start), so `exp` runs only when a parameter moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DbCache {
    db: [f32; 2],
    lin: [f32; 2],
    next: usize,
}

impl Default for DbCache {
    fn default() -> Self {
        Self { db: [0.0; 2], lin: [1.0; 2], next: 0 }
    }
}

impl DbCache {
    pub fn get(&mut self, db: f32) -> f32 {
        for i in 0..2 {
            if self.db[i] == db {
                return self.lin[i];
            }
        }
        let lin = if db == 0.0 { 1.0 } else { chip::auto::db_to_gain(db) };
        self.db[self.next] = db;
        self.lin[self.next] = lin;
        self.next ^= 1;
        lin
    }
}

#[derive(Clone, Debug)]
pub struct Limiter {
    rate: f64,
    env: Envelope,
    /// The hold in samples at this rate.
    hold: u32,
    ceiling: DbCache,
    gain: DbCache,
    /// The release step for (`release_ms`) at this rate.
    release_ms: f32,
    k: f64,
    /// The lowest gain since the meter was last taken.
    meter: f32,
}

impl Limiter {
    /// UI thread (it holds no buffers: nothing to allocate).
    pub fn new(rate: f64) -> Self {
        let release_ms = PARAMS[RELEASE].default;
        Self {
            rate,
            env: Envelope::default(),
            hold: hold_samples(rate),
            ceiling: DbCache::default(),
            gain: DbCache::default(),
            release_ms,
            k: release_step(release_ms, rate),
            meter: 1.0,
        }
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }

    /// The gain it applies now (1.0: not limiting).
    pub fn gain_now(&self) -> f32 {
        self.env.gain()
    }
}

fn hold_samples(rate: f64) -> u32 {
    (HOLD_MS / 1000.0 * rate.max(0.0)) as u32
}

impl Fx for Limiter {
    fn params(&self) -> &'static [ParamSpec] {
        PARAMS
    }

    fn set_sample_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.hold = hold_samples(rate);
        self.k = release_step(self.release_ms, rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.env = Envelope::default();
        self.meter = 1.0;
    }

    fn process(&mut self, b: &Block, l: &mut [f32], r: &mut [f32]) {
        let rel = b.now[RELEASE];
        if rel != self.release_ms {
            self.release_ms = rel;
            self.k = release_step(rel, self.rate);
        }
        let (c0, c1) = (self.ceiling.get(b.now[CEILING]), self.ceiling.get(b.next[CEILING]));
        let (g0, g1) = (self.gain.get(b.now[GAIN]), self.gain.get(b.next[GAIN]));
        let (hold, k) = (self.hold, self.k);
        let n = l.len().min(r.len());
        for i in 0..n {
            // The parameters on their straight line through the block
            // (exactly `Block::value`'s, in linear terms).
            let x = (b.offset + i) as f32 * (1.0 / super::BLOCK as f32);
            let ceil = c0 + (c1 - c0) * x;
            let drive = g0 + (g1 - g0) * x;
            let (a, z) = (l[i] * drive, r[i] * drive);
            // (`f32::max` would pass a NaN by: both sides are checked.)
            if !(a.abs() <= f32::MAX && z.abs() <= f32::MAX) {
                // NaN or infinite in: nothing sensible to turn down.
                l[i] = 0.0;
                r[i] = 0.0;
                continue;
            }
            let peak = a.abs().max(z.abs());
            let want = if peak > ceil { ceil / peak } else { 1.0 };
            let g = self.env.step(want, hold, k);
            if g == 1.0 {
                l[i] = a;
                r[i] = z;
            } else {
                // The clamp only ever trims a rounding (or a gain under
                // the floor): the ceiling holds exactly.
                l[i] = (a * g).clamp(-ceil, ceil);
                r[i] = (z * g).clamp(-ceil, ceil);
            }
            self.meter = self.meter.min(g);
        }
    }

    fn take_meter(&mut self) -> f32 {
        std::mem::replace(&mut self.meter, 1.0)
    }
}

#[cfg(test)]
#[path = "limiter_tests.rs"]
mod tests;
