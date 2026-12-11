//! Reverb (batch 4, DC13; the reference manual 29.32 Reverb; the
//! device-chain spec §4). A fixed algorithmic reverb: one design, six
//! settings, no modes.
//!
//! - **Signal path.** Each side goes through the pre-delay, then through
//!   four Schroeder allpasses in series (the input diffusion: one click
//!   becomes a smear), into a feedback-delay network of eight lines (left
//!   into the even lines, right into the odd ones). The lines' outputs are
//!   mixed by a Hadamard matrix (orthogonal, so the mixing neither adds nor
//!   loses energy) and fed back. Each side's wet signal is a different
//!   ±1 sum of the eight lines (two rows of the same matrix), so the sides
//!   are decorrelated.
//! - **Decay** is the time for the tail to fall 60 dB (as in the reference),
//!   at low frequencies. Each line's feedback gain is set by its own length,
//!   `10^(−3·len / (decay·rate))`, so every path round the network loses
//!   60 dB in exactly `decay` seconds whatever route it takes (Jot's rule);
//!   that is why the measured decay follows the setting (DC13 asks for
//!   ±10 %).
//! - **Damping** makes high frequencies die sooner: a one-pole low-pass in
//!   each line with gain 1 at DC (so Decay holds at low frequencies) and,
//!   at [`DAMP_HZ`], the gain that gives a decay up to [`DAMP_MAX`] times
//!   shorter at 100 % (none at 0 %, about 3.2 times at 50 %); above it
//!   shorter still.
//! - **The input diffusers** ring too; their gain drops for short decays so
//!   their ring always dies [`DIFF_SPEED`] times sooner than the tail.
//! - **Size** scales the eight line lengths from [`SIZE_MIN`] of the base
//!   lengths (a small, metallic room, as the reference describes a tiny
//!   Size) to the base lengths, 30 to 73 ms (a hall). Lengths are whole
//!   samples at rest; while Size moves they glide (read between samples),
//!   so turning it never clicks. A decay shorter than twice the longest
//!   line shrinks the lines to fit (otherwise a short decay in a big room
//!   is a handful of separate echoes, not a tail).
//! - **Pre-delay** (0 to 250 ms) delays the wet signal only. **Width**
//!   narrows the wet signal toward mono (0 %: mono).
//! - **Mix** is an equal-loudness blend (the owner's choice,
//!   d-2026-12-10-36): the level stays the same at any Mix. Two parts:
//!   the wet signal is scaled to the dry signal's level ([`Coefs`]' `norm`:
//!   for white noise of power σ² per side, the lines settle at power
//!   `8·IN_GAIN²·σ² / Σ(1 − gᵢ²)`, since the Hadamard mix keeps energy, and
//!   each side's tap sum has that power, so `norm = √(Σ(1 − gᵢ²) / 8) /
//!   IN_GAIN` gives the wet side σ² whatever the Decay and Size; Damping is
//!   left out of it, so with Damping the wet's highs are quieter, which is
//!   what Damping is for, and its lows stay at the dry level), and the
//!   two are crossfaded at equal power, dry `cos(π/2·m)`, wet `sin(π/2·m)`
//!   (dry and wet are uncorrelated, so their powers add to σ²). At 0 % the
//!   output is the input bit for bit (the network still runs, so raising
//!   Mix brings in a tail that is already there).
//! - **The audio thread.** Every buffer is allocated in [`Reverb::new`] (UI
//!   thread), sized for [`MAX_RATE`]: the lines for the largest Size, the
//!   pre-delay for 250 ms. A rate change on the audio thread only picks how
//!   much of each buffer is used. Above `MAX_RATE` the times are clamped to
//!   what the buffers hold.
//! - **Determinism and denormals.** Per sample only `+ − × ÷` on `f32`;
//!   `chip::math` (f64) for the coefficients, once per changed setting. Every
//!   value written to a buffer or a filter state goes through
//!   [`super::flush`], so the tail ends in exact zeros and never holds a
//!   subnormal. A NaN or an infinity in the input is taken as silence by the
//!   network (it would otherwise ring forever); the dry path passes it on.
//!
//! Parameters are DC1's table (`ui::devices::reverb::PARAMS`) index for
//! index: the UI sends its values as they are.

use super::{flush, Block, Fx, ParamSpec, BLOCK, MAX_RATE};

/// The parameters, in their units, in the UI table's order.
pub const PARAMS: &[ParamSpec] = &[
    ParamSpec { name: "Size", min: 0.0, max: 100.0, default: 50.0, smooth: true },
    ParamSpec { name: "Decay", min: 0.1, max: 20.0, default: 2.0, smooth: true },
    ParamSpec { name: "Pre-delay", min: 0.0, max: 250.0, default: 20.0, smooth: true },
    ParamSpec { name: "Damping", min: 0.0, max: 100.0, default: 50.0, smooth: true },
    ParamSpec { name: "Width", min: 0.0, max: 100.0, default: 100.0, smooth: true },
    ParamSpec { name: "Mix", min: 0.0, max: 100.0, default: 30.0, smooth: true },
];

/// Parameter indices (`PARAMS`).
pub const SIZE: usize = 0;
pub const DECAY: usize = 1;
pub const PREDELAY: usize = 2;
pub const DAMPING: usize = 3;
pub const WIDTH: usize = 4;
pub const MIX: usize = 5;

/// The feedback-delay network's lines.
pub const LINES: usize = 8;
/// The lines' lengths at Size 100 % (ms): spread so their echoes don't
/// line up.
pub const LINE_MS: [f64; LINES] = [29.7, 37.1, 41.1, 43.7, 53.3, 59.9, 67.7, 73.1];
/// The lines' lengths at Size 0 %, as a share of [`LINE_MS`].
pub const SIZE_MIN: f64 = 0.15;
/// The longest line is at most this share of the decay time.
const SHORT: f64 = 0.5;
/// The input diffusers' lengths (ms), per side.
const DIFF_MS: [[f64; 4]; 2] = [[3.11, 2.29, 7.73, 5.87], [2.93, 2.47, 7.31, 6.29]];
/// The diffusers' allpass gain, at most: lower for short decays, so their
/// own ring dies at least [`DIFF_SPEED`] times sooner than the tail and
/// never lengthens it.
const DIFF_G: f64 = 0.6;
const DIFF_SPEED: f64 = 4.0;
/// The longest pre-delay (ms): the parameter's maximum.
const PREDELAY_MAX_MS: f64 = 250.0;
/// At Damping 100 % the decay at [`DAMP_HZ`] (and above) is this many
/// times shorter than at low frequencies.
pub const DAMP_MAX: f64 = 10.0;
/// Where Damping's decay ratio is set (Hz).
pub const DAMP_HZ: f64 = 4_000.0;
/// The wet level: 1/√8 for the eight-line sum, and the share of the input
/// that goes in.
const TAP: f32 = 0.353_553_4;
const IN_GAIN: f32 = 0.5;

/// Samples a buffer needs for `ms` at `rate`, plus room to read between
/// samples, rounded up to a power of two (the index wraps by a mask).
fn capacity(ms: f64, rate: f64) -> usize {
    ((ms * 0.001 * rate) as usize + 3).next_power_of_two()
}

/// A delay line: a ring buffer allocated for `MAX_RATE`, of which `mask + 1`
/// samples are in use at the current rate.
#[derive(Clone, Debug)]
struct Line {
    buf: Box<[f32]>,
    mask: usize,
    /// Where the next sample goes.
    w: usize,
    /// Samples pushed since the line was cleared (at most `mask + 1`): older
    /// slots hold what was there before and read as 0, so clearing is O(1)
    /// on the audio thread (batch 4b review G10), not a pass over the buffer.
    fresh: usize,
}

impl Line {
    /// UI thread: the buffer for `ms` at `MAX_RATE`, written once here (not
    /// a zeroed allocation the OS fills in lazily), so the audio thread's
    /// first writes don't fault pages in (batch 4b review G10).
    fn new(ms: f64) -> Self {
        let n = capacity(ms, MAX_RATE);
        let mut buf = Vec::with_capacity(n);
        buf.resize(n, 0.0f32);
        Self { buf: buf.into_boxed_slice(), mask: 0, w: 0, fresh: 0 }
    }

    /// The part in use for `ms` at `rate` (within the buffer); cleared.
    fn use_for(&mut self, ms: f64, rate: f64) {
        self.mask = capacity(ms, rate).min(self.buf.len()) - 1;
        self.clear();
    }

    /// The longest delay it holds now (samples).
    fn max_delay(&self) -> f32 {
        (self.mask - 1) as f32
    }

    /// Every sample reads as 0 from now: O(1).
    fn clear(&mut self) {
        self.w = 0;
        self.fresh = 0;
    }

    #[inline]
    fn push(&mut self, x: f32) {
        self.buf[self.w] = flush(x);
        self.w = (self.w + 1) & self.mask;
        if self.fresh <= self.mask {
            self.fresh += 1;
        }
    }

    /// The sample `k` pushes before the newest (0: the newest), or 0 if it
    /// was pushed before the last clear.
    #[inline]
    fn at(&self, k: usize) -> f32 {
        if k < self.fresh {
            self.buf[self.w.wrapping_sub(1).wrapping_sub(k) & self.mask]
        } else {
            0.0
        }
    }

    /// The sample written `d` pushes ago (`d` ≥ 1 is the newest but one; 0
    /// is the newest), between samples for a fractional `d`: exactly a
    /// stored sample when `d` is whole.
    #[inline]
    fn read(&self, d: f32) -> f32 {
        let i = d as usize; // d ≥ 0: toward zero is floor
        let f = d - i as f32;
        let a = self.at(i);
        if f == 0.0 {
            a
        } else {
            a + (self.at(i + 1) - a) * f
        }
    }

    /// The sample written exactly `d` pushes before the next one (`d` ≥ 1).
    #[inline]
    fn tap(&self, d: usize) -> f32 {
        self.at(d - 1)
    }
}

/// A Schroeder allpass on a [`Line`]: `v = x − g·v[n−d]`, `y = g·v + v[n−d]`.
#[derive(Clone, Debug)]
struct Allpass {
    line: Line,
    ms: f64,
    d: usize,
}

impl Allpass {
    fn new(ms: f64) -> Self {
        Self { line: Line::new(ms), ms, d: 1 }
    }

    fn set_rate(&mut self, rate: f64) {
        self.line.use_for(self.ms, rate);
        self.d = ((chip::math::round(self.ms * 0.001 * rate)) as usize).clamp(1, self.line.mask - 1);
    }

    #[inline]
    fn run(&mut self, x: f32, g: f32) -> f32 {
        let z = self.line.tap(self.d);
        let v = x - g * z;
        self.line.push(v);
        g * v + z
    }
}

/// The one-pole low-pass pole `a` (`y = (1 − a)·x + a·y[n−1]`, gain 1 at
/// DC) whose gain at angular frequency `w` is `p` (0 < p ≤ 1).
fn pole_for(p: f64, w: f64) -> f64 {
    // (1 − a)² = p²·(1 − 2a·cos w + a²), the root in [0, 1).
    let q = p * p;
    if q >= 1.0 {
        return 0.0;
    }
    let (c, e) = (chip::math::cos(w), 1.0 - q);
    let b = 2.0 - 2.0 * q * c;
    (b - chip::math::sqrt((b * b - 4.0 * e * e).max(0.0))) / (2.0 * e)
}

/// The network's coefficients for one setting of Size, Decay and Damping.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Coefs {
    /// The settings (bits) they were made for.
    key: [u32; 3],
    /// Each line's length (samples, whole), feedback gain and damping pole.
    len: [f32; LINES],
    g: [f32; LINES],
    a: [f32; LINES],
    /// The diffusers' gain per stage (the longer side's length sets it).
    dg: [f32; 4],
    /// The wet level that matches the dry level (see Mix above).
    norm: f32,
}

impl Coefs {
    const NONE: Coefs = Coefs { key: [u32::MAX; 3], len: [1.0; LINES], g: [0.0; LINES], a: [0.0; LINES], dg: [0.0; 4], norm: 0.0 };

    fn key(p: &[f32]) -> [u32; 3] {
        [p[SIZE].to_bits(), p[DECAY].to_bits(), p[DAMPING].to_bits()]
    }

    /// UI or audio thread: arithmetic and `chip::math` only.
    fn new(p: &[f32], rate: f64, max: &[f32; LINES]) -> Self {
        let size = PARAMS[SIZE].clamp(p[SIZE]) as f64 / 100.0;
        let decay = PARAMS[DECAY].clamp(p[DECAY]) as f64;
        let damping = PARAMS[DAMPING].clamp(p[DAMPING]) as f64 / 100.0;
        // A decay shorter than twice the longest line would be separate
        // echoes, not a tail: the lines shrink to fit it.
        let scale = (SIZE_MIN + (1.0 - SIZE_MIN) * size).min(SHORT * decay * 1000.0 / LINE_MS[LINES - 1]);
        // The decay ratio at DAMP_HZ: 1 at 0 %, DAMP_MAX at 100 %, evenly in
        // log between (50 %: √DAMP_MAX).
        let k = chip::math::exp(chip::math::ln(DAMP_MAX) * damping);
        let w = (2.0 * chip::math::PI * DAMP_HZ / rate).min(0.9 * chip::math::PI);
        // −60 dB (ln 1000) over `decay` seconds: ln of the gain per sample.
        let per_sample = -core::f64::consts::LN_10 * 3.0 / (decay * rate);
        let mut c = Coefs { key: Self::key(p), ..Self::NONE };
        for i in 0..LINES {
            let len = chip::math::round(LINE_MS[i] * scale * 0.001 * rate).clamp(1.0, max[i] as f64);
            let ln_g = per_sample * len;
            c.len[i] = len as f32;
            c.g[i] = chip::math::exp(ln_g) as f32;
            c.a[i] = pole_for(chip::math::exp(ln_g * (k - 1.0)), w) as f32;
        }
        // The wet level: for white noise of power σ² per side the lines
        // settle where what the loops lose equals what comes in (the
        // Hadamard mix keeps energy), at 8·IN_GAIN²·σ² / Σ(1 − gᵢ²), and
        // each side's tap sum has that power. Damping is left out: it takes
        // highs away, as it should, and leaves the lows at the dry level.
        let loss: f64 = c.g.iter().map(|&g| 1.0 - g as f64 * g as f64).sum();
        c.norm = (chip::math::sqrt(loss / LINES as f64) / IN_GAIN as f64) as f32;
        for (i, dg) in c.dg.iter_mut().enumerate() {
            let len = chip::math::round(DIFF_MS[0][i].max(DIFF_MS[1][i]) * 0.001 * rate).max(1.0);
            *dg = chip::math::exp(per_sample * DIFF_SPEED * len).min(DIFF_G) as f32;
        }
        c
    }
}

#[derive(Clone, Debug)]
pub struct Reverb {
    rate: f64,
    // Boxed (allocated in `new`): the device's enum stays small.
    pre: Box<[Line; 2]>,
    diff: Box<[[Allpass; 4]; 2]>,
    lines: Box<[Line; LINES]>,
    /// The damping filters' states.
    damp: [f32; LINES],
    /// The longest length each line holds at this rate.
    max_len: [f32; LINES],
    /// The coefficients at the last block's start and end.
    cache: Box<[Coefs; 2]>,
    /// The Mix law's gains (dry, wet) for the last Mix value (bits).
    mix_gains: (u32, f32, f32),
}

impl Reverb {
    /// UI thread: every buffer is allocated here, sized for `MAX_RATE`.
    pub fn new(rate: f64) -> Self {
        let mut r = Self {
            rate,
            pre: Box::new(std::array::from_fn(|_| Line::new(PREDELAY_MAX_MS))),
            diff: Box::new(std::array::from_fn(|s| std::array::from_fn(|i| Allpass::new(DIFF_MS[s][i])))),
            lines: Box::new(std::array::from_fn(|i| Line::new(LINE_MS[i]))),
            damp: [0.0; LINES],
            max_len: [1.0; LINES],
            cache: Box::new([Coefs::NONE; 2]),
            mix_gains: (0f32.to_bits(), 1.0, 0.0),
        };
        r.set_sample_rate(rate);
        r
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }

    /// Tests: the largest magnitude held anywhere in the live state (what
    /// the lines can still give back), and the smallest non-zero one (to show no subnormal is ever kept).
    #[cfg(test)]
    pub(crate) fn state_extremes(&self) -> (f32, f32) {
        let mut big = 0f32;
        let mut small = f32::INFINITY;
        let mut see = |v: f32| {
            let a = v.abs();
            big = big.max(a);
            if a != 0.0 {
                small = small.min(a);
            }
        };
        let all = self.pre.iter().chain(self.diff.iter().flatten().map(|a| &a.line)).chain(self.lines.iter());
        for l in all {
            (0..l.fresh).for_each(|k| see(l.at(k)));
        }
        self.damp.iter().for_each(|&v| see(v));
        (big, small)
    }

    /// The coefficients for `p`, from the cache when the settings are the
    /// same as at either end of the last block.
    fn coefs(&self, p: &[f32]) -> Coefs {
        let key = Coefs::key(p);
        if key == self.cache[1].key {
            self.cache[1]
        } else if key == self.cache[0].key {
            self.cache[0]
        } else {
            Coefs::new(p, self.rate, &self.max_len)
        }
    }
}

/// The equal-power law: (dry, wet) gains at Mix `pct` (0 to 100): exactly
/// (1, 0) at 0 % and (0, 1) at 100 %.
pub fn mix_law(pct: f32) -> (f32, f32) {
    let m = (pct.clamp(0.0, 100.0) as f64) * 0.01;
    if m == 0.0 {
        return (1.0, 0.0);
    }
    if m == 1.0 {
        return (0.0, 1.0);
    }
    let x = 0.5 * chip::math::PI * m;
    (chip::math::cos(x) as f32, chip::math::sin(x) as f32)
}

impl Reverb {
    /// [`mix_law`], remembered for the last value (a Mix at rest costs nothing).
    fn mix_gains(&mut self, pct: f32) -> (f32, f32) {
        if pct.to_bits() != self.mix_gains.0 {
            let (d, w) = mix_law(pct);
            self.mix_gains = (pct.to_bits(), d, w);
        }
        (self.mix_gains.1, self.mix_gains.2)
    }
}

/// The 8-point Hadamard transform, scaled to be orthogonal (1/√8).
#[inline]
fn hadamard(v: &mut [f32; LINES]) {
    let mut h = 1;
    while h < LINES {
        let mut i = 0;
        while i < LINES {
            for j in i..i + h {
                let (a, b) = (v[j], v[j + h]);
                v[j] = a + b;
                v[j + h] = a - b;
            }
            i += 2 * h;
        }
        h *= 2;
    }
    for x in v.iter_mut() {
        *x *= TAP;
    }
}

/// The two sides' output taps: rows 1 and 2 of the Hadamard matrix.
const TAP_L: [f32; LINES] = [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0];
const TAP_R: [f32; LINES] = [1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0];

impl Fx for Reverb {
    fn params(&self) -> &'static [ParamSpec] {
        PARAMS
    }

    fn set_sample_rate(&mut self, rate: f64) {
        self.rate = rate;
        for p in self.pre.iter_mut() {
            p.use_for(PREDELAY_MAX_MS, rate);
        }
        for a in self.diff.iter_mut().flatten() {
            a.set_rate(rate);
        }
        for (i, l) in self.lines.iter_mut().enumerate() {
            l.use_for(LINE_MS[i], rate);
            self.max_len[i] = l.max_delay();
        }
        *self.cache = [Coefs::NONE; 2];
        self.reset();
    }

    /// O(1) per line: nothing is written (batch 4b review G10).
    fn reset(&mut self) {
        for l in self.pre.iter_mut().chain(self.lines.iter_mut()) {
            l.clear();
        }
        for a in self.diff.iter_mut().flatten() {
            a.line.clear();
        }
        self.damp = [0.0; LINES];
    }

    fn process(&mut self, b: &Block, l: &mut [f32], r: &mut [f32]) {
        let c0 = self.coefs(&b.now);
        let c1 = if b.next[..MIX] == b.now[..MIX] { c0 } else { self.coefs(&b.next) };
        *self.cache = [c0, c1];
        let moving = c0 != c1;
        let dry_only = b.now[MIX] == 0.0 && b.next[MIX] == 0.0;
        let ms_to_samples = (self.rate * 0.001) as f32;
        let pre_max = self.pre[0].max_delay();
        let (mut len, mut g, mut a, mut dg, mut norm) = (c0.len, c0.g, c0.a, c0.dg, c0.norm);
        // The Mix law's gains at the block's two ends, a straight line between.
        let (d0, w0) = self.mix_gains(b.now[MIX]);
        let (d1, w1) = if b.next[MIX] == b.now[MIX] { (d0, w0) } else { mix_law(b.next[MIX]) };
        for i in 0..l.len().min(r.len()) {
            let (xl, xr) = (l[i], r[i]);
            if moving {
                let x = (b.offset + i) as f32 * (1.0 / BLOCK as f32);
                for k in 0..LINES {
                    len[k] = c0.len[k] + (c1.len[k] - c0.len[k]) * x;
                    g[k] = c0.g[k] + (c1.g[k] - c0.g[k]) * x;
                    a[k] = c0.a[k] + (c1.a[k] - c0.a[k]) * x;
                }
                for k in 0..4 {
                    dg[k] = c0.dg[k] + (c1.dg[k] - c0.dg[k]) * x;
                }
                norm = c0.norm + (c1.norm - c0.norm) * x;
            }
            // Pre-delay, then the input diffusion, per side.
            let d = (b.value(PREDELAY, i) * ms_to_samples).clamp(0.0, pre_max);
            let mut inp = [0f32; 2];
            for (s, x) in [xl, xr].into_iter().enumerate() {
                self.pre[s].push(if x.is_finite() { x * IN_GAIN } else { 0.0 });
                let mut y = self.pre[s].read(d);
                for (ap, &g) in self.diff[s].iter_mut().zip(&dg) {
                    y = ap.run(y, g);
                }
                inp[s] = y;
            }
            // The network: read, damp, tap, mix, feed back.
            let mut v = [0f32; LINES];
            let (mut wl, mut wr) = (0f32, 0f32);
            for k in 0..LINES {
                let y = self.lines[k].read(len[k] - 1.0);
                wl += TAP_L[k] * y;
                wr += TAP_R[k] * y;
                let s = flush(y + (self.damp[k] - y) * a[k]);
                self.damp[k] = s;
                v[k] = g[k] * s;
            }
            hadamard(&mut v);
            for (k, line) in self.lines.iter_mut().enumerate() {
                line.push(v[k] + inp[k & 1]);
            }
            if dry_only {
                continue;
            }
            // Width on the wet signal (mid and side), then the mix.
            let (wl, wr) = (wl * TAP * norm, wr * TAP * norm);
            let mid = 0.5 * (wl + wr);
            let side = 0.5 * (wl - wr) * (b.value(WIDTH, i) * 0.01);
            let x = (b.offset + i) as f32 * (1.0 / BLOCK as f32);
            let (dry, wet) = (d0 + (d1 - d0) * x, w0 + (w1 - w0) * x);
            l[i] = xl * dry + (mid + side) * wet;
            r[i] = xr * dry + (mid - side) * wet;
        }
    }
}

#[cfg(test)]
#[path = "reverb_tests.rs"]
mod tests;
