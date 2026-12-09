//! MS6 (Run 20, the make-a-song frictions): new clips are named after their
//! part (F11), Ctrl+D on a bar of notes lands on the next bar (F18), the
//! export's result line has no engineer's fragment (F13), the getting-started
//! card sits under the lanes (F14), and a reopened beat is told in drum
//! words (the fix list's, MS5).

use crate::state::{PPQ, TICKS_PER_BAR};

const SIXTEENTH: u32 = PPQ / 4;

// F11
fn lane_named(a: &crate::state::Arrangement, name: &str) -> usize {
    a.lanes.iter().position(|l| l.name == name).unwrap_or_else(|| panic!("no {name} part"))
}

#[test]
fn a_new_clip_is_named_after_its_part() {
    use crate::new_project::{arrangement, Choice};
    let mut a = arrangement(Choice::Nes);
    for part in ["Melody", "Bass", "Drums"] {
        let lane = lane_named(&a, part);
        let id = a.add_clip(lane, 0, TICKS_PER_BAR);
        assert_eq!(a.clip(id).unwrap().name, part, "a new clip on {part}");
    }
    // A second clip on the same part: the same name, as Live shows the
    // track's name on each.
    let melody = lane_named(&a, "Melody");
    let id = a.add_clip(melody, 8 * TICKS_PER_BAR, TICKS_PER_BAR);
    assert_eq!(a.clip(id).unwrap().name, "Melody");
    // A part with no name: the voice's short name, never an empty clip name.
    a.lanes[melody].name = "  ".into();
    let id = a.add_clip(melody, 16 * TICKS_PER_BAR, TICKS_PER_BAR);
    assert_eq!(a.clip(id).unwrap().name, a.lanes[melody].short);
}
