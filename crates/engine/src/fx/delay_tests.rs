//! The Delay (DC12), measured: synced echoes land on the song's beats
//! across tempo changes (±1 sample; in fact within 1e-3), a free time is
//! exact, Mix 0 % is the input bit for bit, the cuts are −3 dB at their
//! frequencies, ping-pong alternates, the feedback never runs away, any
//! block size renders alike, and nothing allocates or goes subnormal.

use super::*;
use crate::alloc_check::NoAllocGuard;
use crate::fx::{Chain, Device, DeviceCtl, FxKind, BLOCK, MAX_PARAMS};
use std::sync::Arc;

const RATE: f64 = 48_000.0;

/// The defaults with some parameters set.
fn params(set: &[(usize, f32)]) -> [f32; MAX_PARAMS] {
    let mut p = FxKind::Delay.defaults();
    for &(i, v) in set {
        p[i] = v;
    }
    p
}

/// Ticks per sample at `bpm`.
fn tps(bpm: f64) -> f64 {
    bpm / 60.0 * PPQ / RATE
}

/// Runs the delay on its own with fixed parameters and tempo, in control
/// blocks from sample `start`.
fn process(d: &mut Delay, p: &[f32; MAX_PARAMS], l: &mut [f32], r: &mut [f32], start: u64, tps: f64) {
    let mut at = 0;
    while at < l.len() {
        let s = start + at as u64;
        let off = (s % BLOCK as u64) as usize;
        let n = (BLOCK - off).min(l.len() - at);
        let b = Block { now: *p, next: *p, offset: off, sample: s, sample_rate: d.0.rate, ticks_per_sample: tps };
        d.process(&b, &mut l[at..at + n], &mut r[at..at + n]);
        at += n;
    }
}

/// A chain with one Delay set to `set`, and its control.
fn chain(set: &[(usize, f32)]) -> (Chain, Arc<DeviceCtl>) {
    let ctl = Arc::new(DeviceCtl::with(true, params(set)));
    (Chain::new(vec![Device::new(1, FxKind::Delay, ctl.clone(), RATE)], RATE), ctl)
}

/// A tempo map in samples: cells (first sample, its tick, ticks per sample).
struct Map(Vec<(u64, f64, f64)>);

impl Map {
    /// From (first sample, BPM) pairs; the first at 0.
    fn new(cells: &[(u64, f64)]) -> Self {
        let mut v: Vec<(u64, f64, f64)> = Vec::new();
        for &(at, bpm) in cells {
            let tick = v.last().map_or(0.0, |&(a, t, k)| t + (at - a) as f64 * k);
            v.push((at, tick, tps(bpm)));
        }
        Self(v)
    }
    fn cell_at(&self, s: u64) -> (u64, f64, f64) {
        *self.0.iter().rev().find(|c| c.0 <= s).unwrap()
    }
    /// The (fractional) sample where the song reaches `tick`.
    fn sample_at(&self, tick: f64) -> f64 {
        let &(a, t, k) = self.0.iter().rev().find(|c| c.1 <= tick).unwrap();
        a as f64 + (tick - t) / k
    }
    /// Where the host's calls end: every `buf` samples and at each cell.
    fn calls(&self, n: u64, buf: u64) -> Vec<(u64, u64, f64)> {
        let mut out = Vec::new();
        let mut at = 0;
        while at < n {
            let (_, _, k) = self.cell_at(at);
            let next_cell = self.0.iter().map(|c| c.0).find(|&c| c > at).unwrap_or(n);
            let end = (at + buf).min(next_cell).min(n);
            out.push((at, end, k));
            at = end;
        }
        out
    }
}

/// Renders `l`/`r` through `ch` as the engine does: one `Chain::process`
/// per host call, each with the tempo of its cell, under the allocation
/// guard.
fn render(ch: &mut Chain, map: &Map, l: &mut [f32], r: &mut [f32], buf: u64) {
    for (a, e, k) in map.calls(l.len() as u64, buf) {
        let (a, e) = (a as usize, e as usize);
        let _g = NoAllocGuard::new();
        ch.process(&mut l[a..e], &mut r[a..e], a as u64, k);
    }
}

/// Where `x` crosses `level` near sample `near` (linear between samples).
fn crossing(x: &[f32], near: f64, level: f32) -> Option<f64> {
    let c = near.round() as i64;
    for q in (c - 8).max(0)..(c + 8).min(x.len() as i64 - 1) {
        let (a, b) = (x[q as usize], x[q as usize + 1]);
        if (a - level) * (b - level) <= 0.0 && a != b {
            return Some(q as f64 + ((level - a) / (b - a)) as f64);
        }
    }
    None
}

/// The ticket's acceptance: an echo lands on the song's beat, ±1 sample,
/// with the tempo changing (six tempos from 40 to 151.7 BPM, changes off
/// the beat, echoes that straddle a change), for straight, dotted and
/// triplet times. The hits are ramps whose middle is exactly on a beat
/// (a beat falls between samples), so the echo's middle can be measured
/// exactly: linear interpolation keeps a straight line straight.
#[test]
fn echoes_land_on_the_beat_across_tempo_changes() {
    let map = Map::new(&[(0, 120.0), (100_000, 90.0), (237_123, 151.7), (380_000, 77.0), (520_000, 133.0), (700_001, 40.0)]);
    let n = 1_000_000u64;
    let changes: Vec<u64> = map.0.iter().skip(1).map(|c| c.0).collect();
    // A ramp 8 samples wide; each hit flips the level (up, down, up …).
    const W: f64 = 8.0;
    let mut worst = 0f64;
    let mut straddling = 0;
    let mut checked = 0;
    for (beats, feel) in [(1.0f32, 0.0f32), (0.25, 0.0), (2.0, 1.0), (1.0, 2.0), (4.0, 0.0), (1.75, 0.0)] {
        let d_ticks = beats as f64 * FEELS[feel as usize] * PPQ;
        let mut hits = Vec::new();
        let mut k = 0;
        loop {
            let b = map.sample_at(k as f64 * PPQ);
            if b + W >= n as f64 {
                break;
            }
            hits.push((k as f64 * PPQ, b));
            k += 1;
        }
        let x: Vec<f32> = (0..n)
            .map(|j| {
                hits.iter().enumerate().fold(0f64, |v, (k, &(_, b))| {
                    let ramp = ((j as f64 - b) / W + 0.5).clamp(0.0, 1.0);
                    if k % 2 == 0 { v + ramp } else { v - ramp }
                }) as f32
            })
            .collect();
        let (mut l, mut r) = (x.clone(), x);
        let (mut ch, _) = chain(&[(SYNC, 1.0), (BEATS, beats), (FEEL, feel), (FEEDBACK, 0.0), (MIX, 100.0)]);
        render(&mut ch, &map, &mut l, &mut r, 512);
        for &(tick, b) in &hits {
            let beat = map.sample_at(tick + d_ticks);
            // Past the end, or longer than the longest echo (held at 5 s).
            if beat + W >= n as f64 || beat - b > MAX_SECONDS * RATE - 2.0 {
                continue;
            }
            let c = crossing(&l, beat, 0.5).unwrap_or_else(|| panic!("an echo near {beat:.1} (beats {beats}, feel {feel})"));
            assert_eq!(crossing(&r, beat, 0.5).map(f64::to_bits), Some(c.to_bits()), "both sides alike");
            worst = worst.max((c - beat).abs());
            if changes.iter().any(|&x| (x as f64) > b && (x as f64) < c) {
                straddling += 1;
            }
            checked += 1;
        }
    }
    eprintln!("DC12 sync: {checked} echoes ({straddling} across a tempo change): worst {worst:.2e} samples from the beat");
    assert!(straddling >= 20, "the test crosses tempo changes ({straddling})");
    assert!(worst <= 1.0, "an echo {worst} samples off the beat");
    assert!(worst < 1e-3, "in fact on it: {worst}");
}

/// A free time is exact: 250 ms at 48 kHz is 12,000 samples, and with the
/// cuts open the echo is the input, scaled by the feedback each repeat.
#[test]
fn a_free_time_is_exact() {
    let p = params(&[(SYNC, 0.0), (TIME, 250.0), (FEEDBACK, 100.0), (MIX, 100.0)]);
    let mut d = Delay::new(RATE);
    let (mut l, mut r) = (vec![0f32; 40_000], vec![0f32; 40_000]);
    l[100] = 0.5;
    r[100] = -0.25;
    process(&mut d, &p, &mut l, &mut r, 0, tps(120.0));
    let nz: Vec<(usize, f32)> = l.iter().copied().enumerate().filter(|(_, v)| *v != 0.0).collect();
    // 100 % as the device scales it.
    let g = 100.0f32 * (FEEDBACK_MAX / 100.0);
    assert_eq!(nz, vec![(12_100, 0.5), (24_100, g * 0.5), (36_100, g * (g * 0.5))]);
    assert_eq!(r[12_100], -0.25);
    assert_eq!(r.iter().filter(|v| **v != 0.0).count(), 3);
}

/// Mix 0 % gives the input back bit for bit (negative zero too), while the
/// line still runs: raising Mix later brings in the echo.
#[test]
fn mix_zero_is_the_input_bit_for_bit() {
    let (mut ch, ctl) = chain(&[(SYNC, 0.0), (TIME, 100.0), (MIX, 0.0), (LOW_CUT, 300.0), (HIGH_CUT, 5_000.0), (PING_PONG, 1.0)]);
    let n = 24_000;
    let mut x: Vec<f32> = (0..n).map(|i| (chip::math::sin(i as f64 * 0.031) * 0.8) as f32).collect();
    x[7] = -0.0;
    let (mut l, mut r) = (x.clone(), x.iter().map(|v| 0.5 * v).collect::<Vec<_>>());
    let r0 = r.clone();
    ch.process(&mut l, &mut r, 0, 0.0);
    assert!(l.iter().zip(&x).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(r.iter().zip(&r0).all(|(a, b)| a.to_bits() == b.to_bits()));
    ctl.set_param(MIX, 100.0);
    let (mut l, mut r) = (vec![0f32; 4_800], vec![0f32; 4_800]);
    ch.process(&mut l, &mut r, n as u64, 0.0);
    assert!(l.iter().skip(480).any(|v| v.abs() > 0.1), "the tail was there");
}

/// Steady-state level (dB) of a sine at `hz` through one echo.
fn echo_db(hz: f64, set: &[(usize, f32)]) -> f64 {
    let mut s = vec![(SYNC, 0.0), (TIME, 10.0), (FEEDBACK, 0.0), (MIX, 100.0)];
    s.extend_from_slice(set);
    let p = params(&s);
    let mut d = Delay::new(RATE);
    let n = 48_000;
    let mut l: Vec<f32> = (0..n).map(|i| chip::math::sin(2.0 * chip::math::PI * hz * i as f64 / RATE) as f32).collect();
    let mut r = l.clone();
    process(&mut d, &p, &mut l, &mut r, 0, 0.0);
    let tail = &l[24_000..];
    let rms = (tail.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / tail.len() as f64).sqrt();
    20.0 * (rms * 2f64.sqrt()).log10()
}

/// The cuts: −3 dB at their frequency (±0.05 dB), 12 dB per octave beyond,
/// nothing at the other end; open (20 Hz, 20 kHz) they leave the echo whole.
#[test]
fn the_cuts_are_minus_three_db_at_their_frequency() {
    let low = echo_db(1_000.0, &[(LOW_CUT, 1_000.0)]);
    let high = echo_db(1_000.0, &[(HIGH_CUT, 1_000.0)]);
    let low_oct = echo_db(250.0, &[(LOW_CUT, 1_000.0)]);
    let high_oct = echo_db(4_000.0, &[(HIGH_CUT, 1_000.0)]);
    let pass = echo_db(8_000.0, &[(LOW_CUT, 1_000.0)]);
    let open = echo_db(1_000.0, &[]);
    eprintln!("DC12 cuts: low {low:.3} dB, high {high:.3} dB, two octaves past {low_oct:.1} / {high_oct:.1} dB, pass {pass:.3}, open {open:.4}");
    assert!((low + 3.0103).abs() < 0.05 && (high + 3.0103).abs() < 0.05);
    assert!(low_oct < -22.0 && high_oct < -22.0, "about 24 dB two octaves out");
    assert!(pass.abs() < 0.05 && open.abs() < 0.01);
}

/// Ping-pong: the first echo on the left (the input's middle), the next on
/// the right, then left again; with it off each side repeats itself.
#[test]
fn ping_pong_goes_left_right_left() {
    let p = params(&[(SYNC, 0.0), (TIME, 10.0), (FEEDBACK, 100.0), (MIX, 100.0), (PING_PONG, 1.0)]);
    let mut d = Delay::new(RATE);
    let (mut l, mut r) = (vec![0f32; 2_000], vec![0f32; 2_000]);
    l[0] = 1.0;
    r[0] = 0.5;
    process(&mut d, &p, &mut l, &mut r, 0, 0.0);
    let hits = |x: &[f32]| x.iter().copied().enumerate().filter(|(_, v)| *v != 0.0).collect::<Vec<_>>();
    let g = 100.0f32 * (FEEDBACK_MAX / 100.0);
    assert_eq!(hits(&l), vec![(480, 0.75), (1_440, g * (g * 0.75))]);
    assert_eq!(hits(&r), vec![(960, g * 0.75), (1_920, g * (g * (g * 0.75)))], "then right, then left");
}

/// At 100 % feedback with loud noise held for a second, the line stays
/// bounded and then dies away: under −90 dB of its peak within 25 s, and
/// exactly 0 after.
#[test]
fn the_feedback_never_runs_away() {
    let p = params(&[(SYNC, 0.0), (TIME, 10.0), (FEEDBACK, 100.0), (MIX, 100.0)]);
    let mut d = Delay::new(RATE);
    let mut x = 1u32;
    let mut noise = move || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    };
    let (mut l, mut r): (Vec<f32>, Vec<f32>) = (0..48_000).map(|_| (noise(), noise())).unzip();
    process(&mut d, &p, &mut l, &mut r, 0, 0.0);
    let peak = l.iter().chain(&r).fold(0f32, |m, v| m.max(v.abs()));
    assert!(peak.is_finite() && peak < 1.0 / (1.0 - FEEDBACK_MAX), "peak {peak}");
    let mut at = 48_000u64;
    let mut quiet_at = None;
    for sec in 1..=40 {
        let (mut l, mut r) = (vec![0f32; 48_000], vec![0f32; 48_000]);
        process(&mut d, &p, &mut l, &mut r, at, 0.0);
        at += 48_000;
        let pk = l.iter().chain(&r).fold(0f32, |m, v| m.max(v.abs()));
        if pk < peak * 10f32.powf(-90.0 / 20.0) && quiet_at.is_none() {
            quiet_at = Some(sec);
        }
    }
    eprintln!("DC12 feedback 100 %: peak {peak:.2} under noise, −90 dB after {} s of silence", quiet_at.unwrap_or(99));
    assert!(quiet_at.is_some_and(|s| s <= 25));
    assert!(d.0.l.iter().chain(d.0.r.iter()).all(|v| *v == 0.0), "the lines reach exactly 0");
}

/// Any host block size renders the same, bit for bit, with every parameter
/// and the tempo changing on the way (at the same samples in every run),
/// and nothing allocates; a rate change and a reset allocate nothing.
#[test]
fn any_block_size_renders_alike_without_allocating() {
    let n = 96_000usize;
    let (l0, r0): (Vec<f32>, Vec<f32>) = (0..n)
        .map(|i| {
            let t = i as f64 / RATE;
            let env = chip::math::exp(-(t * 4.0).fract() * 8.0);
            ((env * chip::math::sin(t * 2.0 * chip::math::PI * 220.0)) as f32, (env * chip::math::sin(t * 2.0 * chip::math::PI * 331.0)) as f32)
        })
        .unzip();
    // Changes at fixed samples: (sample, index, value); index 99: the tempo.
    let changes: &[(usize, usize, f32)] = &[
        (0, 99, 120.0),
        (5_000, FEEDBACK, 80.0),
        (9_000, BEATS, 0.75),
        (14_000, 99, 97.5),
        (20_000, FEEL, 2.0),
        (26_789, LOW_CUT, 400.0),
        (31_111, HIGH_CUT, 3_000.0),
        (37_000, PING_PONG, 1.0),
        (44_000, 99, 141.0),
        (50_000, SYNC, 0.0),
        (55_555, TIME, 333.0),
        (61_000, MIX, 30.0),
        (66_000, SYNC, 1.0),
        (70_000, FEEL, 1.0),
        (75_000, LOW_CUT, 20.0),
        (80_000, HIGH_CUT, 20_000.0),
        (84_000, 99, 60.0),
        (90_000, BEATS, 4.0),
    ];
    let render = |block: usize| {
        let (mut ch, ctl) = chain(&[]);
        let (mut l, mut r) = (l0.clone(), r0.clone());
        let (mut at, mut k, mut bpm) = (0, 0, 120.0);
        while at < n {
            while k < changes.len() && changes[k].0 <= at {
                match changes[k].1 {
                    99 => bpm = changes[k].2 as f64,
                    i => ctl.set_param(i, changes[k].2),
                }
                k += 1;
            }
            let stop = changes.get(k).map_or(n, |c| c.0);
            let len = block.min(stop - at);
            let _g = NoAllocGuard::new();
            ch.process(&mut l[at..at + len], &mut r[at..at + len], at as u64, tps(bpm));
            at += len;
        }
        (l, r)
    };
    let bits = |x: &[f32]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    let (l1, r1) = render(1);
    assert_ne!(bits(&l1), bits(&l0), "it echoes");
    for block in [64, 333, 1_000, 4_096] {
        let (l, r) = render(block);
        assert!(bits(&l) == bits(&l1) && bits(&r) == bits(&r1), "blocks of {block} vs 1");
    }
    let mut d = Delay::new(RATE);
    let _g = NoAllocGuard::new();
    d.set_sample_rate(192_000.0);
    d.reset();
    assert_eq!(d.sample_rate(), 192_000.0);
    assert_eq!(d.max_delay(), 960_000.0, "5 s at 192 kHz");
}

/// A reset or a rate change silences the tail at once (nothing cleared on
/// the audio thread: the old samples are behind the floor).
#[test]
fn a_reset_silences_the_tail() {
    let p = params(&[(SYNC, 0.0), (TIME, 10.0), (FEEDBACK, 90.0), (MIX, 100.0), (LOW_CUT, 200.0)]);
    for rate_change in [false, true] {
        let mut d = Delay::new(RATE);
        let (mut l, mut r) = (vec![0.5f32; 4_800], vec![0.5f32; 4_800]);
        process(&mut d, &p, &mut l, &mut r, 0, 0.0);
        if rate_change {
            d.set_sample_rate(96_000.0);
        } else {
            d.reset();
        }
        let (mut l, mut r) = (vec![0f32; 4_800], vec![0f32; 4_800]);
        process(&mut d, &p, &mut l, &mut r, 4_800, 0.0);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0), "silence after the reset (rate change {rate_change})");
    }
}

/// Nothing goes subnormal: a long ringing tail through both cuts (short
/// time, full feedback) reaches exactly 0, the line and the filter states
/// never hold a value under 1e-30, and a signal at the bottom of the normal
/// range gives normal output.
#[test]
fn no_subnormals() {
    let p = params(&[(SYNC, 0.0), (TIME, 1.0), (FEEDBACK, 100.0), (MIX, 50.0), (LOW_CUT, 150.0), (HIGH_CUT, 6_000.0)]);
    let mut d = Delay::new(RATE);
    let (mut l, mut r): (Vec<f32>, Vec<f32>) = (0..4_800).map(|i| ((i as f32 * 0.37).sin() * 0.9, (i as f32 * 0.21).cos() * 0.9)).unzip();
    process(&mut d, &p, &mut l, &mut r, 0, 0.0);
    let ok = |x: f32| x == 0.0 || x.abs() >= 1e-30;
    let ok64 = |s: &State| (s.s1 == 0.0 || s.s1.abs() >= 1e-30) && (s.s2 == 0.0 || s.s2.abs() >= 1e-30);
    let mut at = 4_800u64;
    let mut zero_at = None;
    for k in 0..100 {
        let (mut l, mut r) = (vec![0f32; 4_800], vec![0f32; 4_800]);
        process(&mut d, &p, &mut l, &mut r, at, 0.0);
        at += 4_800;
        assert!(l.iter().chain(&r).all(|v| *v == 0.0 || v.is_normal()), "output");
        let w = (at & MASK) as usize;
        assert!(d.0.l[w - 100..w].iter().chain(&d.0.r[w - 100..w]).all(|v| ok(*v)), "the lines");
        assert!(d.0.low_s.iter().chain(&d.0.high_s).all(ok64), "the filter states");
        let all_zero = d.0.l[w - 100..w].iter().chain(&d.0.r[w - 100..w]).all(|v| *v == 0.0)
            && d.0.low_s.iter().chain(&d.0.high_s).all(|s| s.s1 == 0.0 && s.s2 == 0.0);
        if all_zero && zero_at.is_none() {
            zero_at = Some(k);
        }
    }
    let zero_at = zero_at.expect("the tail reaches exactly 0");
    eprintln!("DC12 subnormals: line and filters exactly 0 after {:.1} s of silence", (zero_at + 1) as f64 * 0.1);
    let (mut l, mut r) = (vec![1e-37f32; 4_800], vec![-1e-37f32; 4_800]);
    process(&mut d, &p, &mut l, &mut r, at, 0.0);
    assert!(l.iter().chain(&r).all(|v| v.is_normal()), "a tiny input gives normal output");
}

/// A NaN or an infinity in the input never gets into the loop: the line,
/// the filter states and the echoes after it stay finite, and the signal
/// after it echoes normally (review G11).
#[test]
fn a_nan_never_stays_in_the_loop() {
    let p = params(&[(SYNC, 0.0), (TIME, 10.0), (FEEDBACK, 90.0), (MIX, 100.0), (LOW_CUT, 200.0), (HIGH_CUT, 5_000.0), (PING_PONG, 1.0)]);
    let mut d = Delay::new(RATE);
    let (mut l, mut r) = (vec![0.3f32; 4_800], vec![-0.3f32; 4_800]);
    l[100] = f32::NAN;
    r[200] = f32::INFINITY;
    l[300] = f32::NEG_INFINITY;
    process(&mut d, &p, &mut l, &mut r, 0, 0.0);
    let (mut l, mut r) = (vec![0.5f32; 4_800], vec![0.5f32; 4_800]);
    process(&mut d, &p, &mut l, &mut r, 4_800, 0.0);
    assert!(l.iter().chain(&r).all(|v| v.is_finite()), "the echoes stay finite");
    assert!(l.iter().any(|v| *v != 0.0), "and still sound");
    assert!(d.0.l.iter().chain(d.0.r.iter()).all(|v| v.is_finite()));
    assert!(d.0.low_s.iter().chain(&d.0.high_s).all(|s| s.s1.is_finite() && s.s2.is_finite()));
}

/// Without a tempo (`ticks_per_sample` 0, as the tests' renders give) a
/// synced time runs at 120 BPM: one beat is 24,000 samples at 48 kHz.
#[test]
fn no_tempo_means_120_bpm() {
    let p = params(&[(SYNC, 1.0), (BEATS, 1.0), (FEEDBACK, 0.0), (MIX, 100.0)]);
    let mut d = Delay::new(RATE);
    let (mut l, mut r) = (vec![0f32; 30_000], vec![0f32; 30_000]);
    l[10] = 1.0;
    process(&mut d, &p, &mut l, &mut r, 0, 0.0);
    let peak = (0..l.len()).max_by(|&a, &b| l[a].total_cmp(&l[b])).unwrap();
    assert_eq!(peak, 24_010);
    assert!(l[peak] > 0.999_999);
}

/// The audio thread's budget (the dropout side): the worst case (192 kHz,
/// 64-sample host calls, the tempo changing at every call, synced, both
/// cuts, ping-pong, a time sweeping) runs many times faster than real time.
/// Asserted in an optimised build; a debug build only reports it.
#[test]
fn the_worst_case_runs_far_faster_than_real_time() {
    let rate = 192_000.0;
    let ctl = Arc::new(DeviceCtl::with(true, params(&[(SYNC, 1.0), (BEATS, 4.0), (PING_PONG, 1.0), (LOW_CUT, 300.0), (HIGH_CUT, 4_000.0), (FEEDBACK, 90.0)])));
    let mut ch = Chain::new(vec![Device::new(1, FxKind::Delay, ctl.clone(), rate)], rate);
    let secs = 2.0;
    let total = (rate * secs) as usize;
    let (mut l, mut r) = (vec![0f32; 64], vec![0f32; 64]);
    let t0 = std::time::Instant::now();
    let mut worst = std::time::Duration::ZERO;
    let mut at = 0;
    let mut k = 0u64;
    while at < total {
        for (i, (a, b)) in l.iter_mut().zip(r.iter_mut()).enumerate() {
            *a = ((at + i) as f32 * 0.01).sin() * 0.5;
            *b = -*a;
        }
        ctl.set_param(BEATS, 1.0 + (k % 300) as f32 * 0.01);
        let bpm = 100.0 + (k % 97) as f64 * 0.37;
        let c = std::time::Instant::now();
        {
            let _g = NoAllocGuard::new();
            ch.process(&mut l, &mut r, at as u64, bpm / 60.0 * PPQ / rate);
        }
        worst = worst.max(c.elapsed());
        at += 64;
        k += 1;
    }
    let took = t0.elapsed().as_secs_f64();
    let factor = secs / took;
    let budget = 64.0 / rate;
    eprintln!("DC12 budget: {factor:.0}x real time; worst call {:.1} µs of a {:.1} µs buffer", worst.as_secs_f64() * 1e6, budget * 1e6);
    if !cfg!(debug_assertions) {
        assert!(factor > 20.0, "{factor:.1}x real time");
    }
}

/// Its parameters fit the device model and are within their ranges; it adds
/// no latency; the neutral setting the plumbing tests use (Mix 0 %) exists.
#[test]
fn the_parameters_fit() {
    assert_eq!(PARAMS.len(), 9);
    assert!(PARAMS.len() <= MAX_PARAMS);
    for p in PARAMS {
        assert!(p.min <= p.default && p.default <= p.max, "{}", p.name);
    }
    assert_eq!(PARAMS[MIX].name, "Mix");
    assert_eq!(Delay::new(RATE).latency(), 0);
}
