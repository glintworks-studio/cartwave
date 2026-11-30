//! The Draw Mode key (Live 12 manual 26.6.2, 42.25): a tap toggles Draw Mode;
//! holding it changes the mode only until it is released.
//!
//! Ours, where the manual says nothing: what makes a press a hold is
//! `HOLD` passing, or a mouse gesture made while it is down, whichever comes
//! first. Holding it while Draw Mode is on turns it off until the release.

use std::time::{Duration, Instant};

use crate::state::PianoState;

/// A press at least this long is a hold.
pub const HOLD: Duration = Duration::from_millis(400);

/// The key while it is down.
#[derive(Clone, Copy, Debug, Default)]
pub struct DrawHold(Option<Down>);

#[derive(Clone, Copy, Debug)]
struct Down {
    at: Instant,
    /// Draw Mode before the press.
    was: bool,
    /// A gesture was made while the key was down.
    used: bool,
}

impl DrawHold {
    /// The key came down, or repeats. Returns whether Draw Mode changed.
    pub fn press(&mut self, p: &mut PianoState, now: Instant) -> bool {
        let _ = now;
        p.draw = !p.draw;
        true
    }

    /// A mouse gesture began.
    pub fn gesture(&mut self) {}

    /// The key came up. Returns whether Draw Mode changed.
    pub fn release(&mut self, p: &mut PianoState, now: Instant) -> bool {
        let _ = (p, now);
        false
    }

    /// The window lost the keyboard: the release will never be seen.
    pub fn focus_lost(&mut self, p: &mut PianoState) -> bool {
        let _ = p;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    fn start(draw: bool) -> (DrawHold, PianoState, Instant) {
        (DrawHold::default(), PianoState { draw, ..Default::default() }, Instant::now())
    }

    #[test]
    fn a_tap_toggles() {
        for was in [false, true] {
            let (mut h, mut p, t) = start(was);
            h.press(&mut p, t);
            assert_eq!(p.draw, !was, "at once");
            h.release(&mut p, at(t, 100));
            assert_eq!(p.draw, !was, "and it stays");
        }
    }

    /// Manual 26.6.2: held, the mode lasts until the release. A held key
    /// repeats (every 33 ms here): the repeats change nothing.
    #[test]
    fn a_hold_returns_on_release() {
        for was in [false, true] {
            let (mut h, mut p, t) = start(was);
            h.press(&mut p, t);
            for k in 0..31 {
                assert!(!h.press(&mut p, at(t, 250 + 33 * k)), "repeat {k}");
                assert_eq!(p.draw, !was, "repeat {k}");
            }
            assert!(h.release(&mut p, at(t, 1300)));
            assert_eq!(p.draw, was);
        }
    }

    #[test]
    fn the_hold_time_is_the_border() {
        for (ms, stays) in [(399, true), (400, false)] {
            let (mut h, mut p, t) = start(false);
            h.press(&mut p, t);
            h.release(&mut p, at(t, ms));
            assert_eq!(p.draw, stays, "{ms} ms");
        }
    }

    /// Drawing while the key is down makes it a hold, however short.
    #[test]
    fn a_gesture_makes_it_a_hold() {
        let (mut h, mut p, t) = start(false);
        h.press(&mut p, t);
        h.gesture();
        h.release(&mut p, at(t, 150));
        assert!(!p.draw);
        // One made before the press doesn't.
        h.gesture();
        h.press(&mut p, at(t, 500));
        h.release(&mut p, at(t, 600));
        assert!(p.draw);
    }

    #[test]
    fn losing_the_window_ends_the_hold() {
        let (mut h, mut p, t) = start(false);
        h.press(&mut p, t);
        assert!(h.focus_lost(&mut p));
        assert!(!p.draw);
        assert!(!h.release(&mut p, at(t, 900)), "a late release does nothing");
        h.press(&mut p, at(t, 1000));
        h.release(&mut p, at(t, 1100));
        assert!(p.draw, "the next tap works");
    }

    #[test]
    fn a_release_without_a_press_does_nothing() {
        let (mut h, mut p, t) = start(true);
        assert!(!h.release(&mut p, t) && !h.focus_lost(&mut p) && p.draw);
    }
}
