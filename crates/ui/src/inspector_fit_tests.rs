//! MS10 (the song's step 4.1): with the bottom panel open at the default
//! window, Melody, Bass and Drums (the first four track rows) fit above it
//! together. The panel gives up to its bottom padding for that; the device
//! box never shrinks.

use crate::inspector_h;
use crate::state::PIANO_PANE_DEFAULT;
use crate::theme::tokens::{DEVICE_H, DEVICE_PANE_GIVE, DEVICE_PANE_H};

/// What the lanes and the panel share at the default window (1440x920 plus
/// the in-window menu bar, the Overview on): measured in the song's 4.1 still,
/// lanes 212..495 (283 px) above a 356 px panel.
const DEFAULT_ROOM: f32 = 283.0 + 356.0;

#[test]
fn four_rows_fit_above_the_panel_at_the_default_window() {
    let h = inspector_h(DEFAULT_ROOM);
    assert!(DEFAULT_ROOM - h >= PIANO_PANE_DEFAULT, "lanes {} px, four rows need {PIANO_PANE_DEFAULT}", DEFAULT_ROOM - h);
    assert_eq!(h, 347.0, "9 px of the bottom padding, no more");
}

#[test]
fn a_tall_window_keeps_the_full_panel() {
    assert_eq!(inspector_h(1200.0), DEVICE_PANE_H);
    assert_eq!(inspector_h(DEVICE_PANE_H + PIANO_PANE_DEFAULT), DEVICE_PANE_H);
}

#[test]
fn a_short_window_never_cuts_the_device_box() {
    for room in [400.0, 600.0, 620.0, 640.0] {
        let h = inspector_h(room);
        assert_eq!(h, DEVICE_PANE_H - DEVICE_PANE_GIVE.min((PIANO_PANE_DEFAULT - (room - DEVICE_PANE_H)).ceil().max(0.0)));
        assert!(h >= DEVICE_H + 12.0, "room {room}: the panel {h} keeps the box and its top padding");
    }
}
