//! The Delay's card (DC12): the generic card's three columns are its groups
//! (time; repeats; tone and output), every parameter once.

use super::*;
use crate::devices::delay::PARAMS;
use std::collections::HashSet;

#[test]
fn the_columns_are_time_repeats_and_output() {
    let lay = layout();
    assert_eq!(lay.cols, 3);
    let params: HashSet<usize> = lay.cells.iter().map(|c| c.param).collect();
    assert_eq!((params.len(), lay.cells.len()), (PARAMS.len(), PARAMS.len()), "each parameter once");
    let col = |key: &str| lay.cells.iter().find(|c| PARAMS[c.param].key == key).map(|c| (c.col, c.row)).unwrap();
    assert_eq!([col("sync"), col("beats"), col("feel")], [(0, 0), (0, 1), (0, 2)]);
    assert_eq!([col("time"), col("feedback"), col("ping_pong")], [(1, 0), (1, 1), (1, 2)]);
    assert_eq!([col("low_cut"), col("high_cut"), col("mix")], [(2, 0), (2, 1), (2, 2)]);
}
