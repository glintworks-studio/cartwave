//! The Reverb's card (DC13): every parameter once, the room in the
//! reference's order, the generic card's width.

use super::*;
use crate::views::fx::{MIN_W, ROWS};
use std::collections::HashSet;

#[test]
fn every_parameter_has_one_cell() {
    let lay = layout();
    let params: HashSet<usize> = lay.cells.iter().map(|c| c.param).collect();
    assert_eq!(params.len(), PARAMS.len(), "each parameter once");
    assert_eq!(lay.cells.len(), PARAMS.len());
    let places: HashSet<(usize, usize)> = lay.cells.iter().map(|c| (c.col, c.row)).collect();
    assert_eq!(places.len(), lay.cells.len(), "no two in one place");
    assert!(lay.cells.iter().all(|c| c.col < lay.cols && c.row < ROWS));
    for (k, _, _) in CELLS {
        assert!(PARAMS.iter().any(|p| p.key == k), "{k} is in the table");
    }
}

#[test]
fn the_room_reads_in_the_references_order_and_the_card_keeps_its_width() {
    let lay = layout();
    let at = |key: &str| *lay.cells.iter().find(|c| PARAMS[c.param].key == key).unwrap();
    let room: Vec<(usize, usize)> = ["predelay", "size", "decay"].iter().map(|k| (at(k).col, at(k).row)).collect();
    assert_eq!(room, [(0, 0), (0, 1), (0, 2)]);
    assert_eq!((at("mix").col, at("mix").row), (1, 2), "Mix last, as the output");
    let generic = crate::views::fx::generic(crate::devices::Kind::Audio(crate::devices::AudioEffect::Reverb));
    assert_eq!(lay.width(), generic.width(), "the chain's widths stay as they were");
    assert!(lay.width() >= MIN_W);
}
