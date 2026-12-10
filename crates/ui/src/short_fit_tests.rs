//! MS11: in a window too short for four default rows above the open bottom
//! panel (a 1366x768 or 1280x800 laptop), the rows show shorter so Melody,
//! Harmony, Bass and Drums fit together; the heights the person chose are
//! kept for the file and the undo history.

use crate::history::Doc;
use crate::instruments::default_params;
use crate::state::{fit_row_h, short_window_cap, Arrangement, FIT_ROWS, LANE_H_NORMAL, ROW_H_DEFAULT, ROW_H_MIN, ROW_HAIRLINE};

fn song() -> Arrangement {
    crate::mock::demo_arrangement()
}

#[test]
fn a_tall_enough_window_has_no_cap() {
    assert_eq!(short_window_cap(FIT_ROWS as f32 * LANE_H_NORMAL), None);
    assert_eq!(short_window_cap(900.0), None);
}

#[test]
fn a_short_window_caps_rows_so_four_fit() {
    // The lanes above the open panel at 1280x800 (147 px) and 1366x768 (115 px).
    for (lanes_h, want) in [(147.0, 32.0), (115.0, ROW_H_MIN), (291.0, 68.0)] {
        let cap = short_window_cap(lanes_h).expect("short: a cap");
        assert_eq!(cap, want, "lanes {lanes_h}");
        assert_eq!(cap, fit_row_h(lanes_h, FIT_ROWS));
        assert!(FIT_ROWS as f32 * (cap + ROW_HAIRLINE) <= lanes_h, "four rows of {cap} fit {lanes_h}");
    }
}

#[test]
fn the_fit_shrinks_taller_rows_and_gives_them_back() {
    let mut a = song();
    a.lanes[1].height = 40.0;
    a.lanes[2].height = 120.0;
    assert!(a.fit_short(Some(48.0), &[]));
    assert_eq!(a.lanes[0].height, 48.0);
    assert_eq!(a.lanes[0].fit_from, Some(ROW_H_DEFAULT));
    assert_eq!(a.lanes[1].height, 40.0, "a row under the cap keeps its height");
    assert_eq!(a.lanes[1].fit_from, None);
    assert_eq!(a.lanes[2].chosen_h(), 120.0);
    assert!(a.lane_top(FIT_ROWS) <= 4.0 * 49.0);
    assert!(!a.needs_fit_short(Some(48.0), &[]), "fitted: nothing more to do");
    // A smaller cap, then the window grows again: the chosen heights come back.
    assert!(a.fit_short(Some(24.0), &[]));
    assert_eq!((a.lanes[2].height, a.lanes[2].fit_from), (24.0, Some(120.0)));
    assert!(a.fit_short(None, &[]));
    let back: Vec<f32> = a.lanes.iter().take(3).map(|l| l.height).collect();
    assert_eq!(back, vec![ROW_H_DEFAULT, 40.0, 120.0]);
    assert!(a.lanes.iter().all(|l| l.fit_from.is_none()));
}

#[test]
fn a_row_resized_by_hand_keeps_its_height() {
    let mut a = song();
    let id = a.lanes[0].id;
    a.fit_short(Some(32.0), &[id]);
    assert_eq!(a.lanes[0].height, ROW_H_DEFAULT, "kept: not fitted");
    assert_eq!(a.lanes[1].height, 32.0);
}

#[test]
fn the_fit_is_no_change_to_the_document() {
    let mut a = song();
    let before = Doc::of(&a, 120.0, default_params());
    a.fit_short(Some(24.0), &[]);
    assert!(a.lanes[0].height < ROW_H_DEFAULT, "setup: fitted");
    let after = Doc::of(&a, 120.0, default_params());
    assert!(after.same_as(&before), "the undo history and the file keep the chosen heights");
    assert!(before.matches(&a, 120.0, default_params(), Default::default()), "no undo step for a fit");
    // Undo writes the chosen heights back; the next fit shrinks them again.
    before.apply_to(&mut a);
    assert_eq!(a.lanes[0].height, ROW_H_DEFAULT);
    assert!(a.needs_fit_short(Some(24.0), &[]));
}
