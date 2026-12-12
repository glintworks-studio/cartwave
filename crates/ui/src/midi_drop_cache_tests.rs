//! The drop's kept plan is the file's in the song's meter map (MT6): the same
//! file after the song's meter changed is planned again.

use std::path::{Path, PathBuf};

use super::{cached, CachedPlan};
use crate::state::meter::Sig;
use crate::state::MeterMap;

#[test]
fn a_kept_plan_is_used_only_for_its_file_in_the_map_it_was_planned_in() {
    let four = MeterMap::default();
    let three = MeterMap::new(Sig::new(3, 4).unwrap(), vec![]);
    let kept: Option<CachedPlan> = Some((PathBuf::from("a.mid"), four.clone(), Vec::new(), String::new()));
    assert!(cached(&kept, Path::new("a.mid"), &four).is_some());
    assert!(cached(&kept, Path::new("a.mid"), &three).is_none(), "the song's meter changed");
    assert!(cached(&kept, Path::new("b.mid"), &four).is_none(), "another file");
    assert!(cached(&None, Path::new("a.mid"), &four).is_none());
}
