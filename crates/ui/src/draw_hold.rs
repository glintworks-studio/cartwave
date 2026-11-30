//! The Draw Mode key (Live 12 manual 26.6.2, 42.25): a tap toggles Draw Mode;
//! holding it changes the mode only until it is released.
//!
//! Ours, where the manual says nothing: what makes a press a hold is
//! `HOLD` passing, or a mouse gesture made while it is down, whichever comes
//! first. Holding it while Draw Mode is on turns it off until the release.

use std::time::{Duration, Instant};

use vizia::prelude::*;

use crate::shortcuts::{self, Action, Ctx};
use crate::state::PianoState;
use crate::AppState;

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
        if self.0.is_some() {
            return false;
        }
        self.0 = Some(Down { at: now, was: p.draw, used: false });
        p.draw = !p.draw;
        true
    }

    /// A mouse gesture began.
    pub fn gesture(&mut self) {
        if let Some(d) = &mut self.0 {
            d.used = true;
        }
    }

    /// The key came up. Returns whether Draw Mode changed.
    pub fn release(&mut self, p: &mut PianoState, now: Instant) -> bool {
        match self.0.take() {
            Some(d) if d.used || now.duration_since(d.at) >= HOLD => back(p, d.was),
            _ => false,
        }
    }

    /// The window lost the keyboard: the release will never be seen.
    pub fn focus_lost(&mut self, p: &mut PianoState) -> bool {
        self.0.take().is_some_and(|d| back(p, d.was))
    }
}

/// Draw Mode as it was before the press. Returns whether that changed it.
fn back(p: &mut PianoState, was: bool) -> bool {
    std::mem::replace(&mut p.draw, was) != was
}

impl AppState {
    /// The Draw Mode key's own events. Returns whether `we` was one of them
    /// (the key coming down, or repeating): nothing else handles it.
    pub(crate) fn draw_key(&mut self, we: &WindowEvent, ctx: Ctx, mods: &Modifiers) -> bool {
        if !matches!(we, WindowEvent::KeyDown(..) | WindowEvent::KeyUp(..) | WindowEvent::WindowFocused(false)) {
            return false;
        }
        let is_key = |code: Code, mods: &Modifiers| shortcuts::lookup(code, mods, ctx) == Some(Action::DrawMode);
        let mut h = self.draw_hold;
        let mut changed = false;
        let now = Instant::now();
        let mut p = self.s.piano.with_untracked(|p| PianoState { draw: p.draw, ..Default::default() });
        let taken = match we {
            WindowEvent::KeyDown(code, _) if is_key(*code, mods) => {
                changed = h.press(&mut p, now);
                true
            }
            // The key alone: a modifier pressed while it was held (the bypass
            // key, say) must not hide its release.
            WindowEvent::KeyUp(code, _) if h.0.is_some() && shortcuts::get(Action::DrawMode).keys().iter().any(|c| c.code == *code) => {
                changed = h.release(&mut p, now);
                false
            }
            WindowEvent::WindowFocused(false) => {
                changed = h.focus_lost(&mut p);
                false
            }
            _ => false,
        };
        self.draw_hold = h;
        if changed {
            self.set_draw(p.draw);
        }
        taken
    }

    pub(crate) fn set_draw(&mut self, on: bool) {
        self.s.piano.update(|p| p.draw = on);
        self.set_status(if on { "Draw Mode on: a click in the piano roll draws a note." } else { "Draw Mode off: click selects, drag selects several, double-click adds or deletes a note." }.into());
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
