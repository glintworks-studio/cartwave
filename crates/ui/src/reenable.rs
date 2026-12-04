//! Re-Enable Automation for one parameter, from that parameter's own context
//! menu (Live manual 26.4, "Overriding Automation": beside the transport's,
//! which restores every overridden parameter). The item shows only while the
//! parameter is overridden; a control with nothing to offer opens no menu of
//! its own, so a right-click there does what it did before.

use vizia::prelude::*;

use crate::automation::{Automation, AutoOwner};
use crate::state::{Arrangement, MenuAction, MenuItem};

/// A parameter's own context menu: Re-Enable Automation while it is
/// overridden, else nothing.
pub fn menu(a: &Arrangement, owner: AutoOwner, id: &'static str) -> Vec<MenuItem> {
    if !offered(a, owner, id) {
        return Vec::new();
    }
    // The transport key's name, from the one command table.
    vec![MenuItem::new(MenuAction::ReEnableParam(owner, id), crate::shortcuts::get(crate::shortcuts::Action::ReEnableAutomation).name)]
}

/// Whether the parameter is overridden and one the owner has now (not a
/// locked track's pinned fader).
fn offered(a: &Arrangement, owner: AutoOwner, id: &str) -> bool {
    crate::automation::mark(a, owner, id) == Some(true) && Automation::param_of(&a.lanes, owner, id).is_some()
}

/// A right-click on a control: opens its parameter's menu if it has one.
/// Returns whether it did (if not, the press goes on as before).
pub fn press(cx: &mut EventContext, s: &crate::Signals, owner: Option<AutoOwner>, id: &'static str) -> bool {
    let Some(owner) = owner.filter(|o| s.arrangement.with_untracked(|a| offered(a, *o, id))) else { return false };
    let k = cx.scale_factor();
    let (x, y) = (cx.mouse().cursor_x / k, cx.mouse().cursor_y / k);
    cx.emit(crate::AppEvent::ContextMenu(crate::edit::MenuSite::Param(owner, id), x, y));
    true
}

/// The owner of a row's parameters (`usize::MAX`: Main, as the faders and
/// the mixer strips name it).
pub fn owner_of(s: &crate::Signals, lane: usize) -> Option<AutoOwner> {
    if lane == usize::MAX {
        return Some(AutoOwner::Main);
    }
    s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|l| AutoOwner::Track(l.id)))
}

/// A row's volume parameter (Main's is its gain).
pub fn volume_id(lane: usize) -> &'static str {
    if lane == usize::MAX { "main.gain" } else { "track.gain" }
}

/// `owner`'s parameter `id` follows its envelope again; the others stay as
/// they are. Returns whether it was overridden.
pub fn re_enable(a: &mut Automation, owner: AutoOwner, id: &str) -> bool {
    a.overridden.remove(&(owner, id.to_string()))
}

impl crate::AppState {
    /// The menu item was chosen. Not an undo step, as the transport's.
    pub(crate) fn re_enable_param(&mut self, owner: AutoOwner, id: &'static str) {
        let was = self.s.arrangement.with_untracked(|a| offered(a, owner, id));
        if crate::dev::enabled() {
            eprintln!("dev: re-enable automation of {id} ({was})");
        }
        // Re-enabled by other means while the menu was open.
        if !was {
            return;
        }
        self.s.arrangement.update(|a| {
            re_enable(&mut a.automation, owner, id);
        });
        let name = self.s.arrangement.with_untracked(|a| Automation::param_of(&a.lanes, owner, id).map_or(id.to_string(), |p| p.name.to_string()));
        self.set_status(format!("{name}: its automation is re-enabled; other overridden controls stay as they are."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::{AutoKey, Envelope, Pt};
    use crate::mock;

    /// The demo song, with a studio track whose fader and pan are automated.
    fn song() -> (Arrangement, AutoOwner) {
        let mut a = mock::demo_arrangement();
        a.lanes[0].channel = None;
        let owner = AutoOwner::Track(a.lanes[0].id);
        for (o, id, v) in [(owner, "track.gain", -6.0), (owner, "track.pan", 20.0), (AutoOwner::Main, "main.gain", -3.0)] {
            *a.automation.edit(&(o, id.to_string())) = Envelope::new(vec![Pt::new(0, v), Pt::new(960, v)]);
        }
        (a, owner)
    }

    fn key(o: AutoOwner, id: &str) -> AutoKey {
        (o, id.to_string())
    }

    /// 26.4: the item shows only for an overridden parameter.
    #[test]
    fn the_item_shows_only_while_the_parameter_is_overridden() {
        let (mut a, owner) = song();
        assert!(menu(&a, owner, "track.gain").is_empty(), "automated, not overridden");
        assert!(menu(&a, owner, "chip.duty").is_empty(), "not automated");
        assert!(a.automation.override_key(&key(owner, "track.gain")));
        let m = menu(&a, owner, "track.gain");
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].action, m[0].label.as_str(), m[0].enabled), (MenuAction::ReEnableParam(owner, "track.gain"), "Re-Enable Automation", true));
        assert!(menu(&a, owner, "track.pan").is_empty(), "another parameter of the track");
        assert!(menu(&a, AutoOwner::Main, "main.gain").is_empty(), "another owner");
    }

    /// 26.4: for that parameter alone; the engine hears its envelope again.
    #[test]
    fn only_that_parameter_is_re_enabled() {
        let (mut a, owner) = song();
        let n = a.automation.engine_track(&a.lanes[0], crate::state::Target::FamicomVrc6).0.len();
        for (o, id) in [(owner, "track.gain"), (owner, "track.pan"), (AutoOwner::Main, "main.gain")] {
            assert!(a.automation.override_key(&key(o, id)));
        }
        let before = a.automation.content_hash();
        assert_eq!(a.automation.engine_track(&a.lanes[0], crate::state::Target::FamicomVrc6).0.len(), n - 2);
        assert!(re_enable(&mut a.automation, owner, "track.gain"));
        assert_eq!(a.automation.overridden, [key(owner, "track.pan"), key(AutoOwner::Main, "main.gain")].into_iter().collect());
        assert_eq!(a.automation.engine_track(&a.lanes[0], crate::state::Target::FamicomVrc6).0.len(), n - 1);
        assert!(a.automation.engine_main().is_empty(), "Main stays overridden");
        assert_ne!(a.automation.content_hash(), before, "the engine's song is rebuilt");
        assert!(menu(&a, owner, "track.gain").is_empty(), "the item goes");
        assert!(!re_enable(&mut a.automation, owner, "track.gain"), "nothing left to do");
    }

    /// The menu is the existing one-row menu, on the 4 px grid.
    #[test]
    fn the_menu_has_the_one_row_size() {
        let (mut a, owner) = song();
        assert!(a.automation.override_key(&key(owner, "track.gain")));
        let size = crate::views::chrome::menu_size_of(&menu(&a, owner, "track.gain"));
        assert_eq!(size, (240.0, 36.0));
        assert_eq!((size.0 % 4.0, size.1 % 4.0), (0.0, 0.0));
    }

    /// Main's gain has the item too.
    #[test]
    fn main_gain_is_re_enabled_alone() {
        let (mut a, owner) = song();
        assert!(a.automation.override_key(&key(AutoOwner::Main, "main.gain")));
        assert!(a.automation.override_key(&key(owner, "track.pan")));
        assert_eq!(menu(&a, AutoOwner::Main, "main.gain").len(), 1);
        assert!(re_enable(&mut a.automation, AutoOwner::Main, "main.gain"));
        assert!(!a.automation.engine_main().is_empty());
        assert_eq!(a.automation.overridden.len(), 1, "the pan stays overridden");
    }

    /// A parameter the track no longer has (its fader, once locked) has no
    /// item: its control is pinned.
    #[test]
    fn a_locked_tracks_pinned_fader_has_no_item() {
        let (mut a, owner) = song();
        assert!(a.automation.override_key(&key(owner, "track.gain")));
        assert_eq!(menu(&a, owner, "track.gain").len(), 1);
        a.lanes[0].channel = Some(0);
        assert!(menu(&a, owner, "track.gain").is_empty());
    }

    /// Every overridden parameter of the song keeps its envelope: overriding
    /// and re-enabling never edit it.
    #[test]
    fn re_enabling_leaves_the_envelope_as_it_was() {
        let (mut a, owner) = song();
        let envs = a.automation.envs.clone();
        assert!(a.automation.override_key(&key(owner, "track.pan")));
        assert!(re_enable(&mut a.automation, owner, "track.pan"));
        assert_eq!(a.automation.envs, envs);
    }
}
