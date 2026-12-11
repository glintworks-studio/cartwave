//! Compressor (batch 4, DC10; the reference manual 29.9 Compressor; the
//! device-chain spec §4).
//!
//! A feed-forward compressor with one detector linked across both sides,
//! the textbook log-domain design: the level in dB goes through the static
//! curve (threshold, ratio, soft knee), the gain reduction that gives is
//! smoothed by the attack and release time constants, and the makeup gain
//! is added before the gain is applied to both sides alike.
//!
//! - **Detector.** Peak: the larger of |left| and |right|, sample by sample.
//!   RMS: the mean of left² and right², averaged over [`RMS_MS`] (one pole).
//!   The RMS average runs in Peak mode too, so switching modes has no jump
//!   in its state.
//! - **Static curve** (level `x`, threshold `T`, `r` = 1/ratio, knee `K`):
//!   below `T − K` nothing; above `T + K` the gain reduction is
//!   `(r − 1)(x − T)`; in between the quadratic that joins them,
//!   `(r − 1)(x − T + K)² / 4K`. As in the reference (29.9), the knee is
//!   measured on each side of the threshold: a 10 dB knee at −20 dB starts at
//!   −30 dB and is fully on at −10 dB. ∞ (the Infinite switch) is `r` = 0.
//!   At 1:1 every term has the factor `r − 1` = 0, so the gain is exactly 1
//!   and the output is the input bit for bit.
//! - **Attack and release** are time constants (the time to 63 % of a step
//!   in the gain reduction, in dB): more reduction follows Attack, less
//!   follows Release (a branching one-pole with pole `e^(−1/(τ·rate))`).
//! - **Makeup** adds its dB after the reduction; **Auto** replaces it with
//!   half the reduction the curve gives a 0 dBFS level (the owner's choice,
//!   d-2026-12-10-29: a full-scale signal comes out at half its loss),
//!   within Makeup's own range (0 to 24 dB).
//! - **Mix** blends the dry and the compressed signal as a gain
//!   (`1 + mix·(g − 1)`): the compressor adds no delay, so this equals the
//!   blend of the two signals; at 0 % the gain is exactly 1.
//! - **Determinism and the audio thread.** Per sample only `+ − × ÷` on
//!   `f32` and `f64` (the same on every machine) with our own `log2`/`exp2`
//!   below; `chip::math` (f64) only for the time constants, once per changed
//!   value; the two envelopes in `f64` (exact too). No buffers: nothing to
//!   allocate; the envelopes are flushed to 0 below 1e-30 (as
//!   [`super::flush`]), so they never hold a subnormal.
//!
//! Parameters are DC1's table (`ui::devices::compressor::PARAMS`) index for
//! index: the UI sends its values as they are.

use super::{Block, Fx, ParamSpec, BLOCK};

/// The parameters, in their units, in the UI table's order.
pub const PARAMS: &[ParamSpec] = &[
    ParamSpec { name: "Threshold", min: -60.0, max: 0.0, default: -20.0, smooth: true },
    ParamSpec { name: "Ratio", min: 1.0, max: 20.0, default: 4.0, smooth: true },
    ParamSpec { name: "Infinite", min: 0.0, max: 1.0, default: 0.0, smooth: false },
    ParamSpec { name: "Attack", min: 0.1, max: 100.0, default: 10.0, smooth: true },
    ParamSpec { name: "Release", min: 10.0, max: 2000.0, default: 100.0, smooth: true },
    ParamSpec { name: "Knee", min: 0.0, max: 12.0, default: 6.0, smooth: true },
    ParamSpec { name: "Makeup", min: 0.0, max: 24.0, default: 0.0, smooth: true },
    ParamSpec { name: "Auto", min: 0.0, max: 1.0, default: 0.0, smooth: false },
    ParamSpec { name: "Mix", min: 0.0, max: 100.0, default: 100.0, smooth: true },
    ParamSpec { name: "Detection", min: 0.0, max: 1.0, default: 0.0, smooth: false },
];

/// Parameter indices (`PARAMS`).
pub const THRESHOLD: usize = 0;
pub const RATIO: usize = 1;
pub const INFINITE: usize = 2;
pub const ATTACK: usize = 3;
pub const RELEASE: usize = 4;
pub const KNEE: usize = 5;
pub const MAKEUP: usize = 6;
pub const AUTO: usize = 7;
pub const MIX: usize = 8;
pub const DETECTION: usize = 9;

/// The RMS detector's averaging time (ms): fixed, not a setting (the
/// owner's choice, d-2026-12-10-29; the reference gives none).
pub const RMS_MS: f64 = 10.0;
/// The quietest level the detector sees (about −600 dB): silence has a
/// finite level in dB.
const FLOOR: f32 = 1e-30;
/// dB per octave of amplitude (20·log10 2), and its inverse.
const DB_PER_LOG2: f32 = 6.020_6;
const LOG2_PER_DB: f32 = 1.0 / DB_PER_LOG2;

#[derive(Clone, Debug)]
pub struct Compressor {
    rate: f64,
    /// The RMS average's step at this rate.
    a_rms: f64,
    /// Attack and release steps ([`coef`]), and the times (ms) they were made
    /// for (recomputed only when a time or the rate changes).
    a_att: f64,
    a_rel: f64,
    att_ms: f32,
    rel_ms: f32,
    /// The RMS detector's mean square.
    ms: f64,
    /// The smoothed gain reduction (dB, ≤ 0). The two envelopes run in
    /// `f64`: a 2 s release at 192 kHz moves by a few millionths of its
    /// value per sample, which `f32` would round off.
    gr: f64,
    /// The deepest reduction (dB) since the meter was last taken.
    meter: f32,
}

impl Compressor {
    /// UI thread (it holds no buffers, so nothing is allocated).
    pub fn new(rate: f64) -> Self {
        let mut c = Self { rate, a_rms: 0.0, a_att: 0.0, a_rel: 0.0, att_ms: f32::NAN, rel_ms: f32::NAN, ms: 0.0, gr: 0.0, meter: 0.0 };
        c.set_sample_rate(rate);
        c
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }

    /// The gain reduction now (dB, ≤ 0): the meter's value, for tests.
    pub fn reduction_db(&self) -> f32 {
        self.gr as f32
    }
}

/// A one-pole step for a time constant of `ms` at `rate`: `1 − e^(−1/n)`
/// for `n` samples (kept as the step, not as the pole, so a long time keeps
/// its precision in `f32`).
fn coef(ms: f64, rate: f64) -> f64 {
    let n = ms * 0.001 * rate;
    if n <= 0.0 {
        1.0
    } else {
        1.0 - chip::math::exp(-1.0 / n)
    }
}

/// [`super::flush`] for the `f64` envelopes: zero below 1e-30.
#[inline]
fn flush64(x: f64) -> f64 {
    if x.abs() < FLOOR as f64 {
        0.0
    } else {
        x
    }
}

/// The static curve: the gain reduction (dB, ≤ 0) at level `x` dB for
/// threshold `t`, `r` = 1/ratio and knee `k` (dB each side of `t`).
#[inline]
pub fn curve(x: f32, t: f32, r: f32, k: f32) -> f32 {
    let d = x - t;
    if d <= -k {
        0.0
    } else if d < k {
        let e = d + k;
        (r - 1.0) * e * e / (4.0 * k)
    } else {
        (r - 1.0) * d
    }
}

/// The share of a 0 dBFS level's loss that Auto gives back (d-2026-12-10-29).
pub const AUTO_SHARE: f32 = 0.5;

/// Auto makeup: half of what the curve takes from a 0 dBFS level, within
/// 0–24 dB.
#[inline]
fn auto_makeup(t: f32, r: f32, k: f32) -> f32 {
    (-curve(0.0, t, r, k) * AUTO_SHARE).clamp(0.0, PARAMS[MAKEUP].max)
}

/// 1/ratio at `ratio`, or 0 when Infinite is on.
#[inline]
fn inverse(ratio: f32, infinite: f32) -> f32 {
    if infinite >= 0.5 {
        0.0
    } else {
        1.0 / ratio.max(1.0)
    }
}

/// log2(x) for `x` ≥ [`FLOOR`], with only `f32` arithmetic (the same on
/// every machine): the exponent from the bits, the mantissa's log by its
/// atanh series (error under 1e-6 dB, below `f32`'s own rounding).
#[inline]
pub fn log2(x: f32) -> f32 {
    let x = x.max(FLOOR);
    let bits = x.to_bits();
    let mut e = ((bits >> 23) & 0xff) as i32 - 127;
    let mut m = f32::from_bits((bits & 0x007f_ffff) | 0x3f80_0000);
    if m > core::f32::consts::SQRT_2 {
        m *= 0.5;
        e += 1;
    }
    let s = (m - 1.0) / (m + 1.0);
    let s2 = s * s;
    let ln = 2.0 * s * (1.0 + s2 * (1.0 / 3.0 + s2 * (1.0 / 5.0 + s2 * (1.0 / 7.0 + s2 * (1.0 / 9.0)))));
    ln * core::f32::consts::LOG2_E + e as f32
}

/// 2^x with only `f32` arithmetic: the integer part into the exponent bits,
/// the rest (|f| ≤ ½) by its Taylor series to the 7th power. Exactly 1 at
/// 0. `x` is held within ±120 (±722 dB).
#[inline]
pub fn exp2(x: f32) -> f32 {
    let x = x.clamp(-120.0, 120.0);
    let k = {
        let t = (x + 0.5) as i32; // toward zero
        if (t as f32) > x + 0.5 {
            t - 1
        } else {
            t
        }
    };
    let f = (x - k as f32) * core::f32::consts::LN_2;
    let p = 1.0 + f * (1.0 + f * (1.0 / 2.0 + f * (1.0 / 6.0 + f * (1.0 / 24.0 + f * (1.0 / 120.0 + f * (1.0 / 720.0 + f * (1.0 / 5040.0)))))));
    p * f32::from_bits(((k + 127) as u32) << 23)
}

impl Fx for Compressor {
    fn params(&self) -> &'static [ParamSpec] {
        PARAMS
    }

    fn set_sample_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.a_rms = coef(RMS_MS, rate);
        self.att_ms = f32::NAN;
        self.rel_ms = f32::NAN;
        self.reset();
    }

    fn reset(&mut self) {
        self.ms = 0.0;
        self.gr = 0.0;
        self.meter = 0.0;
    }

    fn process(&mut self, b: &Block, l: &mut [f32], r: &mut [f32]) {
        // Times and switches: the block's start value (the same however the
        // host cuts the block, so any buffer size renders alike).
        let (att, rel) = (b.now[ATTACK], b.now[RELEASE]);
        if att.to_bits() != self.att_ms.to_bits() {
            self.att_ms = att;
            self.a_att = coef(att as f64, self.rate);
        }
        if rel.to_bits() != self.rel_ms.to_bits() {
            self.rel_ms = rel;
            self.a_rel = coef(rel as f64, self.rate);
        }
        let rms = b.now[DETECTION] >= 0.5;
        let auto = b.now[AUTO] >= 0.5;
        let inf = b.now[INFINITE];
        // Auto makeup at the block's two ends, a straight line between.
        let (auto0, auto1) = if auto {
            (
                auto_makeup(b.now[THRESHOLD], inverse(b.now[RATIO], inf), b.now[KNEE]),
                auto_makeup(b.next[THRESHOLD], inverse(b.next[RATIO], inf), b.next[KNEE]),
            )
        } else {
            (0.0, 0.0)
        };
        let (a_rms, a_att, a_rel) = (self.a_rms, self.a_att, self.a_rel);
        let (mut ms, mut gr, mut deepest) = (self.ms, self.gr, self.meter);
        for i in 0..l.len().min(r.len()) {
            let (xl, xr) = (l[i], r[i]);
            ms = flush64(ms + a_rms * (0.5 * (xl as f64 * xl as f64 + xr as f64 * xr as f64) - ms));
            let level = if rms { 0.5 * DB_PER_LOG2 * log2(ms as f32) } else { DB_PER_LOG2 * log2(xl.abs().max(xr.abs())) };
            let target = curve(level, b.value(THRESHOLD, i), inverse(b.value(RATIO, i), inf), b.value(KNEE, i)) as f64;
            let a = if target < gr { a_att } else { a_rel };
            gr = flush64(gr + a * (target - gr));
            let gr32 = gr as f32;
            deepest = deepest.min(gr32);
            let makeup = if auto {
                let x = (b.offset + i) as f32 * (1.0 / BLOCK as f32);
                auto0 + (auto1 - auto0) * x
            } else {
                b.value(MAKEUP, i)
            };
            let wet = exp2((gr32 + makeup) * LOG2_PER_DB);
            let g = 1.0 + b.value(MIX, i) / 100.0 * (wet - 1.0);
            l[i] = xl * g;
            r[i] = xr * g;
        }
        self.ms = ms;
        self.gr = gr;
        self.meter = deepest;
    }

    fn take_meter(&mut self) -> f32 {
        let m = exp2(self.meter * LOG2_PER_DB);
        self.meter = 0.0;
        m
    }
}

#[cfg(test)]
#[path = "compressor_tests.rs"]
mod tests;
