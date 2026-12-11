//! Which sample rate a stream opens at: the wanted one, or, on an output that
//! doesn't have it (most Bluetooth speakers only run at 44.1 kHz), one it has.
//! The engine then runs at the output's rate; nothing is resampled.
//! Host thread only, with no stream running.

/// An output device, as far as choosing its rate goes (the tests fake it).
pub(crate) trait Output {
    type Stream;
    /// The rate ranges it supports (empty: unknown).
    fn ranges(&self) -> Vec<(u32, u32)>;
    /// The rate it runs at now.
    fn current(&self) -> u32;
    fn open(&self, rate: u32) -> Result<Self::Stream, String>;
}

/// Opens `dev` at `wanted`. `set_rate` gives the engine the rate before each
/// attempt (a stream may call back as soon as it exists).
pub(crate) fn open<D: Output>(dev: &D, wanted: u32, mut set_rate: impl FnMut(u32)) -> Result<(D::Stream, u32), String> {
    // Always tried first, so an output that has the rate is opened as ever.
    set_rate(wanted);
    let e = match dev.open(wanted) {
        Ok(s) => return Ok((s, wanted)),
        Err(e) => e,
    };
    let ranges = dev.ranges();
    if ranges.is_empty() || ranges.iter().any(|&(a, b)| (a..=b).contains(&wanted)) {
        // Not the rate's fault (or unknown): the reason as it is.
        return Err(e);
    }
    let Some(rate) = choose(&ranges, dev.current(), wanted) else {
        let list: Vec<_> = ranges.iter().map(|&(a, b)| if a == b { khz(a) } else { format!("{} to {}", khz(a), khz(b)) }).collect();
        return Err(format!("it only runs at {}; at least {} is needed", list.join(", "), khz(MIN_RATE)));
    };
    set_rate(rate);
    dev.open(rate)
        .map(|s| (s, rate))
        .map_err(|e| format!("it doesn't run at {}, and opening it at {} failed ({e})", khz(wanted), khz(rate)))
}

/// The output stage's 14 kHz low-pass needs a rate above 28 kHz.
const MIN_RATE: u32 = 32_000;

/// The rate it runs at now (the hardware isn't switched), else the nearest.
fn choose(ranges: &[(u32, u32)], current: u32, wanted: u32) -> Option<u32> {
    let usable = || ranges.iter().filter(|r| r.1 >= MIN_RATE).map(|&(a, b)| (a.max(MIN_RATE), b));
    if usable().any(|(a, b)| (a..=b).contains(&current)) {
        return Some(current);
    }
    usable().map(|(a, b)| wanted.clamp(a, b)).min_by_key(|r| r.abs_diff(wanted))
}

/// "48 kHz", "44.1 kHz".
pub fn khz(hz: u32) -> String {
    format!("{} kHz", hz as f64 / 1000.0)
}

/// The buffer sizes to open with, in order (`None` = the output's own
/// default): the wanted one; when the output says which sizes it takes and
/// that isn't one of them, the nearest that is; then its default. ALSA
/// refuses a size outside the device's period range, and the PipeWire plug-in
/// can accept one its graph never runs (16 frames: no callback, ever).
pub(crate) fn buffers(wanted: Option<u32>, takes: Option<(u32, u32)>) -> Vec<Option<u32>> {
    let mut v = vec![wanted];
    if let Some(n) = wanted {
        if let Some((a, b)) = takes {
            let near = n.clamp(a, b.max(a));
            if near != n {
                v.push(Some(near));
            }
        }
        v.push(None);
    }
    v
}

/// Opens with the first of `sizes` that works: the stream and its size. If
/// none does, the first size's reason (the one the person asked for).
pub(crate) fn open_buffered<S>(sizes: &[Option<u32>], mut open: impl FnMut(Option<u32>) -> Result<S, String>) -> Result<(S, Option<u32>), String> {
    let mut first = None;
    for &b in sizes {
        match open(b) {
            Ok(s) => return Ok((s, b)),
            Err(e) => {
                first.get_or_insert(e);
            }
        }
    }
    Err(first.unwrap_or_else(|| "no buffer size to open with".into()))
}

#[cfg(test)]
#[path = "rate_buffer_tests.rs"]
mod buffer_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::core::Core;
    use crate::shared::Shared;
    use crate::song::{ClipInput, SongSnapshot};
    use crate::Mixdown;
    use std::cell::RefCell;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Instant;

    /// An output like CoreAudio's: opens only at a rate in its ranges.
    #[derive(Default)]
    struct Fake {
        ranges: Vec<(u32, u32)>,
        current: u32,
        /// Every open fails with this (held by another app, unplugged, ...).
        broken: Option<&'static str>,
        opened: RefCell<Vec<u32>>,
    }

    impl Fake {
        fn new(rates: &[u32], current: u32) -> Self {
            Self { ranges: rates.iter().map(|&r| (r, r)).collect(), current, ..Self::default() }
        }
        fn opened(&self) -> Vec<u32> {
            self.opened.borrow().clone()
        }
    }

    impl Output for Fake {
        type Stream = ();
        fn ranges(&self) -> Vec<(u32, u32)> {
            self.ranges.clone()
        }
        fn current(&self) -> u32 {
            self.current
        }
        fn open(&self, rate: u32) -> Result<(), String> {
            self.opened.borrow_mut().push(rate);
            match self.broken {
                Some(e) => Err(e.into()),
                None if self.ranges.iter().any(|&(a, b)| (a..=b).contains(&rate)) => Ok(()),
                None => Err(format!("Sample rate {rate} Hz is not supported")),
            }
        }
    }

    fn core(rate: u32) -> (Box<Core>, rtrb::Producer<Command>, rtrb::Consumer<crate::core::Garbage>, Arc<Shared>) {
        let (tx, rx) = rtrb::RingBuffer::new(64);
        let (gtx, grx) = rtrb::RingBuffer::new(8);
        let shared = Arc::new(Shared::default());
        (Core::new(rate, rx, gtx, shared.clone(), Instant::now()), tx, grx, shared)
    }

    /// What `open` leaves the core's rate at, and its result.
    fn open_core(dev: &Fake, wanted: u32, c: &mut Core) -> Result<u32, String> {
        open(dev, wanted, |r| c.set_sample_rate(r)).map(|(_, r)| r)
    }

    /// The ticket: 44.1 kHz only, 48 kHz wanted.
    #[test]
    fn an_output_without_the_wanted_rate_opens_at_its_own() {
        let dev = Fake::new(&[44_100], 44_100);
        let (mut c, ..) = core(48_000);
        assert_eq!(open_core(&dev, 48_000, &mut c), Ok(44_100));
        assert_eq!(c.sample_rate(), 44_100, "the engine runs at the stream's rate");
        assert_eq!(dev.opened().last(), Some(&44_100));
    }

    /// An output with 48 kHz: one attempt, at 48 kHz, whatever it runs at now.
    #[test]
    fn an_output_with_the_wanted_rate_is_opened_as_before() {
        for current in [44_100, 48_000, 96_000] {
            let dev = Fake::new(&[44_100, 48_000, 96_000], current);
            let mut set = Vec::new();
            assert_eq!(open(&dev, 48_000, |r| set.push(r)), Ok(((), 48_000)));
            assert_eq!((dev.opened(), set), (vec![48_000], vec![48_000]));
        }
        let dev = Fake { ranges: vec![(8_000, 192_000)], ..Fake::default() };
        assert_eq!(open(&dev, 48_000, |_| ()), Ok(((), 48_000)), "a continuous range");
    }

    /// A failure that isn't the rate's keeps its own reason and changes nothing.
    #[test]
    fn another_failure_is_not_blamed_on_the_rate() {
        for ranges in [vec![(48_000, 48_000)], vec![]] {
            let dev = Fake { ranges, current: 48_000, broken: Some("busy"), ..Fake::default() };
            assert_eq!(open(&dev, 48_000, |_| ()), Err("busy".into()));
            assert_eq!(dev.opened(), [48_000]);
        }
    }

    /// The reasons the status bar shows: true, and with the rates in them.
    #[test]
    fn the_reason_names_the_rates() {
        let dev = Fake { broken: Some("busy"), ..Fake::new(&[44_100], 44_100) };
        assert_eq!(open(&dev, 48_000, |_| ()), Err("it doesn't run at 48 kHz, and opening it at 44.1 kHz failed (busy)".into()));
        // Below 32 kHz the output stage's 14 kHz low-pass can't be made.
        let headset = Fake::new(&[8_000, 16_000], 16_000);
        assert_eq!(open(&headset, 48_000, |_| ()), Err("it only runs at 8 kHz, 16 kHz; at least 32 kHz is needed".into()));
        assert_eq!(headset.opened(), [48_000]);
    }

    /// The rate it runs at now if that will do, else the nearest it has.
    #[test]
    fn which_rate() {
        for (rates, current, want) in [
            (&[44_100u32, 96_000][..], 96_000, 96_000),
            (&[44_100, 96_000][..], 0, 44_100),
            (&[16_000, 88_200][..], 16_000, 88_200),
        ] {
            assert_eq!(open(&Fake::new(rates, current), 48_000, |_| ()), Ok(((), want)), "{rates:?} {current}");
        }
    }

    /// The device changes: 48 kHz, then 44.1 only, then 48 kHz again.
    #[test]
    fn the_wanted_rate_comes_back_with_the_device() {
        let (mut c, ..) = core(48_000);
        let (m2, gs3) = (Fake::new(&[44_100, 48_000], 48_000), Fake::new(&[44_100], 44_100));
        for (dev, want) in [(&m2, 48_000), (&gs3, 44_100), (&gs3, 44_100), (&m2, 48_000)] {
            assert_eq!(open_core(dev, 48_000, &mut c), Ok(want));
            assert_eq!(c.sample_rate(), want);
        }
    }

    // ───────────── the sound at the output's rate ─────────────

    /// A song: a beat in, a held A3 on the first pulse (at the player's 150 bpm).
    fn song() -> SongSnapshot {
        let notes = [(960, 7680, 57u8, None)];
        SongSnapshot::build([ClipInput { lane: 0, start: 0, len: 9600, inst: chip::instrument::NONE, notes: &notes }], 1)
    }

    /// `secs` of the song's left channel from a core as `open` leaves it, and
    /// the frame ticks run. `process` runs under the allocation checker.
    fn render(dev: &Fake, secs: f64) -> (Vec<f32>, u64) {
        let (mut c, mut tx, _grx, shared) = core(48_000);
        let rate = open_core(dev, 48_000, &mut c).unwrap();
        tx.push(Command::Song(Box::new(song()))).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        let mut out = vec![0f32; 2 * (secs * rate as f64) as usize];
        for b in out.chunks_mut(2 * 512) {
            c.process(b, 2, 30_000_000);
        }
        (out.iter().step_by(2).copied().collect(), shared.driver_ticks.load(Ordering::Relaxed))
    }

    fn offline(rate: f64, secs: f64) -> Vec<f32> {
        let mut m = Mixdown::new(rate);
        m.player.play();
        let mut out = vec![0f32; (secs * rate) as usize];
        let s = song();
        for b in out.chunks_mut(512) {
            m.render(&s, b);
        }
        out
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
    }

    /// Power of the component at `hz` (a windowed single-bin transform).
    fn bin(x: &[f32], hz: f64, rate: f64) -> f64 {
        let w = std::f64::consts::TAU / rate * hz;
        let n = x.len() as f64;
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let win = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
            re += v as f64 * win * (w * i as f64).cos();
            im += v as f64 * win * (w * i as f64).sin();
        }
        re * re + im * im
    }

    /// The fundamental near `near`, to 0.01 Hz.
    fn pitch(x: &[f32], near: f64, rate: f64) -> f64 {
        (-300..=300).map(|k| near + k as f64 * 0.01).max_by(|a, b| bin(x, *a, rate).total_cmp(&bin(x, *b, rate))).unwrap()
    }

    /// The null test: what the device gets is exactly the offline render at
    /// its rate, on a 48 kHz output and on a 44.1 kHz one.
    #[test]
    fn the_stream_is_the_offline_render_bit_for_bit() {
        for rate in [48_000, 44_100] {
            let (got, _) = render(&Fake::new(&[rate], rate), 2.0);
            let want = offline(rate as f64, 2.0);
            assert!(want.iter().any(|&v| v != 0.0));
            assert_eq!(got.len(), want.len());
            assert!(got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()), "{rate}");
        }
    }

    /// 44.1 kHz against 48 kHz: the same pitch, onset, level and frame tick.
    #[test]
    fn a_44k1_output_sounds_the_same() {
        let ((a, ta), (b, tb)) = (render(&Fake::new(&[48_000], 48_000), 2.0), render(&Fake::new(&[44_100], 44_100), 2.0));
        let (pa, pb) = (pitch(&a[48_000..], 220.0, 48_000.0), pitch(&b[44_100..], 220.0, 44_100.0));
        let onset = |x: &[f32], r: f64| x.iter().position(|v| v.abs() > 0.02).unwrap() as f64 / r;
        let (oa, ob) = (onset(&a, 48_000.0), onset(&b, 44_100.0));
        let level = 20.0 * (rms(&b[44_100..]) / rms(&a[48_000..])).log10();
        println!("pitch {pa:.2} / {pb:.2} Hz, onset {:.4} / {:.4} ms, level {level:+.4} dB, frame ticks {ta} / {tb}", oa * 1e3, ob * 1e3);
        assert!((pa - pb).abs() < 0.015, "pitch {pa} {pb}");
        assert!((oa - ob).abs() < 1.0e-4, "onset {oa} {ob}");
        assert!(level.abs() < 0.1, "level {level}");
        assert_eq!(ta, tb, "the 60 Hz frame tick");
    }

    /// The output changes to one at 44.1 kHz while a studio chord (panned) and
    /// the console play: both go on, in both channels, with no loud transient,
    /// and the limiter's ceiling and the position hold.
    #[test]
    fn a_change_to_44k1_while_studio_tracks_play() {
        use crate::studio::{StudioTrack, TrackCtl};
        let mut m = Mixdown::new(48_000.0);
        let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
        let ctl = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
        ctl.set_pan(25);
        m.adopt_rack(Box::new(crate::studio::Rack::new(vec![StudioTrack::new(7, chip::voice::VoiceKind::Pulse, ctl, 8, samples)])));
        let notes: Vec<_> = [48u8, 52, 55, 59].iter().map(|&p| (0, 96_000, p, None)).collect();
        let lane = crate::song::StudioLane::build(7, chip::instrument::NONE, [ClipInput { lane: 0, start: 0, len: 96_000, inst: chip::instrument::NONE, notes: &notes }]);
        let snap = song().with_studio(vec![lane]);
        m.player.play();
        let part = |m: &mut Mixdown, n: usize| {
            let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
            for (a, b) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
                m.render_stereo(&snap, a, b);
            }
            (l, r)
        };
        let peak = |x: &[f32]| x.iter().fold(0f32, |p, v| p.max(v.abs()));
        part(&mut m, 96_000);
        // The control: the same song and state, never switched.
        let mut same = m.clone();
        let before = part(&mut same, 96_000);
        let pos = m.player.position();
        m.set_sample_rate(44_100.0);
        assert_eq!(m.player.position(), pos);
        let after = part(&mut m, 88_200);
        for (b, a) in [(&before.0, &after.0), (&before.1, &after.1)] {
            let (b, control, first, rest) = (&b[48_000..], &b[..9_600], &a[..8_820], &a[44_100..]);
            let db = |x: f64, y: f64| 20.0 * (x / y).log10();
            println!("level {:+.3} dB; peak in the first 0.2 s: control {:.3}, switched {:.3}", db(rms(rest), rms(b)), peak(control), peak(first));
            assert!(db(rms(rest), rms(b)).abs() < 0.2);
            assert!(peak(first) < peak(control) * 1.5);
        }
    }

    /// An output without 48 kHz, then one with it: exactly the 48 kHz sound.
    #[test]
    fn going_through_44k1_leaves_48k_bit_identical() {
        let (mut c, mut tx, _grx, _) = core(48_000);
        assert_eq!(open_core(&Fake::new(&[44_100], 44_100), 48_000, &mut c), Ok(44_100));
        assert_eq!(open_core(&Fake::new(&[48_000], 48_000), 48_000, &mut c), Ok(48_000));
        tx.push(Command::Song(Box::new(song()))).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        let mut out = vec![0f32; 2 * 96_000];
        for b in out.chunks_mut(2 * 512) {
            c.process(b, 2, 30_000_000);
        }
        let got: Vec<f32> = out.iter().step_by(2).copied().collect();
        assert!(got == offline(48_000.0, 2.0));
    }

    // ───────────── pitch and time at 44.1 kHz, through the stream's path ─────────────

    /// A held note, then short ones at uneven times up to 19 s, so a clock
    /// that is slightly off shows as drift (ticks; 960 per beat, 120 bpm).
    const STARTS: [u32; 9] = [0, 8_160, 9_777, 12_000, 17_301, 23_040, 29_003, 33_333, 36_480];

    /// 20 s of them from a core as `open` leaves it, in buffers of `block`
    /// frames, on the console's first pulse or on a studio track.
    fn render_notes(rate: u32, studio: bool, block: usize) -> Vec<f32> {
        use crate::studio::{Rack, StudioTrack, TrackCtl};
        let (mut c, mut tx, _grx, _) = core(48_000);
        assert_eq!(open_core(&Fake::new(&[rate], rate), 48_000, &mut c), Ok(rate));
        c.stream_started();
        let notes: Vec<_> = STARTS.iter().map(|&s| (s, if s == 0 { 7_200 } else { 480 }, 57u8, None)).collect();
        let clip = || ClipInput { lane: 0, start: 0, len: 38_400, inst: chip::instrument::NONE, notes: &notes };
        let snap = if studio {
            let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
            let ctl = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
            let track = StudioTrack::new(7, chip::voice::VoiceKind::Pulse, ctl, 8, samples);
            tx.push(Command::Rack(Box::new(Rack::new(vec![track])))).ok().unwrap();
            let lane = crate::song::StudioLane::build(7, chip::instrument::NONE, [clip()]);
            SongSnapshot::build([], 1).with_studio(vec![lane])
        } else {
            SongSnapshot::build([clip()], 1)
        };
        tx.push(Command::Song(Box::new(snap))).ok().unwrap();
        tx.push(Command::Bpm(120.0)).ok().unwrap();
        tx.push(Command::LoopEnd(38_400.0)).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        let mut out = vec![0f32; 2 * 20 * rate as usize];
        for b in out.chunks_mut(2 * block) {
            c.process(b, 2, 30_000_000);
        }
        out.iter().step_by(2).copied().collect()
    }

    /// Where the notes start, in samples: the half-height crossing
    /// (interpolated) of each edge that comes after 60 ms without one.
    fn onsets(x: &[f32], rate: f64) -> Vec<f64> {
        let slope = |i: usize| (x[i] - x[i - 1]).abs();
        let thr = (1..x.len()).map(slope).fold(0f32, f32::max) * 0.25;
        let gap = (0.06 * rate) as usize;
        let (mut found, mut last) = (Vec::new(), None::<usize>);
        for i in 1..x.len() - 24 {
            if slope(i) <= thr {
                continue;
            }
            if last.is_none_or(|l| i - l > gap) {
                let half = 0.5 * (x[i.saturating_sub(16)] + x[i + 16]);
                let k = (i.saturating_sub(8)..i + 16).find(|&k| (x[k] - half) * (x[k + 1] - half) <= 0.0 && x[k] != x[k + 1]).unwrap();
                found.push(k as f64 + ((half - x[k]) / (x[k + 1] - x[k])) as f64);
            }
            last = Some(i);
        }
        found
    }

    fn cents(a: f64, b: f64) -> f64 {
        1200.0 * (a / b).log2()
    }

    /// The step kernel's delay: a fixed number of samples, so its time differs
    /// with the rate. The stream reports it as latency (the test below).
    const DELAY: f64 = chip::blep::DELAY as f64;

    /// How far each onset of `b` (at `rate_b`) is from the rate-scaled one of
    /// `a` (48 kHz), in samples, the kernel's delay taken off both first;
    /// both have every note.
    fn onset_errors(a: &[f32], b: &[f32], rate_b: f64) -> Vec<f64> {
        let (oa, ob) = (onsets(a, 48_000.0), onsets(b, rate_b));
        assert_eq!((oa.len(), ob.len()), (STARTS.len(), STARTS.len()), "each note found: {oa:?} {ob:?}");
        oa.iter().zip(&ob).map(|(a, b)| (b - DELAY) - (a - DELAY) * rate_b / 48_000.0).collect()
    }

    /// The delay taken off above is the one the stream reports, at its rate.
    #[test]
    fn the_kernels_delay_is_reported_at_the_streams_rate() {
        for rate in [48_000u32, 44_100] {
            let (mut c, _tx, _grx, shared) = core(48_000);
            assert_eq!(open_core(&Fake::new(&[rate], rate), 48_000, &mut c), Ok(rate));
            c.process(&mut [0f32; 2 * 512], 2, 30_000_000);
            let p = shared.position().unwrap();
            let delay = (p.latency_ns - 30_000_000) as f64 * rate as f64 / 1e9;
            assert_eq!(p.sample_rate, rate);
            assert!((delay - DELAY).abs() < 0.001, "{rate}: {delay} samples");
        }
    }

    fn worst(off: &[f64]) -> f64 {
        off.iter().fold(0f64, |m, v| m.max(v.abs()))
    }

    /// 44.1 kHz against 48 kHz, through the same path: a held note within 1
    /// cent (of the chip's own pitch too), every onset within 1 sample of the
    /// rate-scaled 48 kHz one with no drift, on a console and a studio track.
    #[test]
    fn at_44k1_notes_keep_their_pitch_and_time() {
        // The chip's A3: timer 507.
        let chip_hz = chip::tables::CPU_HZ_NTSC / (16.0 * 508.0);
        for studio in [false, true] {
            let a = render_notes(48_000, studio, 512);
            let pa = pitch(&a[48_000..96_000], 220.0, 48_000.0);
            // The usual buffer, 10 ms, and an uneven one.
            for block in [512, 441, 470] {
                let b = render_notes(44_100, studio, block);
                let pb = pitch(&b[44_100..88_200], 220.0, 44_100.0);
                let off = onset_errors(&a, &b, 44_100.0);
                println!(
                    "studio {studio}, {block} frames: {pa:.2} / {pb:.2} Hz ({:+.3} cents; from the chip's {:+.3}), onsets off by {off:.3?} samples ({:+.2} more with the delay left in)",
                    cents(pb, pa),
                    cents(pb, chip_hz),
                    DELAY * (1.0 - 44_100.0 / 48_000.0)
                );
                assert!(cents(pb, pa).abs() < 1.0, "pitch {pa} {pb}");
                assert!(cents(pb, chip_hz).abs() < 1.0, "pitch {pb}, the chip's {chip_hz}");
                assert!(worst(&off) < 1.0, "onsets {off:?}");
                let drift = off.last().unwrap() - off[0];
                assert!(drift.abs() < 0.5, "drift {drift} over 19 s");
            }
        }
    }

    /// The control: the measures above see an engine whose rate isn't the
    /// stream's, by 2 cents (44,151 Hz), and for time by 0.01 % (44,104 Hz).
    #[test]
    fn the_measures_see_a_wrong_rate() {
        let a = render_notes(48_000, false, 512);
        let b = render_notes(44_151, false, 512);
        let flat = cents(pitch(&b[44_100..88_200], 220.0, 44_100.0), chip::tables::CPU_HZ_NTSC / (16.0 * 508.0));
        let late = worst(&onset_errors(&a, &render_notes(44_104, false, 512), 44_100.0));
        println!("flat by {flat:.3} cents; onsets late by up to {late:.1} samples");
        assert!((flat + 2.0).abs() < 0.3, "{flat}");
        assert!(late > 50.0, "{late}");
    }
}
