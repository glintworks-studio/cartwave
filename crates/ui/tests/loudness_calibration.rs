//! XP1: the meters and the limiter checked on signals whose answer is known
//! from the standards, not from the code (review X1: the export sets its
//! gain with the same meter the tests measure with, so a test that only measures with it
//! can't see an error in it).
//!   - EBU Tech 3341 case 1: a 1 kHz sine at -23 dBFS in both channels of a
//!     stereo stream reads -23.0 LUFS (within 0.1).
//!   - The same sine in a mono file reads -23.0 LUFS too: mono is measured
//!     as dual mono (owner, d-2026-12-10-30 c), not -26 as one channel.
//!   - A sine at a quarter of the sample rate, 45 degrees off the samples,
//!     whose samples peak at 0 dBFS, peaks at +3.01 dBTP between them.
//!   - The limiter's own meter (`loudness::k_power` + `gated`, used to search
//!     the gain) reads the same sines the same, at 48 and 44.1 kHz.
//!   - The limiter: a loud loop with a crest it can't keep under -1 dBTP by
//!     gain alone lands on its LUFS target with every true peak under
//!     -1 dBTP, and its gain has no step at the intro's join or the seam.

use ui::game_export::{self as gx, Curve, Loudness};
use ui::loudness;

const RATE: u32 = 48_000;

fn sine(freq: f64, dbfs: f64, phase: f64, secs: f64) -> Vec<f32> {
    let a = 10f64.powf(dbfs / 20.0);
    (0..(secs * RATE as f64) as usize).map(|n| (a * (2.0 * std::f64::consts::PI * freq * n as f64 / RATE as f64 + phase).sin()) as f32).collect()
}

fn stereo(x: &[f32]) -> Vec<f32> {
    x.iter().flat_map(|&v| [v, v]).collect()
}

#[test]
fn a_minus_23_dbfs_sine_in_stereo_reads_minus_23_lufs() {
    let (lufs, _, peak) = gx::measure_played(&stereo(&sine(1000.0, -23.0, 0.0, 20.0)), RATE, 2).unwrap();
    assert!((lufs + 23.0).abs() <= 0.1, "Tech 3341 case 1: {lufs:.2} LUFS");
    assert!((peak + 23.0).abs() <= 0.01, "sample peak {peak:.3}");
    let own = loudness::integrated(&stereo(&sine(1000.0, -23.0, 0.0, 20.0)), RATE, 2).unwrap();
    assert!((own + 23.0).abs() <= 0.1, "loudness::integrated: {own:.2} LUFS");
    // The limiter's own meter (its K-weighting and gating, not ebur128's).
    let k = loudness::gated(&loudness::k_power(&stereo(&sine(1000.0, -23.0, 0.0, 20.0)), RATE, 2), RATE, |_| 1.0);
    assert!((k + 23.0).abs() <= 0.1, "loudness::gated: {k:.2} LUFS");
}

#[test]
fn a_mono_file_is_measured_as_dual_mono() {
    let x = sine(1000.0, -23.0, 0.0, 20.0);
    let (lufs, _, _) = gx::measure_played(&x, RATE, 1).unwrap();
    assert!((lufs + 23.0).abs() <= 0.1, "mono as dual mono: {lufs:.2} LUFS (one channel would read -26)");
    // The preset bank's scale (`measure_ch`) stays one channel: -26.
    let (one, _, _) = gx::measure_ch(&x, RATE, 1).unwrap();
    assert!((one + 26.01).abs() <= 0.1, "measure_ch, one channel: {one:.2} LUFS");
    let own = loudness::integrated(&x, RATE, 1).unwrap();
    assert!((own + 23.0).abs() <= 0.1, "loudness::integrated: {own:.2} LUFS");
    let k = loudness::gated(&loudness::k_power(&x, RATE, 1), RATE, |_| 1.0);
    assert!((k + 23.0).abs() <= 0.1, "loudness::gated: {k:.2} LUFS");
    // At 44.1 kHz too (the filters are worked out per rate).
    let x44: Vec<f32> = (0..44_100 * 20).map(|n| (10f64.powf(-23.0 / 20.0) * (2.0 * std::f64::consts::PI * 1000.0 * n as f64 / 44_100.0).sin()) as f32).collect();
    let k = loudness::gated(&loudness::k_power(&x44, 44_100, 1), 44_100, |_| 1.0);
    assert!((k + 23.0).abs() <= 0.1, "loudness::gated at 44.1 kHz: {k:.2} LUFS");
}

#[test]
fn a_peak_between_samples_reads_plus_3_dbtp() {
    // Samples at +-sin(45 deg) of the wave: they peak at 0 dBFS, the wave at +3.01.
    let x = sine(RATE as f64 / 4.0, 20.0 * std::f64::consts::SQRT_2.log10(), std::f64::consts::FRAC_PI_4, 2.0);
    let (_, tp, peak) = gx::measure_played(&x, RATE, 1).unwrap();
    assert!(peak.abs() <= 0.01, "sample peak {peak:.3} dBFS");
    // Tech 3341's true-peak tolerance: +0.2 / -0.4 dB. The limiter's detector
    // reads +3.12 here: a little over is safe (it limits a little early).
    assert!((2.61..=3.21).contains(&tp), "ebur128's true peak {tp:.2} dBTP, want +3.01 (+0.2/-0.4)");
    let own = loudness::true_peak_db(&x, 1, None);
    assert!((2.61..=3.21).contains(&own), "the limiter's detector {own:.2} dBTP, want +3.01 (+0.2/-0.4)");
}

/// An intro and a loop: a quiet sustained tone (-30 dBFS) with short clicks
/// at `click` (linear), one right at the loop's end and one at its start, so
/// the seam is where the limiter works hardest.
fn crest_loop(click: f32) -> (Vec<f32>, (usize, usize)) {
    let intro = RATE as usize; // 1 s
    let len = RATE as usize * 3 / 2; // 1.5 s
    let mut x: Vec<f32> = sine(220.0, -30.0, 0.0, (intro + len) as f64 / RATE as f64);
    let mut click = |at: usize| {
        for k in 0..24 {
            x[at + k] += if k % 2 == 0 { click } else { -click };
        }
    };
    click(intro / 2);
    click(intro - 30); // just before the join
    click(intro + 10); // the loop's start
    click(intro + len - 30); // the loop's end, before the seam
    (x, (intro, intro + len))
}

#[test]
fn the_limiter_reaches_the_target_under_the_ceiling_across_the_loop() {
    // Clicks at -17.7 dBFS: at -14 LUFS (about +17 dB) they need about
    // 1.6 dB of limiting, under the cap.
    let (x, lp) = crest_loop(0.12);
    let (curve, note) = gx::loudness_curve(&x, RATE, 1, Some(lp), Loudness::Lufs { lufs: -14.0, ceiling_dbtp: -1.0 }).unwrap();
    let Curve::Frames { frames, gain, outcome } = &curve else { panic!("a LUFS target is a curve: {curve:?}") };
    assert!(note.contains("limiter") && note.contains("set to -14.0 LUFS"), "the report says the limiter acted: {note}");
    assert!(!outcome.capped && outcome.limited_db > 1.0 && outcome.limited_db <= loudness::MAX_LIMIT_DB, "{outcome:?}");
    let mut y = x.clone();
    curve.apply(&mut y, 1);
    // The loop as it repeats, measured by ebur128 (calibrated above).
    let played = loudness::as_played(&y, RATE, 1, Some(lp));
    let (lufs, _, _) = gx::measure_played(&played, RATE, 1).unwrap();
    assert!((lufs + 14.0).abs() <= 0.1, "the loop reads {lufs:.2} LUFS");
    // Intro, loop, loop: the join and the seam, by both meters.
    let (a, b) = lp;
    let mut file = y.clone();
    file.extend_from_slice(&y[a..b]);
    file.extend_from_slice(&y[a..b]);
    let (_, tp, _) = gx::measure_played(&file, RATE, 1).unwrap();
    assert!(tp <= -1.0, "ebur128 reads {tp:.3} dBTP");
    let own = loudness::true_peak_db(&y, 1, Some(lp));
    assert!(own <= -1.0, "the limiter's detector reads {own:.3} dBTP");
    // No step anywhere: the gain moves at most 1/lookahead of its range per
    // frame, at the join (a-1 -> a) and the seam (b-1 -> a) as well.
    let look = (loudness::LOOKAHEAD_S * RATE as f64).round() as f32;
    let max_step = 1.05 * gain / look;
    let steps = frames.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0f32, f32::max);
    assert!(steps <= max_step, "a step of {steps} in the gain (most {max_step})");
    let seam = (frames[a] - frames[b - 1]).abs();
    assert!(seam <= max_step, "the seam steps by {seam}");
    let join = (frames[a] - frames[a - 1]).abs();
    assert!(join <= max_step, "the join steps by {join}");
}

#[test]
fn a_song_under_the_ceiling_gets_one_gain_and_no_limiting() {
    let x = stereo(&sine(1000.0, -30.0, 0.0, 5.0));
    let (curve, note) = gx::loudness_curve(&x, RATE, 2, None, Loudness::Lufs { lufs: -23.0, ceiling_dbtp: -1.0 }).unwrap();
    let Curve::Frames { frames, gain, .. } = &curve else { panic!("{curve:?}") };
    assert!(frames.iter().all(|&f| (f - gain).abs() <= 1e-6), "no limiting on a sine 22 dB under the ceiling");
    assert!(!note.contains("limiter"), "{note}");
    assert!((20.0 * (*gain as f64).log10() - 7.0).abs() <= 0.1, "+7 dB to go from -30 to -23: {gain}");
}

/// "Stems keep the mix gain": the export applies the mix's curve (the one
/// gain and the limiter's, frame for frame) to every stem, so stems that add
/// up to the mix still do after the limiter (before d-2026-12-10-41's
/// common cut, which scales them all alike).
#[test]
fn the_stems_keep_the_mix_gain_frame_for_frame() {
    let (x, lp) = crest_loop(0.9);
    // Two stems: the tone and the clicks.
    let tone = sine(220.0, -30.0, 0.0, x.len() as f64 / RATE as f64);
    let clicks: Vec<f32> = x.iter().zip(&tone).map(|(m, t)| m - t).collect();
    let (curve, _) = gx::loudness_curve(&x, RATE, 1, Some(lp), Loudness::Lufs { lufs: -14.0, ceiling_dbtp: -1.0 }).unwrap();
    let (mut m, mut a, mut b) = (x.clone(), tone.clone(), clicks.clone());
    for v in [&mut m, &mut a, &mut b] {
        curve.apply(v, 1);
    }
    let worst = m.iter().zip(a.iter().zip(&b)).map(|(m, (a, b))| (m - a - b).abs()).fold(0f32, f32::max);
    assert!(worst < 1e-5, "the stems' sum is off the mix by {worst}");
    // And the curve isn't one gain: the clicks are limited, the tone isn't.
    let Curve::Frames { frames, gain, .. } = &curve else { panic!() };
    assert!(frames.iter().any(|f| f < &(gain * 0.9)), "the limiter acts on the clicks");
}

/// The cap (owner, d-2026-12-10-44): full-scale clicks over a -30 dBFS tone
/// would need about 16 dB of limiting to reach -14 LUFS. The export stops at
/// the cap, as loud as it allows, under the ceiling, and says so.
#[test]
fn a_song_that_needs_more_than_the_cap_stops_at_it_and_says_so() {
    let (x, lp) = crest_loop(0.9);
    let (curve, note) = gx::loudness_curve(&x, RATE, 1, Some(lp), Loudness::Lufs { lufs: -14.0, ceiling_dbtp: -1.0 }).unwrap();
    let Curve::Frames { outcome, .. } = &curve else { panic!("{curve:?}") };
    assert!(outcome.capped, "{outcome:?}");
    assert!((outcome.limited_db - loudness::MAX_LIMIT_DB).abs() <= 0.1, "the limiter at its most: {outcome:?}");
    assert!(outcome.lufs < -14.5, "short of the target: {outcome:?}");
    assert!(note.contains(&format!("reached {:.1} LUFS, not -14.0: more would squash the drums", outcome.lufs)), "{note}");
    let mut y = x.clone();
    curve.apply(&mut y, 1);
    let (lufs, _, _) = gx::measure_played(&loudness::as_played(&y, RATE, 1, Some(lp)), RATE, 1).unwrap();
    assert!((lufs - outcome.lufs).abs() <= 0.1, "it measures what it says: {lufs:.2} vs {:.2}", outcome.lufs);
    assert!(loudness::true_peak_db(&y, 1, Some(lp)) <= -1.0);
}
