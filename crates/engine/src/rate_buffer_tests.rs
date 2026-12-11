//! LX2: the buffer size falls back when the output won't run the one asked
//! for (ALSA refuses a size outside the period range; the PipeWire plug-in
//! takes 16 frames and never calls back), and the rate fallback still works
//! on top of it.

use super::{buffers, open, open_buffered, Output};
use std::cell::RefCell;

#[test]
fn the_sizes_to_try() {
    // The device default needs nothing else.
    assert_eq!(buffers(None, Some((32, 4096))), [None]);
    assert_eq!(buffers(None, None), [None]);
    // A size it takes: that one, then the default.
    assert_eq!(buffers(Some(256), Some((32, 4096))), [Some(256), None]);
    // Unknown range: the size, then the default.
    assert_eq!(buffers(Some(256), None), [Some(256), None]);
    // Outside the range: the nearest edge before the default.
    assert_eq!(buffers(Some(16), Some((32, 4096))), [Some(16), Some(32), None]);
    assert_eq!(buffers(Some(8192), Some((32, 4096))), [Some(8192), Some(4096), None]);
    // A range reported upside down is read as its lower edge.
    assert_eq!(buffers(Some(64), Some((128, 0))), [Some(64), Some(128), None]);
}

#[test]
fn the_first_size_that_opens_wins() {
    let tried = RefCell::new(Vec::new());
    let r = open_buffered(&[Some(16), Some(32), None], |b| {
        tried.borrow_mut().push(b);
        if b == Some(16) { Err("never called back at 16 frames".to_string()) } else { Ok(b) }
    });
    assert_eq!(r, Ok((Some(32), Some(32))));
    assert_eq!(tried.into_inner(), [Some(16), Some(32)]);
}

#[test]
fn when_nothing_opens_the_reason_is_the_wanted_sizes() {
    let r = open_buffered(&[Some(128), None], |b| Err::<(), _>(format!("busy at {b:?}")));
    assert_eq!(r, Err("busy at Some(128)".into()));
    assert_eq!(open_buffered::<()>(&[], |_| unreachable!()), Err("no buffer size to open with".into()));
}

/// An ALSA-like output: rates in `rates`, periods in `periods`; a size it
/// accepts but never runs (`stuck`) fails like the host's first-callback
/// check does.
struct Alsa {
    rates: Vec<u32>,
    periods: (u32, u32),
    stuck: Option<u32>,
    wanted: Option<u32>,
    opened: RefCell<Vec<(u32, Option<u32>)>>,
}

impl Output for Alsa {
    type Stream = Option<u32>;
    fn ranges(&self) -> Vec<(u32, u32)> {
        self.rates.iter().map(|&r| (r, r)).collect()
    }
    fn current(&self) -> u32 {
        self.rates[0]
    }
    fn open(&self, rate: u32) -> Result<Option<u32>, String> {
        let take = |b: Option<u32>| {
            self.opened.borrow_mut().push((rate, b));
            if !self.rates.contains(&rate) {
                return Err(format!("Sample rate {rate} Hz is not supported"));
            }
            match b {
                Some(n) if !(self.periods.0..=self.periods.1).contains(&n) => Err(format!("Buffer size {n} is not in the supported range")),
                Some(n) if Some(n) == self.stuck => Err(format!("it opened at {n} frames but never asked for sound")),
                _ => Ok(b),
            }
        };
        open_buffered(&buffers(self.wanted, Some(self.periods)), take).map(|(s, _)| s)
    }
}

fn alsa(rates: &[u32], wanted: Option<u32>, stuck: Option<u32>) -> Alsa {
    Alsa { rates: rates.to_vec(), periods: (32, 4096), stuck, wanted, opened: RefCell::new(Vec::new()) }
}

/// The rate and the buffer: an HDMI-like output at 44.1 kHz only, asked for
/// 48 kHz and 16 frames, opens at 44.1 kHz and 32 frames.
#[test]
fn rate_and_buffer_fall_back_together() {
    let dev = alsa(&[44_100], Some(16), None);
    let mut set = Vec::new();
    assert_eq!(open(&dev, 48_000, |r| set.push(r)), Ok((Some(32), 44_100)));
    assert_eq!(set, [48_000, 44_100]);
    assert_eq!(dev.opened.into_inner(), [(48_000, Some(16)), (48_000, Some(32)), (48_000, None), (44_100, Some(16)), (44_100, Some(32))]);
}

/// A size that opens but never runs: the default plays instead.
#[test]
fn a_stuck_size_plays_at_the_default() {
    let dev = alsa(&[48_000], Some(16), Some(16));
    // 16 is inside this output's range, so no nearer size: straight to the default.
    let dev = Alsa { periods: (16, 4096), ..dev };
    assert_eq!(open(&dev, 48_000, |_| ()), Ok((None, 48_000)));
    assert_eq!(dev.opened.into_inner(), [(48_000, Some(16)), (48_000, None)]);
}

/// A size it runs: opened once, as before.
#[test]
fn a_size_it_runs_opens_once() {
    let dev = alsa(&[48_000], Some(256), None);
    assert_eq!(open(&dev, 48_000, |_| ()), Ok((Some(256), 48_000)));
    assert_eq!(dev.opened.into_inner(), [(48_000, Some(256))]);
}
