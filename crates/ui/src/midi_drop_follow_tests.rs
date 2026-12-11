//! LX5: the MIDI drag preview follows the cursor where the platform reports the pointer during an
//! OS file drag (Wayland, through the vizia fork's drag motion), and keeps the OS cursor poll
//! where it has one (Windows).

use crate::midi_drop::DragView;

fn view(pos: Option<(f32, f32)>) -> DragView {
    DragView { ghosts: Vec::new(), pos }
}

#[test]
fn the_pointer_moving_during_the_drag_moves_the_preview() {
    let mut d = view(None);
    assert!(d.pointer_moved(120.0, 340.0), "a change");
    assert_eq!(d.pos, Some((120.0, 340.0)));
    assert!(!d.pointer_moved(120.0, 340.0), "the same place is no change");
}

#[test]
fn with_no_os_cursor_each_frame_keeps_the_last_pointer_place() {
    // Linux and macOS have no cursor poll: a frame must not lose the place the drag reported.
    let mut d = view(Some((120.0, 340.0)));
    assert!(!d.frame(None));
    assert_eq!(d.pos, Some((120.0, 340.0)));
}

#[test]
fn the_os_cursor_wins_where_there_is_one() {
    // Windows: OLE sends no mouse messages; the poll is the place.
    let mut d = view(Some((1.0, 2.0)));
    assert!(d.frame(Some((50.0, 60.0))));
    assert_eq!(d.pos, Some((50.0, 60.0)));
    assert!(!d.frame(Some((50.0, 60.0))));
}
