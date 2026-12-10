//! MS10 (the owner's eye, d-2026-12-10-12): a click in a lane lights that
//! track's header, as Live's selected track (manual 6.9), without selecting
//! it: Delete, Ctrl+D and the track commands still act on nothing (MS9).

use crate::lit_track;
use crate::new_project::{arrangement, Choice};
use crate::state::TICKS_PER_BAR;

#[test]
fn no_lane_click_lights_nothing() {
    let a = arrangement(Choice::Nes);
    assert_eq!(lit_track(&a, false), None);
}

#[test]
fn a_lane_click_lights_the_insert_markers_track() {
    let mut a = arrangement(Choice::Nes);
    a.insert = (0, 2);
    assert_eq!(lit_track(&a, true), Some(2));
    assert!(a.track_sel.is_empty(), "lit only: the header selection stays empty");
    a.insert = (0, 99);
    assert_eq!(lit_track(&a, true), Some(a.lanes.len() - 1), "a marker past the last track is clamped");
}

#[test]
fn a_selected_clip_or_track_has_the_light_instead() {
    let mut a = arrangement(Choice::Nes);
    a.insert = (0, 1);
    let id = a.add_clip(3, 0, TICKS_PER_BAR);
    a.selection = vec![id];
    assert_eq!(lit_track(&a, true), None, "the clip's track shows as selected its own way");
    a.selection.clear();
    a.track_sel = vec![2];
    assert_eq!(lit_track(&a, true), None, "a selected header is lit as selected");
}
