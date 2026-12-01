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

impl Heads {
    /// The selected lanes that are still the ones selected.
    pub fn live(&self, _a: &Arrangement) -> Vec<Head> {
        self.sel.clone()
    }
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
pub fn add_kind(m: &Modifiers) -> Add {
    if crate::input::bypass_snap(m) {
        Add::Automated
    } else if crate::input::duplicate_drag(m) {
        Add::Duplicate
    } else {
        Add::One
    }
}

/// Every lane shown, top to bottom.
pub fn all(a: &Arrangement) -> Vec<Head> {
    (0..a.lanes.len()).flat_map(|i| (0..a.auto_lanes(i).len()).map(move |k| (AutoOwner::Track(a.lanes[i].id), k))).collect()
}

/// A press on header `h` (26.5.2): alone, Ctrl [Cmd] toggles it, Shift
/// takes every one from the last pressed without Shift to this one.
pub fn click(s: &mut Heads, a: &Arrangement, h: Head, toggle: bool, range: bool) {
    let all = all(a);
    if !all.contains(&h) {
        return;
    }
    let at = |x: Head| all.iter().position(|y| *y == x);
    if let (true, Some(p), Some(q)) = (range, s.anchor.and_then(at), at(h)) {
        s.sel = all[p.min(q)..=p.max(q)].to_vec();
        return;
    }
    s.anchor = Some(h);
    if !toggle {
        s.sel = vec![h];
    } else if s.sel.contains(&h) {
        s.sel.retain(|x| *x != h);
    } else {
        s.sel.push(h);
    }
}

/// Add on track `i`'s lane `k` (26.5.2). A duplicate shows lane `k`'s
/// parameter again, until it has two duplicates besides the lane itself (the
/// manual's figure shows the main lane and its two).
pub fn add(a: &mut Arrangement, i: usize, k: usize, kind: Add) {
    let Some(o) = a.lanes.get(i).map(|l| AutoOwner::Track(l.id)) else { return };
    let mut ids = a.auto_lanes(i);
    match kind {
        Add::One => return a.auto_lane_add(i),
        Add::Duplicate => {
            let Some(id) = ids.get(k).cloned() else { return };
            if ids.iter().filter(|x| **x == id).count() < 3 {
                ids.insert(k + 1, id);
            }
        }
        Add::Automated => ids.extend(a.automation.automated(o).into_iter().filter(|x| !a.auto_lanes(i).contains(x))),
    }
    a.auto_lanes_only(i, ids);
}

/// Remove on track `i`'s lane `k` (26.5.2): that lane, or every selected one
/// if it is selected; `below`: it and the track's lanes under it. The
/// automation stays.
pub fn remove(a: &mut Arrangement, sel: &[Head], i: usize, k: usize, below: bool) {
    let Some(here) = a.lanes.get(i).map(|l| (AutoOwner::Track(l.id), k)) else { return };
    let many = !below && sel.contains(&here);
    for t in 0..a.lanes.len() {
        let o = AutoOwner::Track(a.lanes[t].id);
        let gone = |j: usize| if many { sel.contains(&(o, j)) } else { o == here.0 && (j == k || (below && j > k)) };
        let ids = a.auto_lanes(t);
        let kept: Vec<String> = ids.iter().enumerate().filter(|(j, _)| !gone(*j)).map(|(_, id)| id.clone()).collect();
        if kept.len() != ids.len() {
            a.auto_lanes_only(t, kept);
        }
    }
}

/// A selected header: a plain, even wash over the header `r`.
pub fn draw_selected(canvas: &vizia::vg::Canvas, r: vizia::vg::Rect) {
    canvas.draw_rect(r, &crate::views::gfx::fill(crate::theme::tokens::Rgba::white(0.05)));
}

/// The selected lanes' automated parameters.
pub fn keys(a: &Arrangement, sel: &[Head]) -> Vec<AutoKey> {
    let mut v: Vec<AutoKey> = Vec::new();
    for (i, l) in a.lanes.iter().enumerate() {
        let o = AutoOwner::Track(l.id);
        for (k, id) in a.auto_lanes(i).into_iter().enumerate() {
            let key = (o, id);
            if sel.contains(&(o, k)) && a.automation.get(&key).is_some() && !v.contains(&key) {
                v.push(key);
            }
        }
    }
    v
}

/// Deletes the envelopes `keys`; their parameters return to their defaults
/// (26.8).
pub fn delete(a: &mut Arrangement, keys: &[AutoKey]) {
    for (o, id) in keys {
        let p = Automation::param_of(&a.lanes, *o, id);
        a.automation.envs.remove(&(*o, id.clone()));
        let (Some(p), Some(l)) = (p, a.lanes.iter_mut().find(|l| AutoOwner::Track(l.id) == *o)) else { continue };
        match p.id {
            "track.gain" => l.vol_db = p.default,
            "track.pan" => l.pan = p.default as i8,
            "voice.unison" => l.unison.voices = p.default as _,
            "voice.detune" => l.unison.detune = p.default as _,
            "voice.drift" => l.unison.drift = p.default as _,
            pid => {
                if let Some(chip::auto::AutoTarget::Chip(c)) = crate::automation::target_of(pid, l.voice) {
                    l.params[c as usize] = p.default as _;
                }
            }
        }
    }
    a.automation.prune();
}

impl crate::AppState {
    /// Delete Automation (26.8) on the selected lane headers: one undo step.
    pub(crate) fn delete_automation(&mut self) -> bool {
        let sel = self.s.lane_heads.get_untracked().sel;
        let keys = self.s.arrangement.with_untracked(|a| keys(a, &sel));
        if keys.is_empty() {
            self.set_status("Delete Automation: select a lane header with automation first.".into());
            return true;
        }
        self.s.arrangement.update(|a| delete(a, &keys));
        let lane = self.s.lane_sel.get_untracked();
        self.s.dials.set(self.dial_values(lane));
        self.sync_piano_lane_volume();
        self.sync_tracks();
        self.commit();
        self.set_status("Automation deleted: the parameter is back at its default value.".into());
        true
    }
}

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
        let mut s = Heads::default();
        click(&mut s, &a,(o, 0), false, false);
        assert_eq!(s.sel, [(o, 0)]);
        click(&mut s, &a,(o, 2), true, false);
        assert_eq!(s.sel, [(o, 0), (o, 2)]);
        click(&mut s, &a,(o, 0), true, false);
        assert_eq!(s.sel, [(o, 2)]);
        click(&mut s, &a,(o, 2), false, false);
        click(&mut s, &a,(o, 0), false, true);
        assert_eq!(s.sel, [(o, 0), (o, 1), (o, 2)]);
        click(&mut s, &a,(o, 1), false, false);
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
        add(&mut a, 0, 0, Add::Duplicate);
        assert_eq!(a.auto_lanes(0), ["track.gain"; 3], "the lane and at most two duplicates");
        add(&mut a, 0, 0, Add::Automated);
        assert_eq!(a.auto_lanes(0), ["track.gain", "track.gain", "track.gain", "track.pan"]);
        add(&mut a, 0, 0, Add::One);
        assert_eq!(a.auto_lanes(0).len(), 5);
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

    /// The wash covers exactly the header, is neutral, moves nothing under it,
    /// and the label keeps its 4.5 : 1.
    #[test]
    fn a_selected_header_is_an_even_wash_over_the_same_header() {
        use crate::views::autolanes::{draw_header, lanes};
        use vizia::vg::{self, Contains};
        let (a, _) = song();
        let g = lanes(&a).into_iter().next().unwrap();
        for s in [1.0f32, 1.5, 2.0] {
            let (w, h) = (300, 160);
            let r = vg::Rect::from_xywh(10.0, 4.0, (240.0 * s).min(280.0), (72.0 * s).round());
            let shot = |selected: bool| {
                let mut surface = vg::surfaces::raster_n32_premul((w, h)).unwrap();
                draw_header(surface.canvas(), &g, -6.0, r, s, true, None);
                if selected {
                    draw_selected(surface.canvas(), r);
                }
                let img = surface.image_snapshot();
                let px = img.peek_pixels().unwrap();
                let v: Vec<_> = (0..w * h).map(|i| { let c = px.get_color((i % w, i / w)); (c.r(), c.g(), c.b(), c.a()) }).collect();
                v
            };
            let (plain, sel) = (shot(false), shot(true));
            for i in 0..w * h {
                let (p, q) = (plain[i as usize], sel[i as usize]);
                let inside = r.contains(vg::Point::new((i % w) as f32 + 0.5, (i / w) as f32 + 0.5));
                if !inside {
                    assert_eq!(p, q, "scale {s}: ({}, {}) is outside the header", i % w, i / w);
                    continue;
                }
                for (x, y) in [(p.0, q.0), (p.1, q.1), (p.2, q.2)] {
                    let want = x as f32 + (255.0 - x as f32) * 0.05;
                    assert!((y as f32 - want).abs() <= 1.5, "scale {s}: {x} -> {y}, expected {want}");
                }
            }
            let lum = |v: f32| { let c = v / 255.0; if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) } };
            let over = |v: f32| v + (255.0 - v) * 0.05;
            let ratio = (lum(over(168.0)) + 0.05) / (lum(over(17.0)) + 0.05);
            assert!(ratio >= 4.5, "label contrast {ratio}");
        }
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
