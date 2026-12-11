//! Scale's card words (DC7; d-2026-12-10-30 d): Degrees says what it does.

use crate::devices::{Kind, MidiKind};

const SCALE: Kind = Kind::Midi(MidiKind::Scale);

fn mode() -> &'static crate::devices::Param {
    &SCALE.params()[SCALE.param_index("mode").unwrap()]
}

#[test]
fn degrees_hover_says_white_keys_play_the_degrees_of_the_chosen_key() {
    assert_eq!(super::note(mode(), 1.0), Some("White keys play the degrees of the chosen key"));
    assert_eq!(
        super::super::help(SCALE, mode(), 1.0),
        "Scale · Mode: Degrees · White keys play the degrees of the chosen key · click for the next one (Shift: the one before), drag or wheel to step"
    );
}

/// Every other hover line on the card stays as it was.
#[test]
fn snap_and_the_other_controls_keep_their_hover_lines() {
    assert_eq!(super::note(mode(), 0.0), None);
    assert_eq!(super::super::help(SCALE, mode(), 0.0), "Scale · Mode: Snap · click for the next one (Shift: the one before), drag or wheel to step");
    for (i, p) in SCALE.params().iter().enumerate().filter(|(_, p)| p.key != "mode") {
        for v in 0..p.options().len() {
            assert_eq!(super::note(p, v as f32), None, "param {i} value {v}");
        }
    }
    // Other devices get no note.
    let arp = Kind::Midi(MidiKind::ChipArp);
    for p in arp.params() {
        assert!(!super::super::help(arp, p, p.default).contains("White keys"));
    }
}
