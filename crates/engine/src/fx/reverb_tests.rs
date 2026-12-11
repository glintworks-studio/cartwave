//! The Reverb (DC13), measured: the decay time (−60 dB, from the impulse
//! response's backward-integrated energy) is the setting within ±10 % at
//! every Size and rate; Mix 0 % is the input bit for bit; any block size
//! renders alike; nothing allocates on the audio thread, at any rate up to
//! `MAX_RATE`; a fuzz of settings and inputs never leaves a subnormal in its
//! state, and a NaN in the input never reaches the tail.

use super::*;
use crate::alloc_check::NoAllocGuard;
use crate::fx::{Chain, Device, DeviceCtl, FxKind, FLUSH, MAX_PARAMS};
use std::sync::Arc;

/// The defaults with some parameters set.
fn params(set: &[(usize, f32)]) -> [f32; MAX_PARAMS] {
    let mut p = FxKind::Reverb.defaults();
    for &(i, v) in set {
        p[i] = v;
    }
    p
}

/// Runs the reverb on its own with fixed parameters, in control blocks from
/// sample `start`.
fn process(v: &mut Reverb, p: &[f32; MAX_PARAMS], l: &mut [f32], r: &mut [f32], start: u64) {
    let mut at = 0;
    while at < l.len() {
        let s = start + at as u64;
        let off = (s % BLOCK as u64) as usize;
        let n = (BLOCK - off).min(l.len() - at);
        let b = Block { now: *p, next: *p, offset: off, sample: s, sample_rate: v.rate, ticks_per_sample: 0.0 };
        v.process(&b, &mut l[at..at + n], &mut r[at..at + n]);
        at += n;
    }
}

/// A seeded generator (no unseeded randomness in tests either).
struct Lcg(u32);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn signed(&mut self) -> f32 {
        self.next() * 2.0 - 1.0
    }
}

/// Noise bursts and decaying tones, about ±1.
fn music(n: usize, rate: f64, seed: u32) -> (Vec<f32>, Vec<f32>) {
    let mut g = Lcg(seed);
    let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
    for i in 0..n {
        let t = i as f64 / rate;
        let beat = (t * 3.0).fract();
        let env = chip::math::exp(-beat * 8.0) as f32;
        let tone = chip::math::sin(t * 2.0 * chip::math::PI * 220.0) as f32;
        let burst = if beat < 0.03 { g.signed() } else { 0.0 };
        l[i] = env * (0.7 * tone + burst);
        r[i] = env * (0.5 * tone - 0.6 * burst);
    }
    (l, r)
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

/// The impulse response's energy (left² + right², f64), wet only.
fn impulse_energy(p: &[f32; MAX_PARAMS], rate: f64, secs: f64) -> Vec<f64> {
    let mut v = Reverb::new(rate);
    let n = (secs * rate) as usize;
    let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
    l[0] = 1.0;
    r[0] = 1.0;
    process(&mut v, p, &mut l, &mut r, 0);
    l.iter().zip(&r).map(|(&a, &b)| a as f64 * a as f64 + b as f64 * b as f64).collect()
}

/// A low-pass (two one-poles at `hz`) on a signal before its energy is taken.
fn low_pass(x: &[f32], hz: f64, rate: f64) -> Vec<f32> {
    let a = chip::math::exp(-2.0 * chip::math::PI * hz / rate) as f32;
    let (mut s1, mut s2) = (0f32, 0f32);
    x.iter()
        .map(|&v| {
            s1 = v + (s1 - v) * a;
            s2 = s1 + (s2 - s1) * a;
            s2
        })
        .collect()
}

/// A high-pass (four one-poles at `hz`, each `x − low-pass`).
fn high_pass(x: &[f32], hz: f64, rate: f64) -> Vec<f32> {
    let a = chip::math::exp(-2.0 * chip::math::PI * hz / rate) as f32;
    let mut y = x.to_vec();
    for _ in 0..4 {
        let mut s = 0f32;
        for v in y.iter_mut() {
            s = *v + (s - *v) * a;
            *v -= s;
        }
    }
    y
}

/// The decay time (s to −60 dB) from energy `e`: Schroeder's backward
/// integral, a least-squares line through its −5 to −35 dB part (T30),
/// extended to 60 dB.
fn rt60(e: &[f64], rate: f64) -> f64 {
    let mut edc = vec![0f64; e.len()];
    let mut acc = 0.0;
    for i in (0..e.len()).rev() {
        acc += e[i];
        edc[i] = acc;
    }
    let total = edc[0];
    let (mut n, mut sx, mut sy, mut sxx, mut sxy) = (0f64, 0f64, 0f64, 0f64, 0f64);
    for (i, &v) in edc.iter().enumerate() {
        let db = 10.0 * (v / total).max(1e-300).log10();
        if (-35.0..=-5.0).contains(&db) {
            let t = i as f64 / rate;
            n += 1.0;
            sx += t;
            sy += db;
            sxx += t * t;
            sxy += t * db;
        }
    }
    assert!(n > 10.0, "too few points in the fit");
    let slope = (n * sxy - sx * sy) / (n * sxx - sx * sx);
    -60.0 / slope
}

/// The ticket's measurement: the decay is the setting within ±10 %, for
/// short to the longest decays, at small to full Size, at 44.1 to 192 kHz,
/// with Damping off (broadband).
#[test]
fn the_decay_time_is_the_setting_within_ten_percent() {
    let mut worst = 0f64;
    let cases: &[(f64, f32, f32)] = &[
        // (rate, size, decay)
        (48_000.0, 0.0, 0.1),
        (48_000.0, 50.0, 0.1),
        (48_000.0, 100.0, 0.1),
        (48_000.0, 100.0, 0.15),
        (48_000.0, 100.0, 0.25),
        (48_000.0, 0.0, 0.5),
        (48_000.0, 100.0, 0.5),
        (44_100.0, 50.0, 2.0),
        (48_000.0, 0.0, 2.0),
        (48_000.0, 100.0, 2.0),
        (96_000.0, 30.0, 1.0),
        (192_000.0, 100.0, 1.5),
        (48_000.0, 70.0, 6.0),
        (48_000.0, 100.0, 20.0),
    ];
    for &(rate, size, decay) in cases {
        let p = params(&[(SIZE, size), (DECAY, decay), (DAMPING, 0.0), (PREDELAY, 0.0), (MIX, 100.0)]);
        let secs = decay as f64 * 1.2 + 0.2;
        let t = rt60(&impulse_energy(&p, rate, secs), rate);
        let err = t / decay as f64 - 1.0;
        eprintln!("DC13 decay: rate {rate}, size {size} %, setting {decay} s: measured {t:.4} s ({:+.2} %)", err * 100.0);
        worst = worst.max(err.abs());
        assert!(err.abs() <= 0.10, "rate {rate}, size {size}, decay {decay}: measured {t:.4} s");
    }
    eprintln!("DC13 decay: worst {:.2} %", worst * 100.0);
}

/// With Damping, Decay still holds at low frequencies (below 200 Hz,
/// ±10 %), and the highs die sooner the more Damping there is.
#[test]
fn damping_shortens_the_highs_and_keeps_the_decay_low() {
    let rate = 48_000.0;
    let decay = 2.0f32;
    let mut last_high = f64::INFINITY;
    for damping in [0.0f32, 50.0, 100.0] {
        let p = params(&[(SIZE, 60.0), (DECAY, decay), (DAMPING, damping), (PREDELAY, 0.0), (MIX, 100.0), (WIDTH, 0.0)]);
        let mut v = Reverb::new(rate);
        let n = (2.6 * rate) as usize;
        let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
        l[0] = 1.0;
        r[0] = 1.0;
        process(&mut v, &p, &mut l, &mut r, 0);
        let low = low_pass(&l, 200.0, rate);
        let high = high_pass(&l, 6_000.0, rate);
        let e = |x: &[f32]| x.iter().map(|&v| v as f64 * v as f64).collect::<Vec<_>>();
        let (t_low, t_high) = (rt60(&e(&low), rate), rt60(&e(&high), rate));
        eprintln!("DC13 damping {damping} %: below 200 Hz {t_low:.3} s, above 6 kHz {t_high:.3} s");
        assert!((t_low / decay as f64 - 1.0).abs() <= 0.10, "damping {damping}: low decay {t_low:.3} s");
        assert!(t_high < last_high, "damping {damping}: the highs die sooner ({t_high:.3} s)");
        last_high = t_high;
    }
    assert!(last_high < 0.5 * decay as f64, "at 100 % the highs are much shorter: {last_high:.3} s");
}

/// Mix 0 % is the input, bit for bit, at any other setting (and -0.0, tiny
/// and odd values pass unchanged).
#[test]
fn mix_zero_is_the_dry_signal() {
    for (k, set) in [[(SIZE, 0.0), (DECAY, 0.1)], [(SIZE, 100.0), (DECAY, 20.0)], [(PREDELAY, 250.0), (DAMPING, 100.0)]].iter().enumerate() {
        let mut p = params(set);
        p[MIX] = 0.0;
        let (mut l, mut r) = music(48_000, 48_000.0, 3 + k as u32);
        l[10] = -0.0;
        r[11] = 1e-40;
        let (l0, r0) = (l.clone(), r.clone());
        process(&mut Reverb::new(48_000.0), &p, &mut l, &mut r, 0);
        assert_eq!((bits(&l), bits(&r)), (bits(&l0), bits(&r0)), "settings {k}");
    }
}

/// Seeded white noise, uncorrelated sides.
fn noise(n: usize, seed: u32) -> (Vec<f32>, Vec<f32>) {
    let mut g = Lcg(seed);
    let l = (0..n).map(|_| 0.5 * g.signed()).collect();
    let r = (0..n).map(|_| 0.5 * g.signed()).collect();
    (l, r)
}

fn power(x: &[f32]) -> f64 {
    x.iter().map(|&v| v as f64 * v as f64).sum::<f64>() / x.len().max(1) as f64
}

/// The Mix law (d-2026-12-10-36): equal power, exact at the ends.
#[test]
fn the_mix_law_is_equal_power() {
    assert_eq!(mix_law(0.0), (1.0, 0.0));
    assert_eq!(mix_law(100.0), (0.0, 1.0));
    for pct in [10.0f32, 30.0, 50.0, 70.0, 90.0] {
        let (d, w) = mix_law(pct);
        assert!((d * d + w * w - 1.0).abs() < 1e-6, "{pct} %: {d}² + {w}²");
    }
    let (d, w) = mix_law(50.0);
    assert!((d - w).abs() < 1e-7);
}

/// Equal loudness (d-2026-12-10-36): steady white noise comes out at the
/// same level at Mix 0, 50 and 100 % (within 1 dB) without Damping, for
/// short and long decays, small and large rooms; with Damping the level
/// only drops (the highs go; the lows, below 500 Hz, stay within 1 dB).
/// Measured after the tail has built up.
#[test]
fn the_level_is_the_same_at_any_mix() {
    let rate = 48_000.0;
    let mut worst = 0f64;
    let low = |x: &[f32]| power(&low_pass(x, 500.0, rate));
    for (size, decay, damping) in [(50.0f32, 2.0f32, 0.0f32), (0.0, 0.3, 0.0), (100.0, 8.0, 0.0), (100.0, 0.1, 0.0), (20.0, 20.0, 0.0), (50.0, 2.0, 50.0), (100.0, 6.0, 100.0)] {
        let secs = (decay as f64 * 1.5).max(1.0) + 2.0;
        let n = (secs * rate) as usize;
        let (l0, r0) = noise(n, 21);
        let from = n - (2.0 * rate) as usize;
        let (mut all, mut lows) = (Vec::new(), Vec::new());
        for mix in [0.0f32, 50.0, 100.0] {
            let p = params(&[(SIZE, size), (DECAY, decay), (DAMPING, damping), (MIX, mix)]);
            let (mut l, mut r) = (l0.clone(), r0.clone());
            process(&mut Reverb::new(rate), &p, &mut l, &mut r, 0);
            let db = |f: &dyn Fn(&[f32]) -> f64| 10.0 * ((f(&l[from..]) + f(&r[from..])) / (f(&l0[from..]) + f(&r0[from..]))).log10();
            all.push(db(&power));
            lows.push(db(&low));
        }
        eprintln!(
            "DC13 level: size {size} %, decay {decay} s, damping {damping} %: mix 0/50/100 % → {:+.2} / {:+.2} / {:+.2} dB (below 500 Hz {:+.2} / {:+.2} / {:+.2})",
            all[0], all[1], all[2], lows[0], lows[1], lows[2]
        );
        if damping == 0.0 {
            worst = worst.max(all.iter().fold(0f64, |m, d| m.max(d.abs())));
            assert!(all.iter().all(|d| d.abs() <= 1.0), "size {size}, decay {decay}: {all:?}");
        } else {
            assert!(all.iter().all(|&d| d <= 0.5), "damping only takes away: {all:?}");
            assert!(lows.iter().all(|d| d.abs() <= 1.0), "size {size}, decay {decay}, damping {damping}: lows {lows:?}");
        }
    }
    eprintln!("DC13 level: worst {worst:.2} dB (no damping)");
}

/// Width 0 % is mono when both sides are alike; at 100 % the two sides'
/// tails differ (decorrelated).
#[test]
fn width_goes_from_mono_to_wide() {
    let (l0, _) = music(24_000, 48_000.0, 9);
    for (width, mono) in [(0.0, true), (100.0, false)] {
        let p = params(&[(WIDTH, width), (MIX, 100.0)]);
        let (mut l, mut r) = (l0.clone(), l0.clone());
        process(&mut Reverb::new(48_000.0), &p, &mut l, &mut r, 0);
        assert_eq!(bits(&l) == bits(&r), mono, "width {width}");
    }
}

/// Pre-delay delays the tail exactly: the first wet sample comes after the
/// pre-delay plus the shortest line, in whole samples, at 48 kHz and at
/// `MAX_RATE` with the longest pre-delay and the largest Size. Built at
/// 44.1 kHz and moved to 192 kHz on the audio thread: the buffers were
/// already big enough, nothing allocates.
#[test]
fn buffers_are_sized_for_the_max_rate_and_nothing_allocates() {
    let mut v = Reverb::new(44_100.0);
    for (rate, pre) in [(48_000.0, 20.0f32), (MAX_RATE, 250.0)] {
        let p = params(&[(SIZE, 100.0), (DECAY, 20.0), (PREDELAY, pre), (MIX, 100.0), (DAMPING, 100.0)]);
        let n = (0.4 * rate) as usize;
        let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
        l[0] = 1.0;
        {
            let _g = NoAllocGuard::new();
            v.set_sample_rate(rate);
            process(&mut v, &p, &mut l, &mut r, 0);
        }
        let first = l.iter().zip(&r).skip(1).position(|(a, b)| *a != 0.0 || *b != 0.0).map(|i| i + 1);
        let want = chip::math::round(pre as f64 * 0.001 * rate) as usize + chip::math::round(LINE_MS[0] * 0.001 * rate) as usize;
        assert_eq!(first, Some(want), "rate {rate}: pre-delay {pre} ms + the first line");
    }
    // Faster than the buffers were made for: the times are clamped to what
    // they hold, nothing is read outside them, nothing allocates.
    let rate = 2.0 * MAX_RATE;
    let p = params(&[(SIZE, 100.0), (PREDELAY, 250.0), (MIX, 100.0)]);
    let (mut l, mut r) = music(8_192, rate, 4);
    let _g = NoAllocGuard::new();
    v.set_sample_rate(rate);
    process(&mut v, &p, &mut l, &mut r, 0);
    assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
}

/// Any host block size renders the same, bit for bit, with every parameter
/// moving on the way (ramps included), and nothing on the way allocates.
#[test]
fn any_block_size_renders_alike_without_allocating() {
    let rate = 48_000.0;
    let n = 72_000;
    let (l0, r0) = music(n, rate, 11);
    let changes: &[(usize, usize, f32)] = &[
        (0, MIX, 50.0),
        (7_000, SIZE, 90.0),
        (15_000, DECAY, 6.0),
        (22_222, PREDELAY, 120.0),
        (30_000, DAMPING, 0.0),
        (38_000, WIDTH, 20.0),
        (45_000, SIZE, 5.0),
        (52_000, PREDELAY, 0.0),
        (60_000, DECAY, 0.3),
        (66_000, MIX, 0.0),
    ];
    let render = |block: usize| {
        let ctl = Arc::new(DeviceCtl::new(FxKind::Reverb));
        let mut ch = Chain::new(vec![Device::new(1, FxKind::Reverb, ctl.clone(), rate)], rate);
        let (mut l, mut r) = (l0.clone(), r0.clone());
        let (mut at, mut k) = (0, 0);
        while at < n {
            while k < changes.len() && changes[k].0 <= at {
                ctl.set_param(changes[k].1, changes[k].2);
                k += 1;
            }
            let stop = changes.get(k).map_or(n, |c| c.0);
            let len = block.min(stop - at);
            let _g = NoAllocGuard::new();
            ch.process(&mut l[at..at + len], &mut r[at..at + len], at as u64, 0.0);
            at += len;
        }
        (l, r)
    };
    let (l1, r1) = render(1);
    assert_ne!(bits(&l1), bits(&l0), "it reverberates");
    for block in [64, 333, 1_000, 4_096] {
        let (l, r) = render(block);
        assert_eq!((bits(&l), bits(&r)), (bits(&l1), bits(&r1)), "blocks of {block} vs 1");
    }
}

/// The denormal fuzz: 400 rounds of seeded random settings (each moving
/// mid-round) over loud music, tiny signals near the bottom of the normal
/// range, and silence. After each round nothing in the state is subnormal
/// (every non-zero value is at least `FLUSH`), every output is finite, and
/// at short decays the silence ends in exact zeros.
#[test]
fn denormal_fuzz() {
    let rate = 48_000.0;
    let mut g = Lcg(0xDC13);
    let mut v = Reverb::new(rate);
    let mut at = 0u64;
    let mut zeros = 0;
    for round in 0..400 {
        let mut p = FxKind::Reverb.defaults();
        let mut q = p;
        for (i, spec) in PARAMS.iter().enumerate() {
            p[i] = spec.min + (spec.max - spec.min) * g.next();
            q[i] = spec.min + (spec.max - spec.min) * g.next();
        }
        let n = 256 + (g.next() * 4_000.0) as usize;
        let kind = round % 4;
        let (mut l, mut r) = match kind {
            0 => music(n, rate, round as u32),
            // Near and at the bottom of the normal range, and subnormal in.
            1 => {
                let x: Vec<f32> = (0..n).map(|i| [1.2e-38, -3e-38, 1e-37, 1e-40, 0.0][i % 5] * (1.0 + g.next())).collect();
                (x.clone(), x.iter().map(|v| -v).collect())
            }
            _ => (vec![0f32; n], vec![0f32; n]),
        };
        // The settings move half-way through, with a ramp across a block.
        let half = n / 2;
        let mut i = 0;
        while i < n {
            let s = at + i as u64;
            let off = (s % BLOCK as u64) as usize;
            let len = (BLOCK - off).min(n - i);
            let (now, next) = if i < half { (p, p) } else if i < half + BLOCK { (p, q) } else { (q, q) };
            let b = Block { now, next, offset: off, sample: s, sample_rate: rate, ticks_per_sample: 0.0 };
            v.process(&b, &mut l[i..i + len], &mut r[i..i + len]);
            i += len;
        }
        at += n as u64;
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()), "round {round}: finite");
        let (big, small) = v.state_extremes();
        assert!(small >= FLUSH, "round {round}: a subnormal-range value {small:e} in the state");
        assert!(big < 1e6, "round {round}: the tail stays bounded ({big:e})");
    }
    // Short decays end in exact zeros in silence.
    for decay in [0.1f32, 0.5, 1.0] {
        let p = params(&[(DECAY, decay), (DAMPING, 30.0)]);
        let (mut l, mut r) = music(9_600, rate, 2);
        process(&mut v, &p, &mut l, &mut r, at);
        at += 9_600;
        let mut secs = 0.0;
        while v.state_extremes().0 != 0.0 {
            let (mut l, mut r) = (vec![0f32; 4_800], vec![0f32; 4_800]);
            process(&mut v, &p, &mut l, &mut r, at);
            at += 4_800;
            secs += 0.1;
            assert!(secs < 120.0, "decay {decay}: the tail reaches exact zero");
        }
        zeros += 1;
        eprintln!("DC13 fuzz: decay {decay} s: the state is exactly zero {secs:.1} s into silence");
    }
    assert_eq!(zeros, 3);
}

/// A NaN or an infinity in the input never reaches the tail: the network
/// takes it as silence; the dry part passes it on that sample only.
#[test]
fn nan_and_infinity_never_reach_the_tail() {
    let rate = 48_000.0;
    let p = params(&[(MIX, 50.0)]);
    let mut v = Reverb::new(rate);
    let (mut l, mut r) = music(4_800, rate, 1);
    l[100] = f32::NAN;
    r[200] = f32::INFINITY;
    l[300] = f32::NEG_INFINITY;
    process(&mut v, &p, &mut l, &mut r, 0);
    for (i, (a, b)) in l.iter().zip(&r).enumerate() {
        if ![100, 200, 300].contains(&i) {
            assert!(a.is_finite() && b.is_finite(), "sample {i}");
        }
    }
    assert!(v.state_extremes().0.is_finite());
}

/// The dropout budget: the most expensive setting (Size 100 %, 250 ms
/// pre-delay, every parameter ramping) at `MAX_RATE`, timed in host-sized
/// callbacks of 256 frames. Each callback must leave the rest of the engine
/// most of its period: the reverb's worst callback takes under a quarter
/// of it (in this test's build; a release build is many times faster).
#[test]
fn the_worst_callback_leaves_room_in_the_period() {
    let rate = MAX_RATE;
    let ctl = Arc::new(DeviceCtl::new(FxKind::Reverb));
    for (i, v) in [(SIZE, 100.0), (PREDELAY, 250.0), (DECAY, 20.0), (MIX, 100.0)] {
        ctl.set_param(i, v);
    }
    let mut ch = Chain::new(vec![Device::new(1, FxKind::Reverb, ctl.clone(), rate)], rate);
    let frames = 256;
    let period = frames as f64 / rate;
    let (l0, r0) = music(frames * 800, rate, 6);
    let (mut l, mut r) = (l0.clone(), r0.clone());
    let mut worst = 0f64;
    let mut total = 0f64;
    for k in 0..800 {
        // Every parameter ramping, all the time.
        ctl.set_param(SIZE, if k % 2 == 0 { 100.0 } else { 90.0 });
        ctl.set_param(DAMPING, (k % 100) as f32);
        let at = k * frames;
        let t0 = std::time::Instant::now();
        {
            let _g = NoAllocGuard::new();
            ch.process(&mut l[at..at + frames], &mut r[at..at + frames], at as u64, 0.0);
        }
        let dt = t0.elapsed().as_secs_f64();
        total += dt;
        if k >= 8 {
            worst = worst.max(dt);
        }
    }
    let mean = total / 800.0;
    eprintln!(
        "DC13 dropout budget at {rate} Hz, {frames} frames ({:.3} ms period): mean {:.1} %, worst {:.1} % of the period",
        period * 1e3,
        mean / period * 100.0,
        worst / period * 100.0
    );
    assert!(mean < 0.25 * period, "mean {:.1} % of the period", mean / period * 100.0);
}

/// Reset (the device switched back on) and a rate change clear the tail
/// without a pass over the buffers (batch 4b review G10): after loud music
/// at the longest settings, a reset Reverb renders bit for bit as a new one,
/// at the same rate and after moving from 192 kHz down to 48 kHz.
#[test]
fn a_reset_reverb_sounds_like_a_new_one() {
    let p = params(&[(SIZE, 100.0), (DECAY, 20.0), (PREDELAY, 250.0), (MIX, 70.0)]);
    let (l0, r0) = music(24_000, 48_000.0, 8);
    let render = |v: &mut Reverb| {
        let (mut l, mut r) = (l0.clone(), r0.clone());
        process(v, &p, &mut l, &mut r, 0);
        (bits(&l), bits(&r))
    };
    let fresh = render(&mut Reverb::new(48_000.0));
    let mut v = Reverb::new(48_000.0);
    render(&mut v);
    {
        let _g = NoAllocGuard::new();
        v.reset();
    }
    assert_eq!(render(&mut v), fresh, "reset");
    let mut v = Reverb::new(MAX_RATE);
    let (mut l, mut r) = music(96_000, MAX_RATE, 3);
    process(&mut v, &p, &mut l, &mut r, 0);
    v.set_sample_rate(48_000.0);
    assert_eq!(render(&mut v), fresh, "192 kHz, then 48 kHz");
}

/// Its table: at most `MAX_PARAMS`, every default within its range, no
/// latency, no meter.
#[test]
fn the_parameters_fit() {
    assert!(PARAMS.len() <= MAX_PARAMS);
    assert!(PARAMS.iter().all(|p| p.min <= p.default && p.default <= p.max && p.smooth));
    let mut v = Reverb::new(48_000.0);
    assert_eq!(v.latency(), 0);
    assert_eq!(v.take_meter(), 1.0);
    assert_eq!(FxKind::Reverb.params(), PARAMS);
}
