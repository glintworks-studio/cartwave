//! MS13 on the real interface (the whole app built with no window, as
//! `ms11_app_tests`; each test in a process of its own): in a short window the
//! rows keep their own height while the bottom panel is closed, fit so four
//! show above it once it has stayed open for a double-click's time (never
//! between the two clicks of a double-click), and get their height back once
//! it closes. In the smallest window the panel gives what four rows of the
//! smallest height lack, and the panel's track is scrolled into view above it.

use std::time::Duration;

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::shortcuts::Action;
use crate::state::{FIT_ROWS, ROW_H_DEFAULT, ROW_H_MIN};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_MS13_CHILD";

fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!(
        "cartwave-{}-{}",
        test.replace("::", "-"),
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env("CARTWAVE_AUDIO", "0")
        .env_remove("CARTWAVE_NO_AUTO_KEYS")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    println!("{text}");
}

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    /// The app (the demo song) in a `w` x `h` logical px window, Studio side.
    fn open(w: f32, h: f32) -> App {
        let mut app = App {
            cx: BackendContext::new(crate::headless::app()),
            ev: EventManager::new(),
        };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), w, h);
        app.lay_out();
        app.send(AppEvent::Tick);
        app.lay_out();
        app.send(AppEvent::SetSide(crate::parts::Side::Studio));
        app.tick();
        app
    }

    fn flush(&mut self) {
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.flush();
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.flush();
        self.lay_out();
    }

    fn tick(&mut self) {
        self.send(AppEvent::Tick);
        self.send(AppEvent::Tick);
    }

    /// Past the platform's double-click interval, then a tick: what the
    /// person sees once a double-click could no longer happen.
    fn settle(&mut self) {
        std::thread::sleep(Duration::from_millis(600));
        self.tick();
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    fn select_clip_on(&mut self, lane: usize) {
        let id = self.state(|s| {
            s.s.arrangement
                .with_untracked(|a| a.clips.iter().find(|c| c.lane == lane).map(|c| c.id))
        });
        let id = id.unwrap_or_else(|| panic!("the demo song has a clip on track {}", lane + 1));
        self.state(|s| s.s.arrangement.update(|a| a.selection = vec![id]));
        self.tick();
        assert!(
            self.state(|s| s.s.inspector.get_untracked()),
            "setup: a selected clip opens the bottom panel"
        );
    }

    fn heights(&mut self) -> Vec<f32> {
        self.state(|s| {
            s.s.arrangement
                .with_untracked(|a| a.lanes.iter().map(|l| l.height).collect())
        })
    }

    fn tops(&mut self) -> Vec<f32> {
        self.state(|s| {
            s.s.arrangement
                .with_untracked(|a| (0..=FIT_ROWS).map(|i| a.lane_top(i)).collect())
        })
    }

    fn scroll(&mut self) -> f32 {
        self.state(|s| s.s.lane_scroll.get_untracked())
    }
}

#[test]
fn rows_have_their_own_height_while_the_panel_is_closed() {
    in_child("ms13_app_tests::closed_in_its_own_process");
}

/// (a) at 1366x768 (the menu bar included): closed, 72 px rows; a click that
/// opens the panel moves no row for a double-click's time, then four fit above
/// it; Esc closes it and, a double-click's time later, the rows are 72 again.
#[test]
fn closed_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1366.0, 768.0);
    assert!(
        !app.state(|s| s.s.inspector.get_untracked()),
        "setup: nothing selected, the panel closed"
    );
    let h = app.heights();
    assert!(
        h.iter().all(|h| *h == ROW_H_DEFAULT),
        "panel closed at 1366x768: the rows' own height, not {h:?}"
    );
    let before = app.tops();
    app.select_clip_on(0);
    assert_eq!(
        app.tops(),
        before,
        "a click that opens the panel moved the rows before a second click could land"
    );
    app.tick();
    assert_eq!(
        app.tops(),
        before,
        "still within the double-click time: the rows stay"
    );
    app.settle();
    let (view, tops, scroll) = (app.state(|s| s.lane_viewport_h()), app.tops(), app.scroll());
    assert!(
        tops[FIT_ROWS] - scroll <= view,
        "panel open: four rows need {} px, the lanes show {view}",
        tops[FIT_ROWS] - scroll
    );
    assert_eq!(scroll, 0.0, "track 1 was at the top and stays there");
    let chosen = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].chosen_h()));
    assert_eq!(chosen, ROW_H_DEFAULT, "the file keeps the chosen height");
    // Esc: the panel closes; the rows stay for a double-click's time, then grow back.
    let fitted = app.tops();
    app.send(AppEvent::Run(Action::Escape));
    app.tick();
    assert!(
        !app.state(|s| s.s.inspector.get_untracked()),
        "setup: Esc closes the panel"
    );
    assert_eq!(
        app.tops(),
        fitted,
        "closing the panel moved the rows at once"
    );
    app.settle();
    let h = app.heights();
    assert!(
        h.iter().all(|h| *h == ROW_H_DEFAULT),
        "panel closed again: rows back to their own height, not {h:?}"
    );
}

/// The smallest window the app allows, as `app`'s `main.rs` sets it: 720 px
/// below the in-window menu bar, where this build draws one (Linux: 748); on
/// Windows and macOS the system draws the bar, so 720. (A 748 px window there
/// is 28 px taller than the smallest: its rows fit at 28 px.)
fn smallest_h() -> f32 {
    crate::MIN_WINDOW_SIZE.1 as f32 + crate::menubar::height()
}

/// What the lanes and the panel share in the smallest window, on every
/// platform (`panel_fit_tests::SMALLEST_ROOM`).
const SMALLEST_ROOM: f32 = 439.0;

#[test]
fn the_smallest_window_fits_four_rows_too() {
    in_child("ms13_app_tests::smallest_in_its_own_process");
}

/// (b) at the smallest window the app allows (720 px below the 28 px menu
/// bar): four rows of the smallest height (24 px, a name strip) need 100 px;
/// the panel gives what they lack of its top padding (5 px), so they fit, and
/// the device box stays whole.
#[test]
fn smallest_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1366.0, smallest_h());
    let before = app.tops();
    app.select_clip_on(3);
    assert_eq!(app.tops(), before, "a click that opens the panel moved the rows before a second click could land");
    app.settle();
    let h = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[3].height));
    assert_eq!(h, ROW_H_MIN, "the rows go to the smallest row");
    let (view, scroll, tops) = (app.state(|s| s.lane_viewport_h()), app.scroll(), app.tops());
    let panel = app.state(|s| s.s.inspector_h.get_untracked());
    assert_eq!(view + panel, SMALLEST_ROOM, "setup: the smallest window's room (lanes {view} + panel {panel})");
    assert!(tops[FIT_ROWS] - scroll <= view, "four rows need {} px, the lanes show {view}", tops[FIT_ROWS] - scroll);
    assert_eq!(scroll, 0.0, "track 1 stays at the top");
    let panel = app.state(|s| s.s.inspector_h.get_untracked());
    assert!(panel >= crate::theme::tokens::DEVICE_H + 4.0, "the device box stays whole, 4 px of padding above it: {panel}");
}

#[test]
fn the_panels_track_scrolls_into_view_above_it() {
    in_child("ms13_app_tests::lower_track_in_its_own_process");
}

/// At 1366x768 a click on a clip below the four rows the panel leaves room for
/// (the song's last track with a clip): a double-click's time later the rows
/// fit and that track is scrolled into view above the panel.
#[test]
fn lower_track_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1366.0, 768.0);
    let lane = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.iter().map(|c| c.lane).max())).expect("the demo song has clips");
    app.select_clip_on(lane);
    app.settle();
    let (view, scroll) = (app.state(|s| s.lane_viewport_h()), app.scroll());
    let (top, bottom) = app.state(|s| s.s.arrangement.with_untracked(|a| (a.lane_top(lane), a.lane_top(lane + 1))));
    assert!(bottom > view, "setup: track {} ({top}..{bottom}) would be in view anyway ({view} px)", lane + 1);
    assert!(top >= scroll && bottom <= scroll + view, "track {} ({top}..{bottom}) isn't in view above the panel (lanes {scroll}..{})", lane + 1, scroll + view);
}

#[test]
fn a_panel_opening_under_the_pointer_waits_for_the_rows() {
    in_child("ms13_app_tests::under_pointer_in_its_own_process");
}

/// At 1366x768 the pointer on track 4's clip (below where the panel's top
/// comes): selecting it doesn't open the panel under the pointer before a
/// double-click's second click could land; a double-click's time later the
/// panel opens and the rows fit in the same frame, track 4 in view above it.
#[test]
fn under_pointer_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1366.0, 768.0);
    let (y, view) = app.state(|s| {
        let lanes_top = s.window_logical.1 - s.lane_viewport_h() - s.s.arrangement.with_untracked(crate::views::main_track::total_h) - crate::theme::tokens::STATUS_BAR_HEIGHT;
        (lanes_top + s.s.arrangement.with_untracked(|a| a.lane_top(3)) + 30.0, s.lane_viewport_h())
    });
    assert!(view > 292.0, "setup: the panel closed, the lanes {view} px");
    app.cx.emit_origin(WindowEvent::MouseMove(600.0, y));
    app.flush();
    app.tick();
    let before = app.tops();
    app.state(|s| s.s.arrangement.update(|a| a.selection = vec![a.clips.iter().find(|c| c.lane == 3).unwrap().id]));
    app.tick();
    assert!(!app.state(|s| s.s.inspector.get_untracked()), "the panel opened under the pointer (y {y}) before a second click could land");
    assert_eq!(app.tops(), before, "the rows moved before a second click could land");
    app.settle();
    assert!(app.state(|s| s.s.inspector.get_untracked()), "a double-click's time later the panel opens");
    let (view, scroll) = (app.state(|s| s.lane_viewport_h()), app.scroll());
    let (top, bottom) = app.state(|s| s.s.arrangement.with_untracked(|a| (a.lane_top(3), a.lane_top(4))));
    assert!(top >= scroll && bottom <= scroll + view, "track 4 ({top}..{bottom}) isn't in view above the panel (lanes {scroll}..{})", scroll + view);
}

#[test]
fn a_waiting_panel_opens_with_its_track_in_view() {
    in_child("ms13_app_tests::waiting_lower_in_its_own_process");
}

/// The pointer below where the panel's top comes, at the smallest window
/// (`smallest_h`), and the song's last track with a clip selected: a
/// double-click's time later the panel opens, the rows fit and that track is
/// scrolled into view above the panel (not clamped back by the closed panel's
/// lanes in the same frame).
#[test]
fn waiting_lower_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1366.0, smallest_h());
    app.cx.emit_origin(WindowEvent::MouseMove(600.0, 600.0));
    app.flush();
    app.tick();
    let lane = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.iter().map(|c| c.lane).max())).expect("the demo song has clips");
    assert!(lane >= crate::state::FIT_ROWS, "setup: the last track with a clip is below the four");
    app.state(|s| s.s.arrangement.update(|a| a.selection = vec![a.clips.iter().find(|c| c.lane == lane).unwrap().id]));
    app.tick();
    assert!(!app.state(|s| s.s.inspector.get_untracked()), "the panel opened under the pointer before a second click could land");
    app.settle();
    assert!(app.state(|s| s.s.inspector.get_untracked()), "a double-click's time later the panel opens");
    let (view, scroll) = (app.state(|s| s.lane_viewport_h()), app.scroll());
    let (top, bottom) = app.state(|s| s.s.arrangement.with_untracked(|a| (a.lane_top(lane), a.lane_top(lane + 1))));
    assert!(top >= scroll && bottom <= scroll + view, "track {} ({top}..{bottom}) isn't in view above the panel (lanes {scroll}..{})", lane + 1, scroll + view);
}
