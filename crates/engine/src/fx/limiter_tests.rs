//! The Limiter (DC11): the ceiling holds on every sample, the release time
//! is what the knob says, the output is the input while idle, any block
//! size gives the same output, nothing allocates, nothing goes subnormal.

use super::*;
use crate::alloc_check::NoAllocGuard;
use crate::fx::{Chain, Device, DeviceCtl, FxKind, BLOCK};
use std::sync::Arc;

const RATE: f64 = 48_000.0;

/// A seeded xorshift: the same noise on every machine.
struct Noise(u64);
impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
    }
}

fn lin(db: f32) -> f32 {
    chip::auto::db_to_gain(db)
}

/// A chain holding one Limiter with these settings, and its control.
fn limiter(ceiling: f32, gain: f32, release: f32) -> (Chain, Arc<DeviceCtl>) {
    let ctl = Arc::new(DeviceCtl::new(FxKind::Limiter));
    ctl.set_param(CEILING, ceiling);
    ctl.set_param(GAIN, gain);
    ctl.set_param(RELEASE, release);
    let d = Device::new(7, FxKind::Limiter, ctl.clone(), RATE);
    (Chain::new(vec![d], RATE), ctl)
}

/// Runs `l`, `r` through `c` in pieces of `piece` samples, from sample 0.
fn run(c: &mut Chain, l: &mut [f32], r: &mut [f32], piece: usize) {
    let mut i = 0;
    while i < l.len() {
        let n = piece.min(l.len() - i);
        c.process(&mut l[i..i + n], &mut r[i..i + n], i as u64, 0.0);
        i += n;
    }
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}

/// The signals a limiter finds hardest, each `n` samples, left and right.
fn worst_cases(n: usize) -> Vec<(&'static str, Vec<f32>, Vec<f32>)> {
    let mut noise = Noise(0x9e37_79b9_7f4a_7c15);
    let mut out = Vec::new();
    let full: Vec<f32> = (0..n).map(|i| if (i / 50) % 2 == 0 { 1.0 } else { -1.0 }).collect();
    out.push(("full-scale square", full.clone(), full));
    let nyq: Vec<f32> = (0..n).map(|i| if i % 2 == 0 { 1.0 } else { -1.0 }).collect();
    out.push(("Nyquist ±1", nyq.clone(), nyq));
    // A single full-scale sample after silence, again and again (the
    // attack with no warning at all), on one side only.
    let imp: Vec<f32> = (0..n).map(|i| if i % 997 == 500 { 1.0 } else { 0.0 }).collect();
    out.push(("impulses, left only", imp, vec![0.0; n]));
    let w: Vec<f32> = (0..n).map(|_| noise.next()).collect();
    let w2: Vec<f32> = (0..n).map(|_| noise.next()).collect();
    out.push(("white noise", w, w2));
    // A step from silence to full scale, and back, every 0.1 s.
    let step: Vec<f32> = (0..n).map(|i| if (i / 4800) % 2 == 1 { 0.99 } else { 0.0 }).collect();
    out.push(("steps", step.clone(), step.iter().map(|v| -v).collect()));
    // A rising sweep, growing from −40 dB to +12 dB over the run.
    let sweep: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / RATE;
            let g = chip::math::exp((-40.0 + 52.0 * i as f64 / n as f64) * core::f64::consts::LN_10 / 20.0);
            (g * chip::math::sin(2.0 * chip::math::PI * (30.0 * t + 2000.0 * t * t))) as f32
        })
        .collect();
    out.push(("growing sweep", sweep.clone(), sweep));
    // Far out of range: what a broken upstream effect could send.
    let huge: Vec<f32> = (0..n).map(|i| [1e30, -3e38, 2.0, f32::MAX, -f32::MAX, 1e-40][i % 6]).collect();
    out.push(("huge values", huge.clone(), huge.iter().rev().copied().collect()));
    out
}

/// The ticket's test: on every worst case, at every ceiling, gain and
/// release, in blocks of any size, no output sample is above the ceiling.
#[test]
fn sample_peak_never_goes_above_the_ceiling() {
    let n = 48_000;
    let cases = worst_cases(n);
    let mut checked = 0;
    for ceiling in [-12.0, -6.0, -1.0, -0.1, 0.0] {
        let c = lin(ceiling);
        for gain in [0.0, 12.0, 24.0] {
            for release in [10.0, 100.0, 1000.0] {
                for (name, l0, r0) in &cases {
                    for piece in [1usize, 64, 4096] {
                        if piece == 1 && release != 100.0 {
                            continue; // block size is covered below; keep it quick
                        }
                        let (mut ch, _) = limiter(ceiling, gain, release);
                        let (mut l, mut r) = (l0.clone(), r0.clone());
                        run(&mut ch, &mut l, &mut r, piece);
                        let p = peak(&l).max(peak(&r));
                        assert!(p <= c, "{name}: ceiling {ceiling} dB ({c}), gain {gain} dB, release {release} ms: peak {p}");
                        assert!(l.iter().chain(&r).all(|v| v.is_finite()), "{name}: a value not finite");
                        checked += 1;
                    }
                }
            }
        }
    }
    eprintln!("limiter worst cases: {checked} runs, none above its ceiling");
}

/// NaN and infinity in give silence on that sample, not a NaN out, and the
/// limiter carries on.
#[test]
fn nan_and_infinity_in_give_silence_on_that_sample() {
    let (mut ch, _) = limiter(-1.0, 0.0, 100.0);
    let mut l = vec![0.5, f32::NAN, 0.5, f32::INFINITY, 0.5, 0.5];
    let mut r = vec![0.5, 0.5, f32::NEG_INFINITY, 0.5, 0.5, f32::NAN];
    run(&mut ch, &mut l, &mut r, 64);
    assert_eq!(l, vec![0.5, 0.0, 0.0, 0.0, 0.5, 0.0]);
    assert_eq!(r, vec![0.5, 0.0, 0.0, 0.0, 0.5, 0.0]);
}

/// Under the ceiling with Gain at 0 dB the limiter gives its input back,
/// bit for bit (a null test), in any block size.
#[test]
fn under_the_ceiling_it_is_the_input_bit_for_bit() {
    let mut noise = Noise(42);
    let c = lin(-1.0);
    let l0: Vec<f32> = (0..20_000).map(|_| noise.next() * c).collect();
    let r0: Vec<f32> = (0..20_000).map(|_| noise.next() * c * 0.5).collect();
    for piece in [1, 64, 333, 4096] {
        let (mut ch, ctl) = limiter(-1.0, 0.0, 100.0);
        let (mut l, mut r) = (l0.clone(), r0.clone());
        run(&mut ch, &mut l, &mut r, piece);
        assert_eq!(l, l0);
        assert_eq!(r, r0);
        assert_eq!(ctl.take_meter(), 1.0, "no gain reduction reported");
    }
}

/// Blocks of 1, 64, 333, 1,000 and 4,096 samples give the same output,
/// bit for bit, while it limits and while its parameters move.
#[test]
fn any_block_size_gives_the_same_output() {
    let mut noise = Noise(7);
    let n = 30_000;
    let l0: Vec<f32> = (0..n).map(|i| noise.next() * if (i / 3000) % 2 == 0 { 1.5 } else { 0.2 }).collect();
    let r0: Vec<f32> = (0..n).map(|_| noise.next()).collect();
    let render = |piece: usize| {
        let (mut ch, ctl) = limiter(-3.0, 6.0, 50.0);
        let (mut l, mut r) = (l0.clone(), r0.clone());
        // The knobs move at sample 10,000, whatever the block size.
        let mut cuts: Vec<usize> = (0..n).step_by(piece).chain([10_000, n]).collect();
        cuts.sort_unstable();
        cuts.dedup();
        for w in cuts.windows(2) {
            if w[0] == 10_000 {
                ctl.set_param(CEILING, -9.0);
                ctl.set_param(RELEASE, 400.0);
            }
            ch.process(&mut l[w[0]..w[1]], &mut r[w[0]..w[1]], w[0] as u64, 0.0);
        }
        (l, r)
    };
    let one = render(1);
    for piece in [64, 333, 1000, 4096] {
        assert!(render(piece) == one, "blocks of {piece} differ from blocks of 1");
    }
}

/// The gain reduction left when a loud part stops, then how long until it
/// has fallen to 1/e of that (seconds); `out/in` on a quiet constant gives
/// the gain on every sample.
fn measure_release(release_ms: f32) -> (f32, f64) {
    let (mut ch, _) = limiter(-6.0, 0.0, release_ms);
    let loud = 9_600; // 0.2 s at +6 dB over the ceiling
    let n = loud + (RATE * (release_ms as f64 / 1000.0 * 8.0 + 0.05)) as usize;
    let quiet = 0.01;
    let mut l: Vec<f32> = (0..n).map(|i| if i < loud { if i % 2 == 0 { 1.0 } else { -1.0 } } else { quiet }).collect();
    let mut r = l.clone();
    run(&mut ch, &mut l, &mut r, 256);
    let gr0 = 1.0 - lin(-6.0);
    let target = gr0 * (-1.0f32).exp();
    let at = (loud..n).find(|&i| 1.0 - l[i] / quiet <= target).expect("it releases");
    (gr0, (at - loud) as f64 / RATE)
}

/// Release, measured: after the hold, the gain reduction falls by 1/e in
/// the Release time (±1 %), at 10 ms, 100 ms and 1 s.
#[test]
fn release_time_is_what_the_knob_says() {
    let hold = HOLD_MS / 1000.0;
    for ms in [10.0f32, 100.0, 1000.0] {
        let (gr0, t) = measure_release(ms);
        let want = ms as f64 / 1000.0;
        let got = t - hold;
        eprintln!("release {ms} ms: gain reduction {:.2} dB falls to 1/e after {:.2} ms (hold {:.0} ms + {:.2} ms)", -20.0 * (1.0 - gr0).log10(), t * 1000.0, hold * 1000.0, got * 1000.0);
        assert!((got - want).abs() <= want * 0.01 + 1.0 / RATE, "release {ms} ms: measured {:.3} ms after the hold", got * 1000.0);
    }
}

/// A gain reduction meter: the lowest gain since it was last read.
#[test]
fn the_meter_reports_the_gain_reduction() {
    let (mut ch, ctl) = limiter(-6.0, 0.0, 100.0);
    let mut l = vec![1.0f32; 512];
    let mut r = vec![0.25f32; 512];
    run(&mut ch, &mut l, &mut r, 512);
    let m = ctl.take_meter();
    assert!((m - lin(-6.0)).abs() < 1e-6, "meter {m}");
    assert_eq!(ctl.take_meter(), 1.0, "read once, then reset");
    // Linked: the quiet right side is turned down by the same gain.
    assert!((r[100] - 0.25 * lin(-6.0)).abs() < 1e-6);
}

/// A loud low note held under one steady gain (the hold), where a limiter
/// without it turns each half-cycle down on its own. Measured as the
/// harmonics the limiter adds to a 50 Hz sine 6 dB over the ceiling.
#[test]
fn a_held_low_note_is_turned_down_steadily() {
    let n = 48_000;
    let f = 50.0;
    let x: Vec<f32> = (0..n).map(|i| (2.0 * chip::math::sin(2.0 * chip::math::PI * f * i as f64 / RATE)) as f32).collect();
    let c = lin(-6.0);
    // `Envelope` alone, with and without the hold, release 100 ms.
    let distortion = |hold: u32| {
        let mut e = Envelope::default();
        let k = release_step(100.0, RATE);
        let y: Vec<f32> = x.iter().map(|&v| v * e.step(if v.abs() > c { c / v.abs() } else { 1.0 }, hold, k)).collect();
        thd(&y[24_000..], f)
    };
    let with = distortion((HOLD_MS / 1000.0 * RATE) as u32);
    let without = distortion(0);
    eprintln!("50 Hz, 12 dB into a −6 dB ceiling, release 100 ms: harmonics {:.1} dB with the hold, {:.1} dB without", 20.0 * with.log10(), 20.0 * without.log10());
    // Once the first half-cycle has set the gain, the hold keeps it: no
    // harmonics at all (the hold covers a half-cycle of 50 Hz and up).
    assert!(with < 1e-4, "harmonics with the hold: {with}");
    assert!(without > 0.03, "without the hold the half-cycles ripple: {without}");
}

/// Total harmonic distortion (harmonics 2–10 over the fundamental, as a
/// ratio) of a whole number of cycles of `f`.
fn thd(y: &[f32], f: f64) -> f64 {
    let n = ((y.len() as f64 * f / RATE).floor() * RATE / f) as usize;
    let amp = |h: f64| {
        let (mut s, mut c) = (0.0, 0.0);
        for (i, &v) in y[..n].iter().enumerate() {
            let ph = 2.0 * chip::math::PI * h * f * i as f64 / RATE;
            s += v as f64 * ph.sin();
            c += v as f64 * ph.cos();
        }
        (s * s + c * c).sqrt()
    };
    let fund = amp(1.0);
    ((2..=10).map(|h| amp(h as f64).powi(2)).sum::<f64>()).sqrt() / fund
}

/// Nothing allocates or frees while it limits, its knobs move, it is
/// switched off and on, or the rate changes.
#[test]
fn it_never_allocates() {
    let (mut ch, ctl) = limiter(-1.0, 12.0, 30.0);
    let mut noise = Noise(3);
    let mut l: Vec<f32> = (0..8192).map(|_| noise.next()).collect();
    let mut r = l.clone();
    let _g = NoAllocGuard::new();
    for round in 0..20u64 {
        ctl.set_param(CEILING, -(round as f32 % 12.0));
        ctl.set_param(RELEASE, 10.0 + round as f32 * 40.0);
        ctl.set_on(round % 5 != 3);
        ch.process(&mut l, &mut r, round * 8192, 0.0);
        if round == 10 {
            ch.set_sample_rate(96_000.0);
        }
        let _ = ctl.take_meter();
    }
}

/// The gain never holds a subnormal: the deepest limiting stops at the
/// floor (the output clamp keeps the ceiling), the release snaps to unity.
#[test]
fn its_state_never_goes_subnormal() {
    let mut lim = Limiter::new(RATE);
    let b = Block { now: FxKind::Limiter.defaults(), next: FxKind::Limiter.defaults(), offset: 0, sample: 0, sample_rate: RATE, ticks_per_sample: 0.0 };
    let mut l = [f32::MAX; BLOCK];
    let mut r = [0.0; BLOCK];
    lim.process(&b, &mut l, &mut r);
    assert!(lim.gain_now() as f64 >= GAIN_FLOOR * 0.999 && lim.gain_now().is_normal());
    assert!(l.iter().all(|v| *v <= lin(-1.0)));
    // Two seconds of tiny input: it releases all the way to exactly 1.0.
    for _ in 0..(2 * RATE as usize / BLOCK) {
        let mut l = [1e-38f32; BLOCK];
        let mut r = [-1e-39f32; BLOCK];
        lim.process(&b, &mut l, &mut r);
        let g = lim.gain_now();
        assert!(g == 1.0 || g.is_normal(), "gain {g}");
    }
    assert_eq!(lim.gain_now(), 1.0);
}

/// Zero lookahead: the device adds no delay, so the chain reports none and
/// tracks stay aligned without delay compensation.
#[test]
fn it_adds_no_latency() {
    let (mut ch, _) = limiter(-1.0, 0.0, 100.0);
    assert_eq!(ch.latency(), 0);
    // A click under the ceiling comes out on the same sample.
    let mut l = vec![0.0f32; 100];
    l[37] = 0.5;
    let mut r = l.clone();
    run(&mut ch, &mut l, &mut r, 64);
    assert_eq!(l.iter().position(|v| *v != 0.0), Some(37));
}

/// The parameter table matches the UI's (names, ranges, defaults).
#[test]
fn parameters_are_the_specs() {
    let names: Vec<_> = PARAMS.iter().map(|p| (p.name, p.min, p.max, p.default)).collect();
    assert_eq!(names, vec![("Ceiling", -12.0, 0.0, -1.0), ("Gain", 0.0, 24.0, 0.0), ("Release", 10.0, 1000.0, 100.0)]);
    assert!(PARAMS.iter().all(|p| p.smooth));
}

