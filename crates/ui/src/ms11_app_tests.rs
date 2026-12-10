//! MS11 on the real interface (the whole app built with no window, as
//! `ms10_app_tests`; each test in a process of its own): at a 1366x768 and a
//! 1280x800 window, Melody, Harmony, Bass and Drums (the first four rows) fit
//! above the open bottom panel with the device box whole; selecting the clip
//! moves no row; a tall window gives the rows their height back.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_MS11_CHILD";

fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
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
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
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
    /// The app (the demo song) in a `w` x `h` logical px window.
    fn open(w: f32, h: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), w, h);
        app.lay_out();
        app.send(AppEvent::Tick);
        app.lay_out();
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

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }
}

fn first_clip(app: &mut App) -> u32 {
    let id = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.iter().find(|c| c.lane == 0).map(|c| c.id)));
    id.expect("the demo song has a clip on its first track")
}

fn row_tops(app: &mut App) -> Vec<f32> {
    app.state(|s| s.s.arrangement.with_untracked(|a| (0..=crate::state::FIT_ROWS).map(|i| a.lane_top(i)).collect()))
}

/// At a `w` x `h` window (the in-window menu bar included), the Studio side.
fn fits_at(w: f32, h: f32) {
    let mut app = App::open(w, h);
    app.send(AppEvent::SetSide(crate::parts::Side::Studio));
    app.tick();
    let before = row_tops(&mut app);
    let id = first_clip(&mut app);
    app.state(|s| s.s.arrangement.update(|a| a.selection = vec![id]));
    app.tick();
    assert!(app.state(|s| s.s.inspector.get_untracked()), "setup: a selected clip opens the bottom panel");
    let tops = row_tops(&mut app);
    assert_eq!(tops, before, "{w}x{h}: opening the panel moved the rows");
    // MS13: the rows fit once the panel has stayed open a double-click's time.
    std::thread::sleep(std::time::Duration::from_millis(600));
    app.tick();
    let tops = row_tops(&mut app);
    let (view, panel) = app.state(|s| (s.lane_viewport_h(), s.s.inspector_h.get_untracked()));
    let need = tops[crate::state::FIT_ROWS];
    assert!(need <= view, "{w}x{h}: four rows need {need} px, the lanes show {view} above a {panel} px panel");
    assert!(panel >= crate::theme::tokens::DEVICE_H + 12.0, "{w}x{h}: the device box and its top padding stay whole: {panel}");
    // The file and the undo history keep the chosen heights.
    let chosen = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].chosen_h()));
    assert_eq!(chosen, crate::state::ROW_H_DEFAULT);
    // A tall window: the rows' own height again.
    app.cx.set_window_size(Entity::root(), w, 1200.0);
    app.lay_out();
    app.tick();
    let h0 = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].height));
    assert_eq!(h0, crate::state::ROW_H_DEFAULT, "a tall window gives the row its height back");
}

#[test]
fn four_rows_fit_above_the_open_panel_at_1366x768() {
    in_child("ms11_app_tests::fit_768_in_its_own_process");
}

#[test]
fn fit_768_in_its_own_process() {
    if !is_child() {
        return;
    }
    fits_at(1366.0, 768.0);
}

#[test]
fn four_rows_fit_above_the_open_panel_at_1280x800() {
    in_child("ms11_app_tests::fit_800_in_its_own_process");
}

#[test]
fn fit_800_in_its_own_process() {
    if !is_child() {
        return;
    }
    fits_at(1280.0, 800.0);
}

#[test]
fn the_default_window_keeps_full_rows() {
    in_child("ms11_app_tests::default_in_its_own_process");
}

#[test]
fn default_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 948.0);
    app.tick();
    let h = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.height).collect::<Vec<_>>()));
    assert!(h.iter().all(|h| *h == crate::state::ROW_H_DEFAULT), "rows at the default window: {h:?}");
}
