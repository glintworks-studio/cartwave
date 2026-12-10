//! MS9 (F18): a click on a track's empty lane keeps the Detail View showing a
//! track, the clicked one, as Live does (manual 3.12: the Device View shows
//! the selected track's devices; 6.9: the insert marker sits on a track and
//! Up/Down move it between tracks). The Detail View doesn't close under the
//! pointer, so the lanes don't move between the two clicks of a double-click.

use crate::detail_track;
use crate::new_project::{arrangement, Choice};
use crate::state::TICKS_PER_BAR;

#[test]
fn nothing_selected_and_no_lane_click_shows_no_track() {
    let a = arrangement(Choice::Nes);
    assert_eq!(detail_track(&a, false), None, "a new song: the Detail View stays closed");
}

#[test]
fn a_lane_click_after_a_selection_shows_the_clicked_track() {
    let mut a = arrangement(Choice::Nes);
    // Step 3.3: a track selected (its header, or a kit loaded on it).
    a.track_sel = vec![0];
    assert_eq!(detail_track(&a, false), Some(0));
    // The first click of a double-click on lane 2's empty space: the insert
    // marker goes there and the header selection goes, as today.
    a.insert = (0, 2);
    a.track_sel.clear();
    assert_eq!(detail_track(&a, true), Some(2), "the Detail View stays open on the clicked track");
}

#[test]
fn the_detail_view_follows_the_insert_marker_between_tracks() {
    let mut a = arrangement(Choice::Nes);
    a.insert = (0, 1);
    assert_eq!(detail_track(&a, true), Some(1));
    // A marker past the last track (a track deleted since) is clamped.
    a.insert = (0, 99);
    assert_eq!(detail_track(&a, true), Some(a.lanes.len() - 1));
}

#[test]
fn a_selected_clip_or_track_still_wins() {
    let mut a = arrangement(Choice::Nes);
    let id = a.add_clip(3, 0, TICKS_PER_BAR);
    a.insert = (0, 1);
    a.selection = vec![id];
    assert_eq!(detail_track(&a, true), Some(3), "a selected clip's track");
    a.selection.clear();
    a.track_sel = vec![2];
    assert_eq!(detail_track(&a, true), Some(2), "a selected track");
}
