//! MS4 (F8): a click on the BPM (no drag) opens its field to type a tempo
//! in; a drag past the slop still changes the tempo (Live 3.1).

use super::*;

#[test]
fn a_press_within_the_slop_is_a_click() {
    assert_eq!(bpm_scrub(100.0, 100.0, 150.0, false, false), None);
    assert_eq!(bpm_scrub(100.0, 102.0, 150.0, false, false), None, "a 2 px wobble is still a click");
    assert_eq!(bpm_scrub(100.0, 98.0, 150.0, true, false), None);
}

#[test]
fn a_drag_past_the_slop_changes_the_tempo() {
    assert_eq!(bpm_scrub(100.0, 60.0, 150.0, false, false), Some(160.0), "40 px up: +10");
    assert_eq!(bpm_scrub(100.0, 60.0, 150.0, true, false), Some(151.0), "Shift: 10x finer");
    assert_eq!(bpm_scrub(100.0, 140.0, 150.0, false, false), Some(140.0), "down lowers it");
}

#[test]
fn once_dragging_the_tempo_follows_back_to_the_start() {
    // Back inside the slop after a drag: the tempo returns to where it was.
    assert_eq!(bpm_scrub(100.0, 100.0, 150.0, false, true), Some(150.0));
    assert_eq!(bpm_scrub(100.0, 101.0, 150.0, false, true), Some(149.75));
}
