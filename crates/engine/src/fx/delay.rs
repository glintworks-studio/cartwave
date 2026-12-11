//! Delay (batch 4, DC12; the reference manual 29.11 Delay; the device-chain
//! spec §4).
//!
//! A stereo delay line with feedback, a low cut and a high cut inside the
//! loop, ping-pong, and dry/wet. The time is either free (Time, in ms) or
//! synced to the song (Beats × Feel), and a synced time follows the tempo
//! map: an echo lands where the song's clock says, even when the tempo
//! changes between a hit and its echo.
//!
//! - **The line.** Each side writes `input + feedback · its own echo`
//!   through the two cuts (ping-pong: the left line takes the middle of the
//!   input and the right line's echo, the right line takes the left's, so
//!   the repeats go left, right, left …). The echo is read `d` samples back,
//!   linearly interpolated between the two samples around it (a smoothed
//!   time glides, as the reference's default Repitch does).
//! - **Synced time and the tempo map.** The delay keeps the song's clock in
//!   ticks: a list of tempo stretches (`Seg`: from this sample, at this
//!   tick, so many ticks per sample), one more whenever the tempo it is given
//!   (`Block::ticks_per_sample`) changes. For output sample `p` at tick `t`,
//!   the echo comes from the sample whose tick was `t − Beats · Feel · PPQ`,
//!   found in that list. With one tempo this is `Beats · Feel · PPQ / tps`
//!   samples; across a change it is the time the song really took. The
//!   clock counts the samples the delay has processed, not the song
//!   position, so a loop or a seek doesn't disturb it.
//! - **Feedback** is 0 to 100 %, scaled by [`FEEDBACK_MAX`] (0.95): every
//!   part of the loop has a gain of at most 1 (the interpolation, the
//!   Butterworth cuts), so the tail always dies away; at 100 % a repeat is
//!   0.45 dB under the one before.
//! - **The cuts** are second-order Butterworth high-pass (Low Cut) and
//!   low-pass (High Cut) filters (12 dB per octave, −3 dB at the set
//!   frequency), in `f64`, on what enters the line, so the first echo is
//!   filtered once and each repeat once more. At the ends of their ranges
//!   (Low Cut 20 Hz, High Cut 20 kHz: "open", as DC1's table calls them)
//!   they are off and the echo is the input exactly.
//! - **Mix** blends dry and wet linearly; at 0 % the output is the input
//!   bit for bit (the line still runs, so raising Mix brings in the tail).
//! - **Determinism and the audio thread.** Per sample only `+ − × ÷` on
//!   `f32`/`f64` (the same on every machine); `chip::math::tan` only for the
//!   filters' coefficients, once per changed frequency. Both lines are
//!   allocated in [`Delay::new`] (UI thread) for [`MAX_SECONDS`] at
//!   [`super::MAX_RATE`], and written there once (no page faults later on
//!   the audio thread); nothing on the audio thread allocates or clears
//!   them: `reset` and a rate change mark every sample written so far as
//!   silence (`floor`), an O(1) step. The filters' states are flushed below
//!   1e-30 (as [`super::flush`]) and what enters the line below
//!   [`LINE_FLUSH`] (1e-20), so the tail reaches exactly 0 and never holds
//!   a subnormal.
//!
//! Parameters are DC1's table (`ui::devices::delay::PARAMS`) index for
//! index: the UI sends its values as they are.

use super::{Block, Fx, ParamSpec, MAX_RATE};
use chip::player::PPQ;

/// The parameters, in their units, in the UI table's order.
pub const PARAMS: &[ParamSpec] = &[
    ParamSpec { name: "Sync", min: 0.0, max: 1.0, default: 1.0, smooth: false },
    ParamSpec { name: "Beats", min: 0.25, max: 4.0, default: 1.0, smooth: true },
    ParamSpec { name: "Feel", min: 0.0, max: 2.0, default: 0.0, smooth: false },
    ParamSpec { name: "Time", min: 1.0, max: 2000.0, default: 250.0, smooth: true },
    ParamSpec { name: "Feedback", min: 0.0, max: 100.0, default: 50.0, smooth: true },
    ParamSpec { name: "Ping-pong", min: 0.0, max: 1.0, default: 0.0, smooth: false },
    ParamSpec { name: "Low Cut", min: 20.0, max: 20_000.0, default: 20.0, smooth: true },
    ParamSpec { name: "High Cut", min: 20.0, max: 20_000.0, default: 20_000.0, smooth: true },
    ParamSpec { name: "Mix", min: 0.0, max: 100.0, default: 50.0, smooth: true },
];

/// Parameter indices (`PARAMS`).
pub const SYNC: usize = 0;
pub const BEATS: usize = 1;
pub const FEEL: usize = 2;
pub const TIME: usize = 3;
pub const FEEDBACK: usize = 4;
pub const PING_PONG: usize = 5;
pub const LOW_CUT: usize = 6;
pub const HIGH_CUT: usize = 7;
pub const MIX: usize = 8;

/// Feel's lengths: straight, dotted, triplet (DC1's `FEELS` order).
pub const FEELS: [f64; 3] = [1.0, 1.5, 2.0 / 3.0];
/// The longest echo (seconds): the reference's Time range ends at 5 s. A
/// synced time longer than this (4 dotted beats under 72 BPM) is held at it.
pub const MAX_SECONDS: f64 = 5.0;
/// 100 % feedback: a repeat 0.45 dB under the one before (spec §4: "capped
/// below runaway").
pub const FEEDBACK_MAX: f32 = 0.95;
/// The tempo when none is given (`ticks_per_sample` 0): 120 BPM.
pub const DEFAULT_BPM: f64 = 120.0;
/// Each line's length: a power of two over `MAX_SECONDS` at `MAX_RATE`
/// plus the interpolation's second sample.
const LEN: usize = 1 << 20;
const MASK: u64 = LEN as u64 - 1;
/// Tempo stretches remembered. The chain is given a new tempo at most once
/// per render call (and, where the player passes the tempo per frame tick,
/// once per tick: 60 a second), so this covers [`MAX_SECONDS`] of changes at
/// every call down to 64-sample calls at 192 kHz (15,000, plus 300 ticks).
/// Past that the oldest is stretched back (an approximation only while more
/// than this many changes sit inside one echo).
const SEGS: usize = 16_384;
/// Below this a filter state is zero (as [`super::FLUSH`]).
const FLUSH64: f64 = 1e-30;
/// Below this what enters the line is zero (about −400 dB). Higher than the
/// filters' floor on purpose: each flush of a filter state moves it by up to
/// 1e-30, and the loop (gain up to 0.95, so ×20) would keep that alive at
/// about 2e-29 for ever, a tail that never reaches 0. Cut far above that
/// level, the line's input becomes exactly 0 and the loop is broken.
pub const LINE_FLUSH: f32 = 1e-20;

// The line holds the longest echo at the highest rate.
const _: () = assert!(LEN as f64 > MAX_SECONDS * MAX_RATE + 2.0);

/// A stretch of constant tempo: from processed sample `at` (the song's
/// clock reads `tick` there) at `tps` ticks per sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Seg {
    at: u64,
    tick: f64,
    tps: f64,
}

/// A second-order section (transposed direct form II), `f64`. `on` false:
/// it passes its input as it is.
#[derive(Clone, Copy, Debug, Default)]
struct Biquad {
    on: bool,
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

/// One side's two filter states.
#[derive(Clone, Copy, Debug, Default)]
struct State {
    s1: f64,
    s2: f64,
}

impl Biquad {
    /// A Butterworth high-pass (`high` true) or low-pass at `hz`, by the
    /// bilinear transform with the frequency prewarped (−3 dB exactly at
    /// `hz`). The frequency is held under 0.45 of the rate.
    fn butterworth(high: bool, hz: f64, rate: f64) -> Self {
        let hz = hz.clamp(1.0, 0.45 * rate);
        let k = chip::math::tan(chip::math::PI * hz / rate);
        let (k2, sq) = (k * k, core::f64::consts::SQRT_2 * k);
        let norm = 1.0 / (1.0 + sq + k2);
        let (b0, b1) = if high { (norm, -2.0 * norm) } else { (k2 * norm, 2.0 * k2 * norm) };
        Self { on: true, b0, b1, b2: b0, a1: 2.0 * (k2 - 1.0) * norm, a2: (1.0 - sq + k2) * norm }
    }

    #[inline]
    fn run(&self, s: &mut State, x: f64) -> f64 {
        if !self.on {
            return x;
        }
        let y = self.b0 * x + s.s1;
        s.s1 = flush64(self.b1 * x - self.a1 * y + s.s2);
        s.s2 = flush64(self.b2 * x - self.a2 * y);
        y
    }
}

/// What enters the line, with anything under [`LINE_FLUSH`] (or not a
/// number) made 0.
#[inline]
fn line_flush(x: f32) -> f32 {
    // A NaN is 0 too (never kept in the loop).
    if x.is_nan() || x.abs() < LINE_FLUSH {
        0.0
    } else {
        x
    }
}

/// `x`, or 0 if it is a NaN or an infinity.
#[inline]
fn finite(x: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

/// A line of `n` zeros whose memory is written here, on the UI thread: a
/// zeroed allocation leaves its pages untouched until first written, and
/// the audio thread would then take a page fault every 1,024 samples for the
/// line's first lap. One store per page is enough; `black_box` keeps the
/// compiler from dropping it as a store of what is already there.
fn written(n: usize) -> Vec<f32> {
    let mut v = vec![0.0f32; n];
    for x in v.iter_mut().step_by(1024) {
        *x = std::hint::black_box(0.0);
    }
    v
}

#[inline]
fn flush64(x: f64) -> f64 {
    if x.abs() < FLUSH64 {
        0.0
    } else {
        x
    }
}

/// The Delay: its state in one box (allocated in `new`, on the UI thread),
/// so `Effect` stays small whichever effect it holds.
#[derive(Clone, Debug)]
pub struct Delay(Box<Inner>);

#[derive(Clone, Debug)]
struct Inner {
    rate: f64,
    /// The two lines, indexed by processed sample (`pos & MASK`).
    l: Vec<f32>,
    r: Vec<f32>,
    /// Samples processed so far: the next one to write.
    pos: u64,
    /// Samples before this one count as silence (cleared by `reset`).
    floor: u64,
    /// The song's clock: the tempo stretches, a ring; `segs_n` pushed so far.
    segs: Box<[Seg]>,
    segs_n: u64,
    /// Where the last lookup found its stretch (lookups move little).
    hint: u64,
    /// The cuts, and the frequencies they were made for (`NaN`: remake).
    low: Biquad,
    high: Biquad,
    low_hz: f32,
    high_hz: f32,
    /// Filter states: [left, right] for each cut.
    low_s: [State; 2],
    high_s: [State; 2],
}

impl Delay {
    /// UI thread: both lines (5.5 s at 192 kHz each) and the tempo list are
    /// allocated here.
    pub fn new(rate: f64) -> Self {
        let mut d = Self(Box::new(Inner {
            rate,
            l: written(LEN),
            r: written(LEN),
            pos: 0,
            floor: 0,
            segs: vec![Seg::default(); SEGS].into_boxed_slice(),
            segs_n: 0,
            hint: 0,
            low: Biquad::default(),
            high: Biquad::default(),
            low_hz: f32::NAN,
            high_hz: f32::NAN,
            low_s: [State::default(); 2],
            high_s: [State::default(); 2],
        }));
        d.set_sample_rate(rate);
        d
    }

    pub fn sample_rate(&self) -> f64 {
        self.0.rate
    }

    /// The longest echo at this rate (samples).
    pub fn max_delay(&self) -> f64 {
        self.0.max_delay()
    }
}

impl Inner {
    fn max_delay(&self) -> f64 {
        (MAX_SECONDS * self.rate).min((LEN - 2) as f64)
    }

    fn seg(&self, n: u64) -> Seg {
        self.segs[(n % SEGS as u64) as usize]
    }

    /// The tempo for the samples from `pos` on: a new stretch if it changed.
    fn tempo(&mut self, tps: f64) {
        if self.segs_n > 0 {
            let last = self.seg(self.segs_n - 1);
            if last.tps.to_bits() == tps.to_bits() {
                return;
            }
            if last.at == self.pos {
                // Nothing played at the old tempo: replace it.
                self.segs[((self.segs_n - 1) % SEGS as u64) as usize].tps = tps;
                return;
            }
            let tick = last.tick + (self.pos - last.at) as f64 * last.tps;
            self.push(Seg { at: self.pos, tick, tps });
        } else {
            self.push(Seg { at: self.pos, tick: 0.0, tps });
        }
    }

    fn push(&mut self, s: Seg) {
        self.segs[(self.segs_n % SEGS as u64) as usize] = s;
        self.segs_n += 1;
    }

    /// The echo's distance (samples) for output sample `p` and a synced time
    /// of `ticks`: back along the song's clock.
    #[inline]
    fn synced(&mut self, p: u64, ticks: f64) -> f64 {
        let n = self.segs_n;
        let last = self.seg(n - 1);
        let target = last.tick + (p - last.at) as f64 * last.tps - ticks;
        let oldest = n.saturating_sub(SEGS as u64);
        let mut k = self.hint.clamp(oldest, n - 1);
        while k + 1 < n && self.seg(k + 1).tick <= target {
            k += 1;
        }
        while k > oldest && self.seg(k).tick > target {
            k -= 1;
        }
        self.hint = k;
        let s = self.seg(k);
        p as f64 - (s.at as f64 + (target - s.tick) / s.tps)
    }

    /// One side's line at fractional sample `at` (silence before `floor`).
    #[inline]
    fn read(line: &[f32], floor: u64, i0: i64, frac: f32) -> f32 {
        let tap = |i: i64| if i < floor as i64 { 0.0 } else { line[(i as u64 & MASK) as usize] };
        let (a, b) = (tap(i0), tap(i0 + 1));
        a + (b - a) * frac
    }

    /// The cuts for this block's start values (remade only when they move).
    fn cuts(&mut self, low: f32, high: f32) {
        if low.to_bits() != self.low_hz.to_bits() {
            self.low_hz = low;
            let was = self.low.on;
            self.low = if low <= PARAMS[LOW_CUT].min { Biquad::default() } else { Biquad::butterworth(true, low as f64, self.rate) };
            if !was {
                self.low_s = [State::default(); 2];
            }
        }
        if high.to_bits() != self.high_hz.to_bits() {
            self.high_hz = high;
            let was = self.high.on;
            self.high = if high >= PARAMS[HIGH_CUT].max { Biquad::default() } else { Biquad::butterworth(false, high as f64, self.rate) };
            if !was {
                self.high_s = [State::default(); 2];
            }
        }
    }
}

impl Fx for Delay {
    fn params(&self) -> &'static [ParamSpec] {
        PARAMS
    }

    /// Coefficients, the clock and the tail start again (no allocation, no
    /// clearing: the lines' old samples are behind `floor`).
    fn set_sample_rate(&mut self, rate: f64) {
        self.0.set_sample_rate(rate);
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn process(&mut self, b: &Block, l: &mut [f32], r: &mut [f32]) {
        self.0.process(b, l, r);
    }
}

impl Inner {
    fn set_sample_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.low_hz = f32::NAN;
        self.high_hz = f32::NAN;
        self.segs_n = 0;
        self.hint = 0;
        self.reset();
    }

    /// Everything written so far counts as silence; the filters start again.
    fn reset(&mut self) {
        self.floor = self.pos;
        self.low_s = [State::default(); 2];
        self.high_s = [State::default(); 2];
    }

    fn process(&mut self, b: &Block, l: &mut [f32], r: &mut [f32]) {
        let tps = if b.ticks_per_sample > 0.0 { b.ticks_per_sample } else { DEFAULT_BPM / 60.0 * PPQ / self.rate };
        self.tempo(tps);
        // Switches and the cuts: the block's start value (the same however
        // the host cuts the block, so any buffer size renders alike).
        self.cuts(b.now[LOW_CUT], b.now[HIGH_CUT]);
        let sync = b.now[SYNC] >= 0.5;
        let feel = FEELS[((b.now[FEEL] + 0.5).max(0.0) as usize).min(2)];
        let ping = b.now[PING_PONG] >= 0.5;
        let dmax = self.max_delay();
        for i in 0..l.len().min(r.len()) {
            let p = self.pos;
            let d = if sync { self.synced(p, b.value(BEATS, i) as f64 * PPQ * feel) } else { b.value(TIME, i) as f64 * self.rate / 1000.0 };
            let at = p as f64 - d.clamp(1.0, dmax);
            let i0 = chip::math::floor(at);
            let frac = (at - i0) as f32;
            let i0 = i0 as i64;
            let (yl, yr) = (Self::read(&self.l, self.floor, i0, frac), Self::read(&self.r, self.floor, i0, frac));
            let (xl, xr) = (l[i], r[i]);
            // A NaN or an infinity enters the line as silence (the dry
            // signal is left as it is).
            let (sl, sr) = (finite(xl), finite(xr));
            let fb = b.value(FEEDBACK, i) * (FEEDBACK_MAX / 100.0);
            let (inl, inr) = if ping { (0.5 * (sl + sr) + fb * yr, fb * yl) } else { (sl + fb * yl, sr + fb * yr) };
            let [ll, lr] = &mut self.low_s;
            let [hl, hr] = &mut self.high_s;
            let wl = self.high.run(hl, self.low.run(ll, inl as f64)) as f32;
            let wr = self.high.run(hr, self.low.run(lr, inr as f64)) as f32;
            let w = (p & MASK) as usize;
            self.l[w] = line_flush(wl);
            self.r[w] = line_flush(wr);
            self.pos = p + 1;
            let m = b.value(MIX, i) * 0.01;
            if m >= 1.0 {
                l[i] = yl;
                r[i] = yr;
            } else if m > 0.0 {
                l[i] = xl * (1.0 - m) + yl * m;
                r[i] = xr * (1.0 - m) + yr * m;
            }
        }
    }
}

#[cfg(test)]
#[path = "delay_tests.rs"]
mod tests;
