//! Platform input conventions, kept in one place.
//!
//! | Action                                   | Windows / Linux      | macOS                |
//! |------------------------------------------|----------------------|----------------------|
//! | Command (select all, copy, undo, save…)  | Ctrl                 | Cmd                  |
//! | Duplicate while dragging (clips, notes)  | Ctrl                 | Option               |
//! | Bypass snap while dragging / drawing     | Alt                  | Cmd                  |
//! | Zoom with the wheel                      | Ctrl or Cmd          | Cmd or Ctrl          |
//! | Pan the arrangement (drag in the lanes)  | Ctrl+Alt             | Cmd+Option           |
//! | Track height (wheel over a track)        | Alt                  | Option               |
//! | Marquee in the piano roll                | Shift-drag           | Shift-drag           |
//! | Redo                                     | Ctrl+Shift+Z, Ctrl+Y | Cmd+Shift+Z, Cmd+Y   |
//!
//! The macOS column follows the common convention for DAWs on the Mac
//! (Option-drag copies, Cmd suspends the grid). Every shortcut in the app
//! goes through `command` / `duplicate_drag` / `bypass_snap` / `zoom_wheel`;
//! the full map is in PIANOROLL.md §2.

use vizia::prelude::Modifiers;

const MACOS: bool = cfg!(target_os = "macos");

/// The platform's command modifier: Cmd on macOS, Ctrl elsewhere.
pub fn command(m: &Modifiers) -> bool {
    if MACOS {
        m.logo()
    } else {
        m.ctrl()
    }
}

/// Dragging a clip with this held drags copies instead.
pub fn duplicate_drag(m: &Modifiers) -> bool {
    if MACOS {
        m.alt()
    } else {
        m.ctrl()
    }
}

/// Held while dragging (clips, playhead), positions aren't snapped to the grid.
pub fn bypass_snap(m: &Modifiers) -> bool {
    if MACOS {
        m.logo()
    } else {
        m.alt()
    }
}

/// Dragging in the arrangement's lanes with these held pans the view (Live's
/// Ctrl+Alt drag; Cmd+Option on macOS).
pub fn pan_drag(m: &Modifiers) -> bool {
    m.alt() && command(m)
}

/// Wheel with this held over a track (header or lane) changes its height.
pub fn height_wheel(m: &Modifiers) -> bool {
    m.alt()
}

/// Wheel with this held zooms the arrangement (either key, on every platform).
pub fn zoom_wheel(m: &Modifiers) -> bool {
    m.ctrl() || m.logo()
}

/// Turns wheel deltas into whole steps.
///
/// A mouse wheel notch is ±1 line, which gives one step, as before. Trackpads
/// (and smooth-scrolling mice) send many small fractional deltas per gesture;
/// stepping once per event made a single swipe jump many steps. The remainder
/// is kept between events.
#[derive(Default)]
pub struct WheelSteps {
    acc: f32,
}

impl WheelSteps {
    pub fn steps(&mut self, delta: f32) -> i32 {
        // A direction change starts a new gesture.
        if self.acc != 0.0 && self.acc.signum() != delta.signum() {
            self.acc = 0.0;
        }
        self.acc += delta;
        // Ten deltas of 0.1 add up to 0.99999994 in f32: within a hair of a
        // whole notch counts as one (BA24).
        let n = (self.acc + 1e-4 * self.acc.signum()).trunc();
        self.acc -= n;
        n as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live's pan gesture: Ctrl+Alt (Cmd+Option on macOS); either key alone
    /// keeps its own meaning (Alt bypasses the grid, Ctrl adds to a selection).
    #[test]
    fn pan_drag_needs_both_keys() {
        let cmd = if MACOS { Modifiers::SUPER } else { Modifiers::CTRL };
        assert!(pan_drag(&(cmd | Modifiers::ALT)));
        assert!(pan_drag(&(cmd | Modifiers::ALT | Modifiers::SHIFT)));
        assert!(!pan_drag(&cmd));
        assert!(!pan_drag(&Modifiers::ALT));
        assert!(!pan_drag(&Modifiers::empty()));
    }

    #[test]
    fn height_wheel_is_alt() {
        assert!(height_wheel(&Modifiers::ALT));
        assert!(!height_wheel(&Modifiers::empty()));
        assert!(!height_wheel(&Modifiers::SHIFT));
    }
}
