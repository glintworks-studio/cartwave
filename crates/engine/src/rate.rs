//! Which sample rate a stream opens at: the wanted one, or, on an output that
//! doesn't have it (most Bluetooth speakers only run at 44.1 kHz), one it has.
//! The engine then runs at the output's rate; nothing is resampled.
//! Host thread only, with no stream running.

#![cfg_attr(not(test), allow(dead_code))] // until the host uses it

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
    set_rate(wanted);
    dev.open(wanted).map(|s| (s, wanted))
}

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

    /// A song: half a second in, a held A3 on the first pulse (120 bpm).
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
        (out.iter().step_by(2).copied().collect(), shared.driver_ticks.load(Ordering::Relaxed) as u64)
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
}
