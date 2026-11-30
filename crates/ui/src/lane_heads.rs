//! Automation lane headers: the selection, the Add and Remove buttons'
//! modifiers (Live manual 26.5.2, "Viewing Automation in the Arrangement",
//! and 26.5.2.1) and Delete Automation (26.8, "Deleting Automation").

use vizia::prelude::*;

use crate::automation::{Automation, AutoKey, AutoOwner};
use crate::state::Arrangement;

/// A lane: its track and its place under it (a parameter can have two lanes).
pub type Head = (AutoOwner, usize);

/// The selected lane headers (view state: never saved, not undoable).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heads {
    pub sel: Vec<Head>,
    anchor: Option<Head>,
}

/// What an Add press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Add {
    One,
    Duplicate,
    Automated,
}

/// 26.5.2: Ctrl [Option] + Add duplicates; Alt [Cmd] + Add shows every
/// automated parameter.
pub fn add_kind(_m: &Modifiers) -> Add {
    Add::One
}

/// Every lane shown, top to bottom.
pub fn all(a: &Arrangement) -> Vec<Head> {
    (0..a.lanes.len()).flat_map(|i| (0..a.auto_lanes(i).len()).map(move |k| (AutoOwner::Track(a.lanes[i].id), k))).collect()
}

/// A press on header `h`.
pub fn click(_s: &mut Heads, _all: &[Head], _h: Head, _toggle: bool, _range: bool) {}

/// Add on track `i`'s lane `k`.
pub fn add(_a: &mut Arrangement, _i: usize, _k: usize, _kind: Add) {}

/// Remove on track `i`'s lane `k`; `below`: and every lane under it.
pub fn remove(_a: &mut Arrangement, _sel: &[Head], _i: usize, _k: usize, _below: bool) {}

/// The selected lanes' automated parameters.
pub fn keys(_a: &Arrangement, _sel: &[Head]) -> Vec<AutoKey> {
    Vec::new()
}

/// Deletes the envelopes `keys`.
pub fn delete(_a: &mut Arrangement, _keys: &[AutoKey]) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{Envelope, Pt};
    use crate::history::{Doc, History};
    use crate::shortcuts::{lookup, Action, Ctx, MACOS};

    fn song() -> (Arrangement, AutoOwner) {
        let mut a = crate::mock::demo_arrangement();
        a.lanes[0].lock = None;
        let o = AutoOwner::Track(a.lanes[0].id);
        for (id, v) in [("track.gain", -6.0), ("track.pan", 20.0)] {
            *a.automation.edit(&(o, id.to_string())) = Envelope::new(vec![Pt::new(0, v), Pt::new(960, v)]);
        }
        a.set_auto_mode(true);
        a.auto_lanes_only(0, vec!["track.gain".into(), "track.pan".into(), "chip.duty".into()]);
        (a, o)
    }

    #[test]
    fn clicks_select_toggle_and_extend() {
        let (a, o) = song();
        let all = all(&a);
        let mut s = Heads::default();
        click(&mut s, &all, (o, 0), false, false);
        assert_eq!(s.sel, [(o, 0)]);
        click(&mut s, &all, (o, 2), true, false);
        assert_eq!(s.sel, [(o, 0), (o, 2)]);
        click(&mut s, &all, (o, 0), true, false);
        assert_eq!(s.sel, [(o, 2)]);
        click(&mut s, &all, (o, 2), false, false);
        click(&mut s, &all, (o, 0), false, true);
        assert_eq!(s.sel, [(o, 0), (o, 1), (o, 2)]);
        click(&mut s, &all, (o, 1), false, false);
        assert_eq!(s.sel, [(o, 1)]);
    }

    #[test]
    fn the_add_modifiers() {
        assert_eq!(add_kind(&Modifiers::empty()), Add::One);
        let (dup, every) = if MACOS { (Modifiers::ALT, Modifiers::SUPER) } else { (Modifiers::CTRL, Modifiers::ALT) };
        assert_eq!(add_kind(&dup), Add::Duplicate);
        assert_eq!(add_kind(&every), Add::Automated);
    }

    #[test]
    fn remove_takes_the_selection_only_from_inside_it() {
        let (mut a, o) = song();
        remove(&mut a, &[(o, 0), (o, 2)], 0, 0, false);
        assert_eq!(a.auto_lanes(0), ["track.pan"]);
        let (mut a, o) = song();
        remove(&mut a, &[(o, 0), (o, 2)], 0, 1, false);
        assert_eq!(a.auto_lanes(0), ["track.gain", "chip.duty"]);
        assert_eq!(a.automation.automated(o).len(), 2, "the envelopes stay");
    }

    #[test]
    fn remove_below() {
        let (mut a, _) = song();
        remove(&mut a, &[], 0, 1, true);
        assert_eq!(a.auto_lanes(0), ["track.gain"]);
    }

    #[test]
    fn add_one_duplicate_and_every_automated() {
        let (mut a, _) = song();
        a.auto_lanes_only(0, vec!["track.gain".into()]);
        add(&mut a, 0, 0, Add::Duplicate);
        add(&mut a, 0, 0, Add::Duplicate);
        assert_eq!(a.auto_lanes(0), ["track.gain", "track.gain"], "at most two");
        add(&mut a, 0, 0, Add::Automated);
        assert_eq!(a.auto_lanes(0), ["track.gain", "track.gain", "track.pan"]);
        add(&mut a, 0, 0, Add::One);
        assert_eq!(a.auto_lanes(0).len(), 4);
    }

    #[test]
    fn delete_resets_to_the_default_in_one_undo_step() {
        let (mut a, o) = song();
        a.lanes[0].vol_db = -9.0;
        a.lanes[0].pan = 30;
        let doc = |a: &Arrangement| Doc::of(a, 150.0, crate::instruments::default_params());
        let mut h = History::new(doc(&a));
        let k = keys(&a, &[(o, 0), (o, 2)]);
        assert_eq!(k, [(o, "track.gain".to_string())], "an unautomated lane has none");
        delete(&mut a, &k);
        assert!(!a.automation.has(o, "track.gain") && a.automation.has(o, "track.pan"));
        assert_eq!((a.lanes[0].vol_db, a.lanes[0].pan), (0.0, 30), "only its own value");
        h.undo(doc(&a)).expect("a step").apply_to(&mut a);
        assert_eq!(a.lanes[0].vol_db, -9.0);
        assert!(a.automation.has(o, "track.gain"), "one step");
    }

    #[test]
    fn the_key_is_command_backspace() {
        let m = if MACOS { Modifiers::SUPER } else { Modifiers::CTRL };
        for c in [Code::Backspace, Code::Delete] {
            assert_eq!(lookup(c, &m, Ctx::Arrangement), Some(Action::DeleteAutomation));
        }
        assert_eq!(lookup(Code::Delete, &Modifiers::empty(), Ctx::Arrangement), Some(Action::Delete), "clip deletion unchanged");
    }
}
