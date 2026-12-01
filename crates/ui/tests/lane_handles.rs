//! The stretch and skew handles through the editor's own press, drag, release
//! and double-click (Live 12 manual 26.7.2): what a press takes, the double-
//! click guard, and one undo step through the app's events.
//!
//! The real app model without a window: `build_ui` in a bare vizia context,
//! no audio device, its own data folder.

use std::sync::Once;

use ui::automation::{self as au, AutoOwner, Envelope, Pt};
use ui::theme::tokens::Rgba;
use ui::views::autolanes::{self, Editor, LaneGeo, LaneSel};
use ui::views::lane_warp::{self, Handle};
use ui::{AppEvent, AppState, Signals};
use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

const BAR: u32 = 3840;
const SEL: (u32, u32) = (2 * BAR, 4 * BAR);

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
    ed: Editor,
    g: LaneGeo,
}

type Points = Vec<(u32, f32)>;

impl App {
    /// A studio track's gain lane with `pts` (tick, height), bars 2 to 4
    /// selected in it.
    fn new(pts: &[(u32, f32)]) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-handles-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::env::set_var("CARTWAVE_DATA_DIR", &dir);
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let mut cx = Context::new();
        cx.windows.insert(Entity::root(), WindowState::default());
        ui::build_ui(&mut cx);
        let s = cx.data::<AppState>().s;
        s.piano.update(|p| p.draw = false);
        let mut lane = None;
        s.arrangement.update(|a| {
            let at = a.lanes.len();
            let i = a.insert_track(at, chip::voice::VoiceKind::Pulse, Rgba::hex(0x4FA8E0));
            a.automation.shown.insert(AutoOwner::Track(a.lanes[i].id), vec!["track.gain".into()]);
            a.set_auto_mode(true);
            a.grid_opts.snap = true;
            let g = autolanes::lanes(a).into_iter().find(|g| g.track == i).expect("the lane");
            let pts = pts.iter().map(|p| Pt::new(p.0, au::denorm(&g.param, p.1))).collect();
            *a.automation.edit(&g.key) = Envelope::new(pts);
            lane = Some(g);
        });
        let g = lane.unwrap();
        let mut ed = Editor::default();
        ed.sel = Some(LaneSel { key: g.key.clone(), t0: SEL.0, t1: SEL.1 });
        let mut app = App { cx: BackendContext::new(cx), ev: EventManager::new(), s, ed, g };
        app.send(AppEvent::Commit);
        app
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.0.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx.0, |_| {});
    }

    /// `f` on the editor, as a view calls it; then the events it sent.
    fn ed<R>(&mut self, f: impl FnOnce(&mut Editor, &mut EventContext, &Signals, &[LaneGeo]) -> R) -> R {
        let (s, lanes) = (self.s, [self.g.clone()]);
        let mut cx = EventContext::new_with_current(&mut self.cx.0, Entity::root());
        let r = f(&mut self.ed, &mut cx, &s, &lanes);
        self.ev.flush_events(&mut self.cx.0, |_| {});
        r
    }

    fn mods(&mut self, m: Modifiers) {
        *self.cx.modifiers() = m;
    }

    fn press(&mut self, p: (f32, f32)) {
        assert!(self.ed(|ed, cx, s, l| ed.press(cx, s, l, p.0, p.1)));
    }

    fn drag(&mut self, p: (f32, f32)) {
        self.ed(|ed, cx, s, l| ed.drag(cx, s, l, p.0, p.1));
    }

    fn release(&mut self) {
        self.ed(|ed, cx, s, _| ed.release(cx, s));
    }

    /// Press, ten moves, release.
    fn pull(&mut self, from: (f32, f32), dx: f32, dy: f32) {
        self.press(from);
        for i in 1..=10 {
            let k = i as f32 / 10.0;
            self.drag((from.0 + dx * k, from.1 + dy * k));
        }
        self.release();
    }

    fn hover(&mut self, p: (f32, f32)) {
        let lanes = [self.g.clone()];
        let ed = &mut self.ed;
        self.s.arrangement.with_untracked(|a| {
            ed.hover(a, &lanes, p.0, p.1);
            ed.hover_handles(a, &lanes, false, p.0, p.1);
        });
    }

    /// Where handle `h` of the selection is.
    fn at(&self, h: Handle) -> (f32, f32) {
        let sel = self.ed.sel.as_ref().unwrap();
        self.s.arrangement.with_untracked(|a| {
            let q = self.ed.handles.quad(a, &self.g, (sel.t0, sel.t1)).unwrap();
            lane_warp::spots(a, &self.g, &q).into_iter().find(|s| s.0 == h).unwrap().1
        })
    }

    fn x(&self, t: u32) -> f32 {
        self.s.arrangement.with_untracked(|a| a.view.tick_to_x(t as f64) as f32)
    }

    fn points(&self) -> Points {
        self.s.arrangement.with_untracked(|a| a.automation.get(&self.g.key).map_or(Vec::new(), |e| e.points.iter().map(|p| (p.t, p.v)).collect()))
    }

    fn sel(&self) -> Option<(u32, u32)> {
        self.ed.sel.as_ref().map(|s| (s.t0, s.t1))
    }
}

fn song() -> App {
    App::new(&[(0, 0.5), (2 * BAR, 0.5), (3 * BAR, 0.25), (4 * BAR, 0.5), (6 * BAR, 0.5)])
}

const ALL: [Handle; 8] = [Handle::Top, Handle::Bottom, Handle::Left, Handle::Right, Handle::TopLeft, Handle::TopRight, Handle::BottomLeft, Handle::BottomRight];

// ── One undo step, through the app's events ──

#[test]
fn every_handle_is_one_undo_step() {
    for h in ALL {
        let mut app = song();
        let before = app.points();
        let at = app.at(h);
        app.pull(at, app.x(BAR) - app.x(0), -20.0);
        let after = app.points();
        assert!(after != before, "{h:?}: it did something");
        app.send(AppEvent::Undo);
        assert_eq!(app.points(), before, "{h:?}: one undo takes all of it back");
        app.send(AppEvent::Redo);
        assert_eq!(app.points(), after, "{h:?}: one redo brings it back");
    }
}

/// A press and release on a handle is no edit, and no undo step: the next undo
/// is the edit before it.
#[test]
fn a_click_on_a_handle_is_nothing() {
    for h in ALL {
        let mut app = song();
        let first = app.points();
        let at = app.at(Handle::Top);
        app.pull(at, 0.0, 20.0);
        let before = app.points();
        let at = app.at(h);
        app.press(at);
        app.drag((at.0 + 2.0, at.1 + 2.0));
        app.release();
        assert_eq!((app.points(), app.sel()), (before, Some(SEL)), "{h:?}");
        app.send(AppEvent::Undo);
        assert_eq!(app.points(), first, "{h:?}");
    }
}

// ── What a press takes ──

/// A breakpoint under a handle: the handle is drawn on top, so the press is
/// its. A click there deletes nothing.
#[test]
fn a_handle_goes_before_a_breakpoint_under_it() {
    for h in ALL {
        let mut app = song();
        let at = app.at(h);
        let g = app.g.clone();
        app.s.arrangement.update(|a| {
            let t = a.view.x_to_tick(at.0 as f64) as u32;
            a.automation.edit(&g.key).add(t, g.v_of(at.1));
        });
        app.send(AppEvent::Commit);
        let before = app.points();
        app.hover(at);
        assert_eq!(app.ed.handles.hot, Some(h));
        assert_eq!(app.ed.hover.as_ref().unwrap().1, None, "{h:?}: the breakpoint isn't lit under it");
        app.press(at);
        app.release();
        assert_eq!((app.points(), app.sel()), (before, Some(SEL)), "{h:?}");
    }
}

#[test]
fn a_handle_goes_before_the_line_and_the_selection() {
    // Flat lines at the top, the middle and the bottom handles' heights.
    for h in ALL {
        let mut app = song();
        let at = app.at(h);
        let g = app.g.clone();
        app.s.arrangement.update(|a| {
            let v = g.v_of(at.1);
            *a.automation.edit(&g.key) = Envelope::new(vec![Pt::new(0, v), Pt::new(8 * BAR, v)]);
        });
        let before = app.points();
        app.press(at);
        app.release();
        assert_eq!((app.points(), app.sel()), (before, Some(SEL)), "{h:?}: no breakpoint added, still selected");
    }
}

/// Beside the handles everything is as it was: a breakpoint on the selection's
/// edge is clicked away, and a press outside ends the selection.
#[test]
fn off_the_handles_the_lane_is_as_before() {
    let mut app = song();
    let g = app.g.clone();
    let (x, v) = (app.x(SEL.0), au::denorm(&g.param, 0.5));
    app.press((x, g.y_of(v)));
    app.release();
    assert_eq!(app.points().len(), 4, "the edge's breakpoint is deleted");

    let mut app = song();
    let before = app.points();
    app.press((app.x(5 * BAR), g.top + 8.0));
    app.release();
    assert_eq!((app.points(), app.sel()), (before, None));
}

#[test]
fn draw_mode_draws_where_a_handle_would_be() {
    let mut app = song();
    let before = app.points();
    app.s.piano.update(|p| p.draw = true);
    let at = app.at(Handle::Top);
    app.press(at);
    app.release();
    assert!(app.points() != before && app.sel().is_none());
}

#[test]
fn a_double_click_on_a_handle_adds_no_breakpoint() {
    for h in ALL {
        let mut app = song();
        let before = app.points();
        let at = app.at(h);
        app.press(at);
        app.release();
        app.press(at);
        assert!(app.ed(|ed, cx, s, l| ed.double_click(cx, s, l, at.0, at.1)));
        app.release();
        assert_eq!(app.points(), before, "{h:?}");
    }
    // Control: between the handles it does.
    let mut app = song();
    let n = app.points().len();
    let p = (app.x(5 * BAR), app.g.top + 8.0);
    app.ed(|ed, cx, s, l| ed.double_click(cx, s, l, p.0, p.1));
    assert_eq!(app.points().len(), n + 1);
}

// ── The modifiers, as the window reports them ──

#[test]
fn alt_mirrors_and_the_bypass_key_leaves_the_grid() {
    let mut app = song();
    let at = app.at(Handle::Right);
    app.mods(Modifiers::ALT);
    let dx = app.x(BAR) - app.x(0);
    app.pull(at, dx, 0.0);
    let (l, r) = app.sel().unwrap();
    assert!(l < SEL.0 && r > SEL.1, "both edges: {l} {r}");
    assert_eq!(SEL.0 - l, r - SEL.1, "by the same amount");

    let mut app = song();
    let at = app.at(Handle::Right);
    app.mods(if ui::shortcuts::MACOS { Modifiers::SUPER } else { Modifiers::ALT });
    app.pull(at, 7.0, 0.0);
    let want = SEL.1 as f64 + app.s.arrangement.with_untracked(|a| a.view.px_to_ticks(7.0));
    assert!((app.sel().unwrap().1 as f64 - want).abs() <= 1.0, "{:?} {want}", app.sel());
}

#[test]
fn shift_is_finer() {
    let moved = |m: Modifiers| {
        let mut app = song();
        let before = app.points();
        let at = app.at(Handle::Bottom);
        app.mods(m);
        app.pull(at, 0.0, -20.0);
        let v = |p: &Points| p.iter().find(|p| p.0 == 3 * BAR).unwrap().1;
        v(&app.points()) - v(&before)
    };
    let (plain, fine) = (moved(Modifiers::empty()), moved(Modifiers::SHIFT));
    assert!((plain / fine - 10.0).abs() < 0.2, "{plain} {fine}");
}

// ── The outline of an earlier transform ──

/// Hovering a handle shows the last transform, horizontal ones too; a click on
/// a handle that moved nothing is none, and one taken back exactly is none.
#[test]
fn an_earlier_transform_is_known_whatever_its_direction() {
    for h in ALL {
        let mut app = song();
        let transformed = |app: &App| {
            let sel = app.sel().unwrap();
            app.s.arrangement.with_untracked(|a| app.ed.handles.transformed(a, &app.g, sel))
        };
        assert!(!transformed(&app));
        let at = app.at(h);
        app.press(at);
        app.release();
        assert!(!transformed(&app), "{h:?}: a click");
        app.pull(at, app.x(BAR) - app.x(0), 16.0);
        assert!(transformed(&app), "{h:?}");
        app.send(AppEvent::Undo);
        assert!(!transformed(&app), "{h:?}: undone");
    }
}
