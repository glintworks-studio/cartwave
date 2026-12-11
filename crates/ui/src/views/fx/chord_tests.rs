//! Chord's card (DC6): every parameter once, each shift's key under its
//! knob, Level beside the knobs.

use crate::devices::chord::{on_param, shift_param, LEVEL, SHIFTS};
use crate::devices::{Kind, MidiKind};

#[test]
fn every_parameter_once_each_key_under_its_knob() {
    let l = super::layout();
    let n = Kind::Midi(MidiKind::Chord).params().len();
    let mut params: Vec<usize> = l.cells.iter().map(|c| c.param).collect();
    params.sort_unstable();
    assert_eq!(params, (0..n).collect::<Vec<_>>(), "every parameter once");
    let mut places: Vec<(usize, usize)> = l.cells.iter().map(|c| (c.col, c.row)).collect();
    places.sort_unstable();
    places.dedup();
    assert_eq!(places.len(), n, "no two in one place");
    let at = |p: usize| l.cells.iter().find(|c| c.param == p).map(|c| (c.col, c.row)).unwrap();
    for s in 0..SHIFTS {
        assert_eq!(at(shift_param(s)), (s, 0));
        assert_eq!(at(on_param(s)), (s, 1));
    }
    assert_eq!(at(LEVEL), (SHIFTS, 0));
    assert_eq!(l.cols, SHIFTS + 1);
    assert!(l.cells.iter().all(|c| c.col < l.cols && c.row < super::super::ROWS));
    // Seven columns: on the 4 px grid, wider than the generic card's five.
    assert_eq!(l.width() % 4.0, 0.0);
    assert!(l.width() > super::super::generic(Kind::Midi(MidiKind::Chord)).width());
}
