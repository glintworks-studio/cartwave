//! XP1: the export's loudness target. One gain brings the song (or, for a
//! loop export, the loop as it repeats in a game) to the target loudness
//! (EBU R128 integrated, BS.1770), then a true-peak limiter keeps every
//! peak, between samples too, under the ceiling. Offline, on the export's
//! worker thread, never on the audio thread.
//!
//! Live's Export Audio/Video has no loudness target (its Normalize is one
//! gain to the highest sample peak, our `Loudness::Peak`); a game or a
//! streaming service asks for LUFS with a true-peak ceiling, so this goes
//! beyond Live.
//!
//! **The limiter.** Its detector oversamples 4x (BS.1770-4 Annex 2: 4x
//! below 96 kHz) with a Kaiser-windowed sinc interpolator, so a peak
//! between two samples counts. For every frame it needs a gain that keeps
//! that frame's true peak under the ceiling; the gain curve holds the
//! lowest need over the lookahead (5 ms), recovers with an 80 ms release,
//! and is smoothed by a 5 ms moving average that starts at the frame: the
//! gain is already down when a peak arrives, and never changes faster than
//! the lookahead allows. The whole render is in memory, so "lookahead" is
//! exact: no delay is added.
//!
//! **Across the loop.** A loop export is played intro, loop, loop, ... The
//! curve is worked out on that sequence: the intro once, then the loop as
//! many times as the release needs to forget the intro, and the loop's
//! curve is the lowest of all its passes. The lookahead at the loop's end
//! reads the loop's start, and the loop's start is low enough for what
//! comes before it either way (the intro's end or the loop's own end), so
//! the curve has no step at the intro's join or at the seam, and the loop in
//! the file is the same every time it plays.
//!
//! **Mono** is measured as dual mono (owner, d-2026-12-10-30 c): a mono file
//! plays on two speakers, so it hits the target there.

use chip::math;

/// The detector's oversampling.
pub const OVERSAMPLE: usize = 4;
/// Interpolator taps per phase (the 16 frames around the point).
const TAPS: usize = 16;
const HALF: isize = (TAPS / 2) as isize;
/// Lookahead: the attack ramp's length and the hold, in seconds.
pub const LOOKAHEAD_S: f64 = 0.005;
/// Release time constant, in seconds.
pub const RELEASE_S: f64 = 0.080;
/// The limiter aims this far under the ceiling (dB), so the file's own
/// rounding and a meter with another interpolator (ebur128's: the whole
/// corpus reads at most -1.08 dBTP at a -1 ceiling) still read under it.
pub const MARGIN_DB: f64 = 0.1;
/// The most the limiter may take off (dB), so the attacks keep their
/// shape (owner, d-2026-12-10-44: 7.3 dB on a song was too much). A song
/// that needs more to reach its target is exported as loud as this allows,
/// and the report says so. From the corpus (every project file, both sides,
/// Game, Streaming and Broadcast): every song needs 1.75 dB or less, except
/// the Studio side of the two locked-automation demo songs (3.75 to 7.68 dB:
/// Main's fader envelope makes them spiky); 3 dB lets the first through
/// untouched and holds the second back.
pub const MAX_LIMIT_DB: f64 = 3.0;
/// A loop is measured repeated for at least this long (and twice), so a
/// short loop still has gated blocks and its seam counts.
pub const LOOP_SECONDS: f64 = 10.0;
/// The loudness is reached within this many LU (the export's own aim; the
/// batch exit allows 0.5).
const AIM_LU: f64 = 0.02;

/// The interpolator's three in-between phases (1/4, 2/4, 3/4 of a frame),
/// each normalized to unity gain at DC.
fn phases() -> [[f64; TAPS]; OVERSAMPLE - 1] {
    let beta = 8.0;
    let i0b = math::bessel_i0(beta);
    let mut out = [[0.0; TAPS]; OVERSAMPLE - 1];
    for (k, ph) in out.iter_mut().enumerate() {
        let t = (k + 1) as f64 / OVERSAMPLE as f64;
        let mut sum = 0.0;
        for (j, c) in ph.iter_mut().enumerate() {
            // Tap j is frame n + j - (HALF - 1); its distance from n + t.
            let u = (j as isize - (HALF - 1)) as f64 - t;
            let sinc = if u == 0.0 { 1.0 } else { math::sin(math::PI * u) / (math::PI * u) };
            let r = u / HALF as f64;
            let w = if r.abs() < 1.0 { math::bessel_i0(beta * math::sqrt(1.0 - r * r)) / i0b } else { 0.0 };
            *c = sinc * w;
            sum += *c;
        }
        for c in ph.iter_mut() {
            *c /= sum;
        }
    }
    out
}

/// Where frame `i` of the played sequence comes from: `None` is silence.
/// A song is followed and preceded by silence; a loop export plays the
/// intro, then the loop over and over (`steady`: the loop after itself, as
/// on its second and later passes, so before `a` comes the loop's end).
fn source(i: isize, frames: usize, loop_: Option<(usize, usize)>, steady: bool) -> Option<usize> {
    match loop_ {
        None => (i >= 0 && (i as usize) < frames).then_some(i as usize),
        Some((a, b)) => {
            let len = (b - a).max(1) as isize;
            let a = a as isize;
            if i >= a || steady {
                Some((a + (i - a).rem_euclid(len)) as usize)
            } else if i >= 0 {
                Some(i as usize)
            } else {
                None
            }
        }
    }
}

/// Each frame's true peak (linear, the louder channel's): the frame itself
/// and the three 4x-oversampled points after it. For a loop, a frame near
/// the loop's start counts both what comes before it the first time (the
/// intro) and every later time (the loop's end).
pub fn frame_peaks(x: &[f32], channels: u16, loop_: Option<(usize, usize)>) -> Vec<f32> {
    let frames = x.len() / channels.max(1) as usize;
    let mut out = vec![0f32; frames];
    scan(x, channels, loop_, |pad, n, ph| {
        out[n] = out[n].max(peak_at(pad, n, ph) as f32);
    });
    out
}

/// One frame's true peak in a padded channel (`pad[n + HALF - 1]` is frame
/// `n`): the sample and the three points after it.
fn peak_at(pad: &[f64], n: usize, ph: &[[f64; TAPS]; OVERSAMPLE - 1]) -> f64 {
    let w: &[f64; TAPS] = pad[n..n + TAPS].try_into().expect("16 taps");
    let mut p = w[(HALF - 1) as usize].abs();
    for c in ph {
        // Written out: the debug test build runs this for every frame.
        let v = c[0] * w[0] + c[1] * w[1] + c[2] * w[2] + c[3] * w[3] + c[4] * w[4] + c[5] * w[5] + c[6] * w[6] + c[7] * w[7]
            + c[8] * w[8] + c[9] * w[9] + c[10] * w[10] + c[11] * w[11] + c[12] * w[12] + c[13] * w[13] + c[14] * w[14] + c[15] * w[15];
        p = p.max(v.abs());
    }
    p
}

/// Calls `f(pad, frame, phases)` for every frame of every channel, the
/// channel padded with what plays before and after it; for a loop, the
/// loop's first frames once more as they play after the loop's own end.
fn scan(x: &[f32], channels: u16, loop_: Option<(usize, usize)>, mut f: impl FnMut(&[f64], usize, &[[f64; TAPS]; OVERSAMPLE - 1])) {
    let ch = channels.max(1) as usize;
    let frames = x.len() / ch;
    let ph = phases();
    let pre = (HALF - 1) as usize;
    let post = HALF as usize;
    let mut pad = vec![0f64; pre + frames + post];
    for c in 0..ch {
        for (i, v) in pad.iter_mut().enumerate() {
            *v = source(i as isize - pre as isize, frames, loop_, false).map_or(0.0, |k| x[k * ch + c] as f64);
        }
        for n in 0..frames {
            f(&pad, n, &ph);
        }
        if let Some((a, b)) = loop_ {
            let to = (a + TAPS).min(b);
            for (i, v) in pad.iter_mut().enumerate().skip(a).take(to - a + pre + post) {
                *v = source(i as isize - pre as isize, frames, loop_, true).map_or(0.0, |k| x[k * ch + c] as f64);
            }
            for n in a..to {
                f(&pad, n, &ph);
            }
        }
    }
}

/// The highest true peak (dBTP) of `x` played as the file plays: a song as
/// it is; a loop export as intro, loop, loop (the join and the seam).
pub fn true_peak_db(x: &[f32], channels: u16, loop_: Option<(usize, usize)>) -> f64 {
    // A point between samples is at most the taps' absolute sum times the
    // largest sample around it: blocks that can't beat the peak so far are
    // skipped.
    let l1 = phases().iter().map(|c| c.iter().map(|v| v.abs()).sum::<f64>()).fold(1.0, f64::max);
    const BLOCK: usize = 64;
    let mut best = 0f64;
    let mut block = (usize::MAX, 0f64);
    let mut last = 0;
    scan(x, channels, loop_, |pad, n, ph| {
        let start = n - n % BLOCK;
        // A new channel, or the loop's start again: a new pad.
        if n < last {
            block.0 = usize::MAX;
        }
        last = n;
        if block.0 != start {
            let end = (start + BLOCK + TAPS).min(pad.len());
            block = (start, pad[start..end].iter().fold(0f64, |m, v| m.max(v.abs())));
        }
        if block.1 * l1 > best {
            best = best.max(peak_at(pad, n, ph));
        }
    });
    20.0 * best.max(1e-12).log10()
}

/// The audio a listener hears for the loudness: a song whole; a loop
/// export's loop repeated for `LOOP_SECONDS` (at least twice).
pub fn as_played(x: &[f32], rate: u32, channels: u16, loop_: Option<(usize, usize)>) -> std::borrow::Cow<'_, [f32]> {
    let k = channels.max(1) as usize;
    match loop_ {
        None => std::borrow::Cow::Borrowed(x),
        Some((a, b)) => {
            let one = &x[a * k..b * k];
            let frames = (b - a).max(1);
            let reps = ((LOOP_SECONDS * rate as f64 / frames as f64).ceil() as usize).max(2);
            std::borrow::Cow::Owned(one.iter().copied().cycle().take(one.len() * reps).collect())
        }
    }
}

/// Integrated loudness (LUFS) of interleaved `channels`, mono as dual mono;
/// -inf when silent (nothing passes the gate).
pub fn integrated(x: &[f32], rate: u32, channels: u16) -> Result<f64, String> {
    use ebur128::{Channel, EbuR128, Mode};
    let ch = channels.max(1) as u32;
    let mut m = EbuR128::new(ch, rate, Mode::I).map_err(|e| format!("{e:?}"))?;
    if ch == 1 {
        m.set_channel(0, Channel::DualMono).map_err(|e| format!("{e:?}"))?;
    }
    m.add_frames_f32(x).map_err(|e| format!("{e:?}"))?;
    m.loudness_global().map_err(|e| format!("{e:?}"))
}

/// The limiter's gain for every frame (0..=1) that keeps `gain * peaks`
/// under `ceiling` (linear), continuous across the loop (module doc).
pub fn limit_curve(peaks: &[f32], gain: f64, ceiling: f64, rate: u32, loop_: Option<(usize, usize)>) -> Vec<f32> {
    let frames = peaks.len();
    let look = ((LOOKAHEAD_S * rate as f64).round() as usize).max(1);
    let rel = math::exp(-1.0 / (RELEASE_S * rate as f64));
    let need = |f: usize| -> f64 {
        let p = gain * peaks[f] as f64;
        if p > ceiling { ceiling / p } else { 1.0 }
    };
    // The hold over the last `look` frames (a running minimum), then the
    // release: `held` per frame of the played sequence.
    let mut hold: std::collections::VecDeque<(usize, f64)> = std::collections::VecDeque::new();
    let mut env = 1.0f64;
    let mut step = |s: usize, r: f64| -> f64 {
        while hold.back().is_some_and(|&(_, v)| v >= r) {
            hold.pop_back();
        }
        hold.push_back((s, r));
        while hold.front().is_some_and(|&(i, _)| i + look <= s) {
            hold.pop_front();
        }
        let h = hold.front().map_or(1.0, |&(_, v)| v);
        env = h.min(1.0 - (1.0 - env) * rel);
        env
    };
    // `held[f]`: the frame's held and released need. Past a song's end the
    // sequence is silence for one lookahead (`tail`).
    let mut held = vec![1.0f64; frames];
    let mut tail = vec![1.0f64; look];
    match loop_ {
        None => {
            for (f, h) in held.iter_mut().enumerate() {
                *h = step(f, need(f));
            }
            for (j, t) in tail.iter_mut().enumerate() {
                *t = step(frames + j, 1.0);
            }
        }
        Some((a, b)) => {
            let len = (b - a).max(1);
            for (f, h) in held.iter_mut().enumerate().take(a) {
                *h = step(f, need(f));
            }
            // Enough passes for the release to forget the intro (and the
            // hold to wrap a loop shorter than the lookahead).
            let settle = (5.0 * RELEASE_S * rate as f64) as usize + look;
            let passes = 2 + settle.div_ceil(len);
            held[a..b].fill(f64::INFINITY);
            for k in 0..passes {
                for (j, h) in held[a..b].iter_mut().enumerate() {
                    *h = h.min(step(a + k * len + j, need(a + j)));
                }
            }
        }
    }
    // The moving average over the frame and the lookahead after it.
    let at = |j: usize| -> f64 {
        match loop_ {
            None => if j < frames { held[j] } else { tail[j - frames] },
            Some((a, b)) => held[if j < a { j } else { a + (j - a) % (b - a).max(1) }],
        }
    };
    let mut sum: f64 = (0..look).map(at).sum();
    let mut out = Vec::with_capacity(frames);
    for n in 0..frames {
        out.push(((sum / look as f64).min(1.0)) as f32);
        sum += at(n + look) - at(n);
    }
    out
}

/// What `level` did.
#[derive(Clone, Debug, PartialEq)]
pub struct Leveled {
    /// Per frame: the gain to apply (the one gain times the limiter's).
    pub curve: Vec<f32>,
    pub outcome: Outcome,
}

/// The loudness stage's result, for the report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    /// The one gain, dB.
    pub gain_db: f64,
    /// The most the limiter takes off, dB (0: it never acted).
    pub limited_db: f64,
    /// The result, measured: integrated LUFS as played, true peak dBTP.
    pub lufs: f64,
    pub true_peak: f64,
    /// The target needs more limiting than `MAX_LIMIT_DB`: the file is as
    /// loud as the cap allows, short of the target.
    pub capped: bool,
}

/// K-weighted power per frame (BS.1770-4: the pre-filter and the RLB
/// high-pass, the channels summed with weight 1, mono as dual mono). The
/// filters' coefficients are BS.1770's, worked out for `rate` as libebur128
/// does.
pub fn k_power(x: &[f32], rate: u32, channels: u16) -> Vec<f64> {
    let ch = channels.max(1) as usize;
    let fs = rate as f64;
    // Stage 1: the high shelf (head effects).
    let (f0, g, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
    let k = math::tan(math::PI * f0 / fs);
    let vh = 10f64.powf(g / 20.0);
    let vb = vh.powf(0.4996667741545416);
    let a0 = 1.0 + k / q + k * k;
    let shelf = ([(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0], [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0]);
    // Stage 2: the RLB high-pass.
    let (f0, q) = (38.13547087602444, 0.5003270373238773);
    let k = math::tan(math::PI * f0 / fs);
    let a0 = 1.0 + k / q + k * k;
    let hp = ([1.0, -2.0, 1.0], [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0]);
    let frames = x.len() / ch;
    let mut out = vec![0f64; frames];
    let weight = if ch == 1 { 2.0 } else { 1.0 };
    for c in 0..ch {
        // Direct form II, one state pair per stage.
        let (mut s1, mut s2, mut h1, mut h2) = (0f64, 0f64, 0f64, 0f64);
        for (n, o) in out.iter_mut().enumerate() {
            let v = x[n * ch + c] as f64;
            let w = v - shelf.1[0] * s1 - shelf.1[1] * s2;
            let y = shelf.0[0] * w + shelf.0[1] * s1 + shelf.0[2] * s2;
            s2 = s1;
            s1 = w;
            let w = y - hp.1[0] * h1 - hp.1[1] * h2;
            let z = w - 2.0 * h1 + h2;
            h2 = h1;
            h1 = w;
            *o += weight * z * z;
        }
    }
    out
}

/// Gated integrated loudness (BS.1770-4: 400 ms blocks every 100 ms, the
/// -70 LUFS absolute gate, then the -10 LU relative one) of K-weighted
/// `power`, each frame scaled by `gain(frame)` squared. -inf when nothing
/// passes the gate.
pub fn gated(power: &[f64], rate: u32, gain: impl Fn(usize) -> f64) -> f64 {
    let hop = (rate as usize / 10).max(1);
    let segs: Vec<f64> = power.chunks_exact(hop).enumerate().map(|(k, c)| c.iter().enumerate().map(|(j, p)| p * gain(k * hop + j).powi(2)).sum()).collect();
    let blocks: Vec<f64> = segs.windows(4).map(|w| w.iter().sum::<f64>() / (4 * hop) as f64).collect();
    let lufs = |e: f64| -0.691 + 10.0 * e.log10();
    let pass: Vec<f64> = blocks.into_iter().filter(|&e| lufs(e) > -70.0).collect();
    if pass.is_empty() {
        return f64::NEG_INFINITY;
    }
    let gate = lufs(pass.iter().sum::<f64>() / pass.len() as f64) - 10.0;
    let kept: Vec<f64> = pass.into_iter().filter(|&e| lufs(e) > gate).collect();
    if kept.is_empty() {
        return f64::NEG_INFINITY;
    }
    lufs(kept.iter().sum::<f64>() / kept.len() as f64)
}

/// Brings `mix` to `lufs` with every true peak under `ceiling_dbtp` (never
/// above 0 dBTP). `None`: the song is silent. Measured as played: the
/// song, or the loop as it repeats (`loop_`, frames).
///
/// The gain is searched with `gated` on the K-weighted mix times the curve
/// (fast: no filtering per try), then the result is measured with ebur128
/// and the search corrected by the difference.
pub fn level(mix: &[f32], rate: u32, channels: u16, loop_: Option<(usize, usize)>, lufs: f64, ceiling_dbtp: f64) -> Result<Option<Leveled>, String> {
    level_capped(mix, rate, channels, loop_, lufs, ceiling_dbtp, MAX_LIMIT_DB)
}

/// `level` with the limiter's cap `max_limit_db` (the export uses
/// `MAX_LIMIT_DB`; a listening pack compares other caps).
pub fn level_capped(mix: &[f32], rate: u32, channels: u16, loop_: Option<(usize, usize)>, lufs: f64, ceiling_dbtp: f64, max_limit_db: f64) -> Result<Option<Leveled>, String> {
    let ch = channels.max(1) as usize;
    let played = as_played(mix, rate, channels, loop_);
    let l0 = integrated(&played, rate, channels)?;
    if !l0.is_finite() {
        return Ok(None);
    }
    let power = k_power(&played, rate, channels);
    drop(played);
    // A played frame's frame in the file.
    let at = |m: usize| match loop_ {
        None => m,
        Some((a, b)) => a + m % (b - a).max(1),
    };
    let ceiling_dbtp = ceiling_dbtp.min(0.0);
    let peaks = frame_peaks(mix, channels, loop_);
    let pmax_db = 20.0 * (peaks.iter().fold(0f32, |a, &v| a.max(v)) as f64).max(1e-12).log10();
    let mut aim = ceiling_dbtp - MARGIN_DB;
    let mut best: Option<Leveled> = None;
    for _ in 0..4 {
        let ceiling = 10f64.powf(aim / 20.0);
        // The estimate's error against ebur128, corrected each round.
        let mut bias = 0.0;
        // The limiter's deepest cut is the gain over the ceiling at the
        // loudest peak: the cap is a most for the gain.
        let g_max = aim - pmax_db + max_limit_db;
        let mut g = (lufs - l0).min(g_max);
        let mut capped = false;
        let mut result = None;
        for _ in 0..4 {
            // The gain that reaches the target through the limiter: a
            // secant search (the limiter gives back less than the gain adds).
            let want = lufs - bias;
            let mut prev: Option<(f64, f64)> = None;
            let mut lim = Vec::new();
            for _ in 0..24 {
                lim = limit_curve(&peaks, 10f64.powf(g / 20.0), ceiling, rate, loop_);
                let gl = 10f64.powf(g / 20.0);
                let l = gated(&power, rate, |m| gl * lim[at(m)] as f64);
                let err = want - l;
                if err.abs() <= AIM_LU / 4.0 || !l.is_finite() {
                    break;
                }
                // Short of the target with the limiter at its most.
                if err > 0.0 && g >= g_max - 1e-9 {
                    capped = true;
                    break;
                }
                let slope = match prev {
                    Some((pg, pl)) if (g - pg).abs() > 1e-9 => ((l - pl) / (g - pg)).clamp(0.05, 1.0),
                    _ => 1.0,
                };
                prev = Some((g, l));
                g = (g + (err / slope).clamp(-24.0, 24.0)).min(g_max);
            }
            let gl = 10f64.powf(g / 20.0) as f32;
            let curve: Vec<f32> = lim.iter().map(|v| v * gl).collect();
            let y: Vec<f32> = mix.iter().enumerate().map(|(i, v)| v * curve[i / ch]).collect();
            let l = integrated(&as_played(&y, rate, channels, loop_), rate, channels)?;
            let low = lim.iter().fold(1f32, |a, &v| a.min(v)) as f64;
            let est = gated(&power, rate, |m| gl as f64 * lim[at(m)] as f64);
            bias = l - est;
            let near = (l - lufs).abs() <= AIM_LU;
            result = Some((g, curve, y, l, -20.0 * low.max(1e-12).log10()));
            if near || !l.is_finite() || (capped && l < lufs) {
                break;
            }
            capped = false;
        }
        let (g, curve, y, l, limited_db) = result.expect("one pass");
        let capped = capped && lufs - l > AIM_LU;
        // The limiter's own detector checks the result; ebur128's (another
        // interpolator) is the tests' check (tests/loudness_targets.rs).
        let tp = true_peak_db(&y, channels, loop_);
        let done = Leveled { curve, outcome: Outcome { gain_db: g, limited_db, lufs: l, true_peak: tp, capped } };
        if tp <= ceiling_dbtp - 0.01 {
            return Ok(Some(done));
        }
        // A meter read a peak over: aim lower by that much and again.
        aim -= tp - (ceiling_dbtp - 0.01) + 0.01;
        best = Some(done);
    }
    Ok(best)
}
