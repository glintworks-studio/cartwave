//! The Compressor's card (DC10): every parameter once, in its group.

use super::*;
use crate::views::fx::{ROWS, MIN_W};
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
fn switches_sit_under_their_knobs_and_the_card_keeps_its_width() {
    let lay = layout();
    let at = |key: &str| *lay.cells.iter().find(|c| PARAMS[c.param].key == key).unwrap();
    let (ratio, inf) = (at("ratio"), at("ratio_infinite"));
    assert_eq!((inf.col, inf.row), (ratio.col, ratio.row + 1));
    let (makeup, auto) = (at("makeup"), at("makeup_auto"));
    assert_eq!((auto.col, auto.row), (makeup.col, makeup.row + 1));
    let generic = crate::views::fx::generic(crate::devices::Kind::Audio(crate::devices::AudioEffect::Compressor));
    assert_eq!(lay.width(), generic.width(), "the chain's widths stay as they were");
    assert!(lay.width() >= MIN_W);
}
