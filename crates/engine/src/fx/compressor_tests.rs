//! The Compressor (DC10), measured: 1:1 is a null, the static curve is the
//! formula within 0.1 dB, the attack and release time constants are what
//! they say, the RMS detector reads a sine 3 dB under its peak, any block
//! size renders alike, and nothing allocates or goes subnormal.

use super::*;
use crate::alloc_check::NoAllocGuard;
use crate::fx::{Chain, Device, DeviceCtl, FxKind, MAX_PARAMS};
use std::sync::Arc;

const RATE: f64 = 48_000.0;

/// The defaults with some parameters set.
fn params(set: &[(usize, f32)]) -> [f32; MAX_PARAMS] {
    let mut p = FxKind::Compressor.defaults();
    for &(i, v) in set {
        p[i] = v;
    }
    p
}

/// Runs the compressor on its own with fixed parameters, in control blocks
/// from sample `start`.
fn process(c: &mut Compressor, p: &[f32; MAX_PARAMS], l: &mut [f32], r: &mut [f32], start: u64) {
    let mut at = 0;
    while at < l.len() {
        let s = start + at as u64;
        let off = (s % BLOCK as u64) as usize;
        let n = (BLOCK - off).min(l.len() - at);
        let b = Block { now: *p, next: *p, offset: off, sample: s, sample_rate: c.rate, ticks_per_sample: 0.0 };
        c.process(&b, &mut l[at..at + n], &mut r[at..at + n]);
        at += n;
    }
}

/// A deterministic test signal: a decaying chord of sines with noise
/// bursts, up to about ±1.5 (past full scale, as a hot mix can be).
fn music(n: usize, seed: u32) -> (Vec<f32>, Vec<f32>) {
    let mut x = seed;
    let mut noise = move || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    };
    let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
    for i in 0..n {
        let t = i as f64 / RATE;
        let beat = (t * 4.0).fract();
        let env = chip::math::exp(-beat * 6.0) as f32;
        let tone = (chip::math::sin(t * 2.0 * chip::math::PI * 110.0) + 0.6 * chip::math::sin(t * 2.0 * chip::math::PI * 277.0)) as f32;
        let burst = if beat < 0.05 { noise() } else { 0.0 };
        l[i] = env * (0.9 * tone + burst);
        r[i] = env * (0.7 * tone - 0.5 * burst);
    }
    (l, r)
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

fn db(x: f64) -> f64 {
    20.0 * x.abs().log10()
}

/// The reference curve, in f64 with the platform's log10 (independent of
/// the device's own arithmetic).
fn reference(x: f64, t: f64, ratio: Option<f64>, k: f64) -> f64 {
    let r = ratio.map_or(0.0, |q| 1.0 / q);
    let d = x - t;
    if d <= -k {
        0.0
    } else if d < k {
        (r - 1.0) * (d + k) * (d + k) / (4.0 * k)
    } else {
        (r - 1.0) * d
    }
}

/// At 1:1 the output is the input, bit for bit, whatever the other
/// settings: every threshold, knee, time, both detectors, Auto, any Mix.
#[test]
fn ratio_one_to_one_is_a_null() {
    let (l0, r0) = music(48_000, 7);
    let mut runs = 0;
    for &t in &[-60.0, -30.0, -6.0, 0.0] {
        for &k in &[0.0, 6.0, 12.0] {
            for &(att, rel) in &[(0.1, 10.0), (10.0, 100.0), (100.0, 2000.0)] {
                for det in [0.0, 1.0] {
                    for auto in [0.0, 1.0] {
                        for mix in [100.0, 37.0] {
                            let p = params(&[(THRESHOLD, t), (RATIO, 1.0), (KNEE, k), (ATTACK, att), (RELEASE, rel), (DETECTION, det), (AUTO, auto), (MIX, mix)]);
                            let mut c = Compressor::new(RATE);
                            let (mut l, mut r) = (l0.clone(), r0.clone());
                            process(&mut c, &p, &mut l, &mut r, 0);
                            assert_eq!((bits(&l), bits(&r)), (bits(&l0), bits(&r0)), "1:1 at T {t}, knee {k}, det {det}, auto {auto}, mix {mix}");
                            assert_eq!(c.take_meter(), 1.0);
                            runs += 1;
                        }
                    }
                }
            }
        }
    }
    // And through a chain, the way a track runs it.
    let ctl = Arc::new(DeviceCtl::with(true, params(&[(RATIO, 1.0), (THRESHOLD, -40.0)])));
    let mut ch = Chain::new(vec![Device::new(1, FxKind::Compressor, ctl, RATE)], RATE);
    let (mut l, mut r) = (l0.clone(), r0.clone());
    ch.process(&mut l, &mut r, 0, 0.0);
    assert_eq!((bits(&l), bits(&r)), (bits(&l0), bits(&r0)), "1:1 in a chain");
    eprintln!("DC10 null at 1:1: {runs} settings, bit for bit");
}

/// Mix 0 % is the dry signal bit for bit, even while compressing hard.
#[test]
fn mix_zero_is_the_dry_signal() {
    let (l0, r0) = music(24_000, 3);
    let p = params(&[(THRESHOLD, -40.0), (INFINITE, 1.0), (MAKEUP, 12.0), (MIX, 0.0)]);
    let mut c = Compressor::new(RATE);
    let (mut l, mut r) = (l0.clone(), r0.clone());
    process(&mut c, &p, &mut l, &mut r, 0);
    assert_eq!((bits(&l), bits(&r)), (bits(&l0), bits(&r0)));
    assert!(c.reduction_db() < -1.0, "the detector still runs (the meter shows it)");
}

/// The static curve: a steady level (a DC level, so the detector reads it
/// exactly) gives the formula's gain within 0.1 dB, for thresholds, ratios
/// (∞ too), knees and both detectors, from −70 to +6 dBFS in 1 dB steps.
#[test]
fn the_static_curve_matches_the_formula() {
    let mut worst = 0f64;
    let mut points = 0;
    for &t in &[-60.0f32, -40.0, -20.0, -6.0, 0.0] {
        for &ratio in &[Some(1.5f32), Some(2.0), Some(4.0), Some(20.0), None] {
            for &k in &[0.0f32, 3.0, 6.0, 12.0] {
                for det in [0.0f32, 1.0] {
                    let inf = if ratio.is_none() { 1.0 } else { 0.0 };
                    let p = params(&[(THRESHOLD, t), (RATIO, ratio.unwrap_or(4.0)), (INFINITE, inf), (KNEE, k), (ATTACK, 0.1), (RELEASE, 10.0), (DETECTION, det)]);
                    let mut c = Compressor::new(RATE);
                    for step in 0..=76 {
                        let x_db = -70.0 + step as f64;
                        let a = 10f64.powf(x_db / 20.0) as f32;
                        // 0.1 s: ten time constants of the release and of
                        // the RMS average, for a 1 dB step.
                        let (mut l, mut r) = (vec![a; 4_800], vec![-a; 4_800]);
                        process(&mut c, &p, &mut l, &mut r, step * 4_800);
                        let got = db(l[4_799] as f64 / a as f64);
                        let want = reference(x_db, t as f64, ratio.map(|q| q as f64), k as f64);
                        let err = (got - want).abs();
                        assert!(err <= 0.1, "T {t} ratio {ratio:?} knee {k} det {det} at {x_db} dB: {got:.4} dB, formula {want:.4} dB");
                        assert_eq!(l[4_799].to_bits(), (-r[4_799]).to_bits(), "one gain on both sides");
                        worst = worst.max(err);
                        points += 1;
                    }
                }
            }
        }
    }
    eprintln!("DC10 static curve: {points} points, largest difference from the formula {worst:.2e} dB");
    assert!(worst < 0.01, "in fact well inside the 0.1 dB: {worst}");
}

/// Makeup adds its dB; Auto gives back half of what the curve takes at
/// 0 dBFS (d-2026-12-10-29), capped at 24 dB.
#[test]
fn makeup_and_auto_makeup() {
    let settle = |p: &[f32; MAX_PARAMS], a: f32| {
        let mut c = Compressor::new(RATE);
        let (mut l, mut r) = (vec![a; 24_000], vec![a; 24_000]);
        process(&mut c, p, &mut l, &mut r, 0);
        db(l[23_999] as f64 / a as f64)
    };
    // −20 dB, 4:1, hard knee: 0 dBFS loses 15 dB; Auto gives back 7.5.
    let auto = params(&[(THRESHOLD, -20.0), (RATIO, 4.0), (KNEE, 0.0), (AUTO, 1.0)]);
    assert!((settle(&auto, 1.0) - -7.5).abs() < 0.01, "0 dBFS in, −7.5 dBFS out: {}", settle(&auto, 1.0));
    assert!((settle(&auto, 0.01) - 7.5).abs() < 0.01, "−40 dBFS (below) gains 7.5 dB");
    // Makeup 6 dB on top of the curve.
    let man = params(&[(THRESHOLD, -20.0), (RATIO, 4.0), (KNEE, 0.0), (MAKEUP, 6.0)]);
    assert!((settle(&man, 1.0) - (-15.0 + 6.0)).abs() < 0.01);
    // ∞ at −60 dB loses 60 dB at 0 dBFS; half is 30: Auto stops at Makeup's 24.
    let big = params(&[(THRESHOLD, -60.0), (INFINITE, 1.0), (KNEE, 0.0), (AUTO, 1.0)]);
    assert!((settle(&big, 0.0001) - 24.0).abs() < 0.01, "−80 dBFS below the threshold: +24 dB");
}

/// Attack and release are time constants: after a step in level, the gain
/// reduction covers 63.2 % (1 − 1/e) of its change in the set time, within
/// one sample; measured on the output, at 48 and 96 kHz.
#[test]
fn attack_and_release_time_constants_are_measured() {
    for rate in [48_000.0, 96_000.0] {
        for &(att, rel) in &[(0.1f32, 10.0f32), (1.0, 50.0), (10.0, 100.0), (30.0, 500.0), (100.0, 2000.0)] {
            let p = params(&[(THRESHOLD, -20.0), (RATIO, 4.0), (KNEE, 0.0), (ATTACK, att), (RELEASE, rel)]);
            let mut c = Compressor::new(rate);
            let (lo, hi) = (0.01f32, 10f32.powf(-10.0 / 20.0)); // −40 and −10 dBFS
            let full = -7.5; // (1/4 − 1)·(−10 − −20)
            let settle = (rate * 10.0) as usize;
            let (mut l, mut r) = (vec![lo; settle], vec![lo; settle]);
            process(&mut c, &p, &mut l, &mut r, 0);
            assert_eq!(l[settle - 1], lo, "below the threshold: no reduction");
            // Attack: the level steps up.
            let n = (rate * (att as f64 * 0.001 * 20.0 + 0.01)) as usize; // 20 time constants: within 2e-9 of the end
            let (mut l, mut r) = (vec![hi; n], vec![hi; n]);
            process(&mut c, &p, &mut l, &mut r, settle as u64);
            let gr: Vec<f64> = l.iter().map(|&v| db(v as f64 / hi as f64)).collect();
            let t_att = crossing(&gr, full * (1.0 - (-1f64).exp()), rate);
            assert!((gr[n - 1] - full).abs() < 0.01, "settles at {full}: {}", gr[n - 1]);
            // Release: the level steps back down.
            let m = (rate * (rel as f64 * 0.001 * 8.0)) as usize;
            let (mut l, mut r) = (vec![lo; m], vec![lo; m]);
            process(&mut c, &p, &mut l, &mut r, (settle + n) as u64);
            let gr: Vec<f64> = l.iter().map(|&v| db(v as f64 / lo as f64)).collect();
            let t_rel = crossing(&gr, full * (-1f64).exp(), rate);
            let one = 1000.0 / rate;
            eprintln!("DC10 at {rate} Hz: attack {att} ms measured {t_att:.4} ms; release {rel} ms measured {t_rel:.4} ms");
            assert!((t_att - att as f64).abs() <= one, "attack {att} ms: {t_att} ms");
            assert!((t_rel - rel as f64).abs() <= one, "release {rel} ms: {t_rel} ms");
        }
    }
}

/// When the gain reduction (dB, per output sample) first passes `level`,
/// in ms after the step (the first output sample has had one step of the
/// envelope: time 1/rate), interpolated between samples.
fn crossing(gr: &[f64], level: f64, rate: f64) -> f64 {
    let down = level < gr[0].min(gr[gr.len() - 1]) || gr[0] > gr[gr.len() - 1];
    let past = |v: f64| if down { v <= level } else { v >= level };
    let mut prev = 0.0;
    for (j, &v) in gr.iter().enumerate() {
        if past(v) {
            let frac = (level - prev) / (v - prev);
            return (j as f64 + frac) * 1000.0 / rate;
        }
        prev = v;
    }
    panic!("never reached {level} dB");
}

/// RMS reads a sine 3.01 dB under its peak; Peak reads its peak (with a
/// long release the gain holds across the cycle).
#[test]
fn the_rms_detector_reads_a_sine_three_db_under_its_peak() {
    let n = 48_000;
    let a = 0.5f32; // −6.02 dBFS peak
    let sine: Vec<f32> = (0..n).map(|i| a * chip::math::sin(i as f64 * 2.0 * chip::math::PI * 1000.0 / RATE) as f32).collect();
    for (det, level) in [(1.0f32, db(a as f64) - 3.0103), (0.0, db(a as f64))] {
        let p = params(&[(THRESHOLD, -30.0), (RATIO, 4.0), (KNEE, 0.0), (ATTACK, 0.1), (RELEASE, 2000.0), (DETECTION, det)]);
        let mut c = Compressor::new(RATE);
        let (mut l, mut r) = (sine.clone(), sine.clone());
        process(&mut c, &p, &mut l, &mut r, 0);
        let want = reference(level, -30.0, Some(4.0), 0.0);
        let got = c.reduction_db() as f64;
        eprintln!("DC10 1 kHz sine at {:.2} dBFS peak, detection {det}: reduction {got:.3} dB (curve at {level:.2} dB: {want:.3})", db(a as f64));
        assert!((got - want).abs() < 0.1, "detection {det}: {got} vs {want}");
    }
}

/// Any host block size renders the same, bit for bit, with parameters
/// changing on the way (at the same samples in every run), and nothing on
/// the way allocates.
#[test]
fn any_block_size_renders_alike_without_allocating() {
    let n = 96_000;
    let (l0, r0) = music(n, 11);
    // Parameter changes at fixed samples: (sample, index, value).
    let changes: &[(usize, usize, f32)] = &[
        (0, THRESHOLD, -30.0),
        (9_000, RATIO, 8.0),
        (20_000, DETECTION, 1.0),
        (31_111, INFINITE, 1.0),
        (40_000, AUTO, 1.0),
        (52_345, ATTACK, 0.5),
        (60_000, RELEASE, 1500.0),
        (70_000, KNEE, 0.0),
        (75_000, MIX, 40.0),
        (80_000, AUTO, 0.0),
        (80_000, MAKEUP, 9.0),
        (88_000, THRESHOLD, -10.0),
    ];
    let render = |block: usize| {
        let ctl = Arc::new(DeviceCtl::new(FxKind::Compressor));
        let mut ch = Chain::new(vec![Device::new(1, FxKind::Compressor, ctl.clone(), RATE)], RATE);
        let (mut l, mut r) = (l0.clone(), r0.clone());
        let mut at = 0;
        let mut k = 0;
        while at < n {
            while k < changes.len() && changes[k].0 <= at {
                ctl.set_param(changes[k].1, changes[k].2);
                k += 1;
            }
            let stop = changes.get(k).map_or(n, |c| c.0);
            let len = block.min(stop - at);
            let _g = NoAllocGuard::new();
            ch.process(&mut l[at..at + len], &mut r[at..at + len], at as u64, 0.0);
            let _ = ctl.take_meter();
            at += len;
        }
        (l, r)
    };
    let (l1, r1) = render(1);
    assert_ne!(bits(&l1), bits(&l0), "it compresses");
    for block in [64, 333, 1_000, 4_096] {
        let (l, r) = render(block);
        assert_eq!((bits(&l), bits(&r)), (bits(&l1), bits(&r1)), "blocks of {block} vs 1");
    }
    // A rate change on the audio thread recomputes and allocates nothing.
    let mut c = Compressor::new(RATE);
    let _g = NoAllocGuard::new();
    c.set_sample_rate(192_000.0);
    assert_eq!(c.sample_rate(), 192_000.0);
}

/// The envelopes never hold a subnormal: loud music, then a long silence
/// and then a tiny signal; both states reach exactly 0 and no output sample
/// is subnormal.
#[test]
fn no_subnormals() {
    let p = params(&[(THRESHOLD, -60.0), (RATIO, 20.0), (RELEASE, 10.0), (ATTACK, 0.1)]);
    for det in [0.0, 1.0] {
        let p = {
            let mut q = p;
            q[DETECTION] = det;
            q
        };
        let mut c = Compressor::new(RATE);
        let (mut l, mut r) = music(24_000, 5);
        process(&mut c, &p, &mut l, &mut r, 0);
        assert!(c.take_meter() < 0.3, "it compressed");
        let mut at = 24_000u64;
        let mut zero_at = None;
        for k in 0..200 {
            let (mut l, mut r) = (vec![0f32; 4_800], vec![0f32; 4_800]);
            process(&mut c, &p, &mut l, &mut r, at);
            at += 4_800;
            assert!(c.gr == 0.0 || c.gr.abs() >= 1e-30, "gr {:e}", c.gr);
            assert!(c.ms == 0.0 || c.ms >= 1e-30, "ms {:e}", c.ms);
            if c.gr == 0.0 && c.ms == 0.0 && zero_at.is_none() {
                zero_at = Some(k);
            }
        }
        assert!(zero_at.is_some(), "the states reach exactly 0 in silence");
        // A signal near the bottom of the normal range.
        let (mut l, mut r) = (vec![1e-37f32; 4_800], vec![-1e-37f32; 4_800]);
        process(&mut c, &p, &mut l, &mut r, at);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_normal()));
        assert!(c.ms == 0.0 || c.ms >= 1e-30);
        eprintln!("DC10 subnormals, detection {det}: states exactly 0 after {:.1} s of silence", (zero_at.unwrap() + 1) as f64 * 0.1);
    }
}

/// The meter: the deepest reduction since it was taken, linear, then 1.
#[test]
fn the_meter_shows_the_reduction() {
    let p = params(&[(THRESHOLD, -20.0), (RATIO, 4.0), (KNEE, 0.0), (ATTACK, 0.1)]);
    let mut c = Compressor::new(RATE);
    let (mut l, mut r) = (vec![1f32; 4_800], vec![1f32; 4_800]);
    process(&mut c, &p, &mut l, &mut r, 0);
    let m = c.take_meter() as f64;
    assert!((db(m) - -15.0).abs() < 0.01, "{}", db(m));
    assert_eq!(c.take_meter(), 1.0, "taken: back to 1");
}

/// Our log2 and exp2 against the platform's, in dB terms: far inside what
/// a level or a gain needs (0.001 dB), and exp2(0) is exactly 1.
#[test]
fn log2_and_exp2_are_accurate() {
    let mut worst_log = 0f64;
    let mut x = 1e-30f64;
    while x < 1e6 {
        let got = log2(x as f32) as f64;
        let want = (x as f32 as f64).log2();
        worst_log = worst_log.max((got - want).abs() * 6.0206);
        x *= 1.003_7;
    }
    let mut worst_exp = 0f64;
    let mut y = -100.0f64;
    while y < 100.0 {
        let got = exp2(y as f32) as f64;
        let want = (y as f32 as f64).exp2();
        worst_exp = worst_exp.max(db(got / want).abs());
        y += 0.001_37;
    }
    assert_eq!(exp2(0.0), 1.0);
    assert_eq!(exp2(-0.0), 1.0);
    eprintln!("DC10 log2 worst {worst_log:.2e} dB, exp2 worst {worst_exp:.2e} dB");
    assert!(worst_log < 1e-3 && worst_exp < 1e-3);
}

/// Its parameters fit the device model and are within their ranges.
#[test]
fn the_parameters_fit() {
    assert_eq!(PARAMS.len(), 10);
    assert!(PARAMS.len() <= MAX_PARAMS);
    for p in PARAMS {
        assert!(p.min <= p.default && p.default <= p.max, "{}", p.name);
    }
    assert_eq!(Compressor::new(RATE).latency(), 0);
}
