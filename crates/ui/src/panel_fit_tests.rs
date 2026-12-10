//! MS13: a short window's rows follow the bottom panel (open: four fit above
//! it; closed: their own height), but only once the panel has stayed so for a
//! double-click's time with no mouse button held, so the lanes never move
//! between the two clicks of a double-click (MS9/F18).

use std::time::{Duration, Instant};

use crate::inspector_h;
use crate::state::{PanelFit, FIT_ROWS, ROW_HAIRLINE, ROW_H_MIN};
use crate::theme::tokens::{DEVICE_H, DEVICE_PANE_GIVE_TOP, DEVICE_PANE_H};

const DBL: Duration = Duration::from_millis(500);

#[test]
fn the_first_frame_fits_to_the_panel_at_once() {
    let t = Instant::now();
    assert!(PanelFit::default().step(true, false, t, DBL));
    assert!(!PanelFit::default().step(false, false, t, DBL));
}

#[test]
fn opening_waits_a_double_click_then_fits() {
    let t = Instant::now();
    let mut f = PanelFit::default();
    assert!(!f.step(false, false, t, DBL));
    // The click that opens the panel: the rows stay as they were.
    assert!(!f.step(true, false, t, DBL));
    assert!(f.waiting());
    assert!(
        !f.step(true, false, t + Duration::from_millis(499), DBL),
        "within the double-click time"
    );
    assert!(
        f.step(true, false, t + DBL, DBL),
        "a double-click's time later: open"
    );
    assert!(!f.waiting());
}

#[test]
fn closing_waits_too() {
    let t = Instant::now();
    let mut f = PanelFit::default();
    f.step(true, false, t, DBL);
    assert!(
        f.step(false, false, t, DBL),
        "just closed: still fitted to the open panel"
    );
    assert!(!f.step(false, false, t + DBL, DBL), "then their own height");
}

#[test]
fn a_held_button_or_a_new_press_keeps_the_rows_still() {
    let t = Instant::now();
    let mut f = PanelFit::default();
    f.step(false, false, t, DBL);
    f.step(true, true, t, DBL);
    // Held for a second (a clip dragged after the click that opened the panel).
    assert!(!f.step(true, true, t + Duration::from_secs(1), DBL));
    // Released: a double-click's time from the last frame it was held.
    assert!(!f.step(true, false, t + Duration::from_millis(1400), DBL));
    assert!(f.step(true, false, t + Duration::from_millis(1500), DBL));
    // A press while waiting restarts the wait from it.
    f.step(false, false, t + Duration::from_secs(2), DBL);
    f.press(t + Duration::from_millis(2400), DBL);
    assert!(
        f.step(false, false, t + Duration::from_millis(2600), DBL),
        "the press at 2.4 s may start a double-click"
    );
    assert!(!f.step(false, false, t + Duration::from_millis(2900), DBL));
}

#[test]
fn a_press_with_nothing_waiting_changes_nothing() {
    let t = Instant::now();
    let mut f = PanelFit::default();
    f.step(true, false, t, DBL);
    f.press(t, DBL);
    assert!(!f.waiting());
    assert!(f.step(true, false, t, DBL));
}

#[test]
fn open_and_closed_again_within_the_wait_never_moves_the_rows() {
    let t = Instant::now();
    let mut f = PanelFit::default();
    f.step(false, false, t, DBL);
    f.step(true, false, t, DBL);
    assert!(!f.step(false, false, t + Duration::from_millis(200), DBL));
    assert!(!f.step(false, false, t + Duration::from_millis(800), DBL));
    assert!(!f.waiting());
}

/// MS13 (b): what the lanes and the panel share in the smallest window the app
/// allows (720 px below the 28 px menu bar, the Overview on): 439 px.
const SMALLEST_ROOM: f32 = 439.0;

#[test]
fn the_smallest_window_gives_four_smallest_rows_room() {
    let least = FIT_ROWS as f32 * (ROW_H_MIN + ROW_HAIRLINE);
    for room in [SMALLEST_ROOM, SMALLEST_ROOM + 2.0, SMALLEST_ROOM + 4.0] {
        let h = inspector_h(room);
        assert!(room - h >= least, "room {room}: lanes {} px, four rows of {ROW_H_MIN} need {least}", room - h);
        assert!(h >= DEVICE_H + 12.0 - DEVICE_PANE_GIVE_TOP, "room {room}: the device box and 4 px above it stay: {h}");
        assert_eq!(room - h, least, "room {room}: the panel gives exactly what the rows lack");
    }
    // Once the rows have their 100 px the panel keeps its top padding (MS10's panel).
    assert_eq!(inspector_h(SMALLEST_ROOM + 5.0), DEVICE_PANE_H - 12.0);
}

#[test]
fn the_top_padding_is_given_only_when_it_gets_four_rows_in() {
    // 400 px (no window is this short): 8 px more wouldn't fit four rows, so the panel keeps it.
    assert_eq!(inspector_h(400.0), DEVICE_PANE_H - 12.0);
}
