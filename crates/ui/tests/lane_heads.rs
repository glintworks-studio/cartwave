//! The selected automation lane headers on the real app model (Live manual
//! 26.5.2): a selection never points at another lane after the lanes under it
//! changed (undo, Show Automated Parameters Only, the chooser, a new project).
//!
//! `build_ui` in a bare vizia context, no audio device, its own data folder.

use std::sync::Once;

use chip::voice::VoiceKind;
use ui::automation::{AutoOwner, Envelope, Pt};
use ui::lane_heads::{self, Add, Head};
use ui::state::MenuAction;
use ui::{AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
}

impl App {
    /// The app in Automation Mode, its first track with two automated lanes
    /// and one that isn't.
    fn new() -> App {
        let mut app = App::bare();
        app.s.arrangement.update(|a| {
            a.lanes[0].channel = None;
            a.set_auto_mode(true);
            let o = AutoOwner::Track(a.lanes[0].id);
            for id in ["track.gain", "track.pan"] {
                *a.automation.edit(&(o, id.to_string())) = Envelope::new(vec![Pt::new(0, 1.0), Pt::new(960, 1.0)]);
            }
            a.auto_lanes_only(0, vec!["chip.duty".into(), "track.gain".into(), "track.pan".into()]);
        });
        app.send(AppEvent::Commit);
        app
    }

    /// The app as it starts: nothing to save.
    fn bare() -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-heads-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::env::set_var("CARTWAVE_DATA_DIR", &dir);
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let mut cx = Context::new();
        cx.windows.insert(Entity::root(), WindowState::default());
        ui::build_ui(&mut cx);
        let s = cx.data::<AppState>().s;
        App { cx, ev: EventManager::new(), s }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
    }

    fn head(&self, i: usize, k: usize) -> Head {
        (AutoOwner::Track(self.s.arrangement.with_untracked(|a| a.lanes[i].id)), k)
    }

    fn click(&mut self, i: usize, k: usize) {
        let h = self.head(i, k);
        let s = self.s;
        s.arrangement.with_untracked(|a| s.lane_heads.update(|x| lane_heads::click(x, a, h, false, false)));
    }

    /// The selected lanes, as the headers, Remove and Delete Automation see them.
    fn live(&self) -> Vec<Head> {
        self.s.arrangement.with_untracked(|a| self.s.lane_heads.with_untracked(|h| h.live(a)))
    }

    fn lanes(&self, i: usize) -> Vec<String> {
        self.s.arrangement.with_untracked(|a| a.auto_lanes(i))
    }
}

#[test]
fn show_automated_parameters_only_drops_the_selection() {
    let mut app = App::new();
    app.click(0, 0);
    app.send(AppEvent::Menu(MenuAction::AutoShowAutomated(0)));
    assert_eq!(app.lanes(0).len(), 2, "the unautomated lane went");
    assert_eq!(app.live(), [], "place 0 is another lane now");
    app.send(AppEvent::Run(ui::shortcuts::Action::DeleteAutomation));
    let n = app.s.arrangement.with_untracked(|a| a.automation.envs.len());
    assert_eq!(n, 2, "Delete Automation deletes nothing the user didn't select");
}

#[test]
fn an_undone_track_leaves_no_selection_for_the_next_one() {
    let mut app = App::new();
    let insert = |app: &mut App| {
        app.s.arrangement.update(|a| {
            let at = a.lanes.len();
            a.insert_track(at, VoiceKind::ALL[0], ui::theme::tokens::Rgba::hex(0x4FA8E0));
        });
        app.send(AppEvent::Commit);
        app.s.arrangement.with_untracked(|a| a.lanes.len() - 1)
    };
    let i = insert(&mut app);
    app.send(AppEvent::Menu(MenuAction::AutoLaneAdd(i, 0, Add::One)));
    app.click(i, 0);
    let first = app.head(i, 0);
    assert_eq!(app.live(), [first]);
    app.send(AppEvent::Undo);
    assert_eq!(app.live(), [], "its track is gone");
    let i = insert(&mut app);
    app.send(AppEvent::Menu(MenuAction::AutoLaneAdd(i, 0, Add::One)));
    assert_eq!(app.head(i, 0), first, "the scenario: the new track has the old one's id");
    assert_eq!(app.live(), [], "the new track's lane was never selected");
}

#[test]
fn an_undo_that_changes_no_lane_keeps_the_selection() {
    let mut app = App::new();
    app.click(0, 1);
    app.send(AppEvent::Run(ui::shortcuts::Action::DeleteAutomation));
    let o = app.head(0, 1).0;
    assert!(!app.s.arrangement.with_untracked(|a| a.automation.has(o, "track.gain")));
    app.send(AppEvent::Undo);
    assert!(app.s.arrangement.with_untracked(|a| a.automation.has(o, "track.gain")), "one step");
    assert_eq!(app.lanes(0)[1], "track.gain");
    assert_eq!(app.live(), [app.head(0, 1)]);
}

#[test]
fn the_chooser_keeps_the_lane_selected() {
    let mut app = App::new();
    app.click(0, 0);
    app.send(AppEvent::Menu(MenuAction::AutoParam(0, 0, 0)));
    assert_ne!(app.lanes(0)[0], "chip.duty", "the scenario: another parameter");
    assert_eq!(app.live(), [app.head(0, 0)], "the same lane, showing another parameter");
}

#[test]
fn a_new_project_has_no_selection() {
    let mut app = App::bare();
    app.s.arrangement.update(|a| {
        a.set_auto_mode(true);
        // Locked, so it has no fader lane.
        a.auto_lanes_only(0, vec!["chip.duty".into()]);
    });
    app.click(0, 0);
    assert_eq!(app.live().len(), 1);
    app.send(AppEvent::NewProject);
    assert_eq!(app.s.lane_heads.get_untracked().sel, []);
}

/// 26.5.2 (Remove): pressed in a selected lane it removes every selected
/// one; in a lane outside the selection, that lane.
#[test]
fn remove_in_a_selected_lane_removes_the_selection() {
    let mut app = App::new();
    app.click(0, 0);
    let (h, s) = (app.head(0, 2), app.s);
    s.arrangement.with_untracked(|a| s.lane_heads.update(|x| lane_heads::click(x, a, h, true, false)));
    app.send(AppEvent::Menu(MenuAction::AutoLaneRemove(0, 2, false)));
    assert_eq!(app.lanes(0), ["track.gain"]);
}

#[test]
fn remove_outside_the_selection_removes_its_own_lane() {
    let mut app = App::new();
    app.click(0, 0);
    app.send(AppEvent::Menu(MenuAction::AutoLaneRemove(0, 1, false)));
    assert_eq!(app.lanes(0), ["chip.duty", "track.pan"]);
}
