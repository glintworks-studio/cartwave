//! The arrangement's view on the real interface (BA13): the whole app built
//! with no window, sent the wheel and the view keys, and read back. Each test
//! runs in a process of its own, as `piano_scroll_tests` (the model reads its
//! folders from the environment).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::shortcuts::Action;
use crate::state::{self, TICKS_PER_BAR};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_ARR_VIEW_CHILD";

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

#[test]
fn the_wheel_scrolls_over_the_ruler_overview_and_main_and_pauses_follow() {
    in_child("arr_view_tests::wheel_in_its_own_process");
}

#[test]
fn fit_shows_the_whole_song_and_h_fits_the_tracks() {
    in_child("arr_view_tests::fit_in_its_own_process");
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
        // The model reads the window's size on its tick.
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

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.flush();
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    fn view(&mut self) -> state::Viewport {
        self.state(|s| s.s.arrangement.with_untracked(|a| a.view))
    }

    /// The centre of the first view of type `V` (logical px).
    fn centre<V: View>(&mut self) -> (f32, f32) {
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<V>(*e).is_some()).expect("the view is built");
        let b = self.cx.cache().get_bounds(e);
        assert!(b.w > 0.0 && b.h > 0.0, "laid out: {b:?}");
        (b.x + b.w * 0.5, b.y + b.h * 0.5)
    }

    fn wheel_at(&mut self, (x, y): (f32, f32), sy: f32) {
        self.window(WindowEvent::MouseMove(x, y));
        self.window(WindowEvent::MouseScroll(0.0, sy));
    }

    fn paused(&mut self) -> bool {
        self.state(|s| s.s.follow_paused.get_untracked())
    }
}

#[test]
fn wheel_in_its_own_process() {
    if !is_child() {
        return;
    }
    use crate::views::{main_track::MainLane, overview::Overview, ruler::Ruler};
    let mut app = App::open(1440.0, 920.0);
    // Zoomed in, so there is time to scroll to.
    app.state(|s| s.s.arrangement.update(|a| a.view = state::Viewport { px_per_tick: 160.0 / TICKS_PER_BAR as f64, scroll_ticks: 0.0 }));
    let places = [("ruler", app.centre::<Ruler>()), ("overview", app.centre::<Overview>()), ("main", app.centre::<MainLane>())];
    for (name, at) in places {
        assert!(!app.paused(), "{name}: Follow isn't paused before");
        let t0 = app.view().scroll_ticks;
        // A notch down scrolls later, as over the lanes.
        app.wheel_at(at, -2.0);
        assert!(app.view().scroll_ticks > t0, "{name}: the wheel scrolled in time");
        assert!(app.paused(), "{name}: a hand scroll pauses Follow");
        // Switching Follow (off and on) ends the pause.
        app.send(AppEvent::TogglePianoFollow);
        app.send(AppEvent::TogglePianoFollow);
    }
    // Ctrl + wheel up over the ruler zooms in, as over the lanes.
    let z0 = app.view().px_per_bar();
    *app.cx.modifiers() = Modifiers::CTRL;
    app.wheel_at(places[0].1, 2.0);
    *app.cx.modifiers() = Modifiers::empty();
    assert!(app.view().px_per_bar() > z0, "Ctrl + wheel over the ruler zooms in");
}

#[test]
fn fit_in_its_own_process() {
    if !is_child() {
        return;
    }
    // A narrow window: the song (the demo, 32 bars) has to zoom out past
    // the old floor of 24 px a bar to fit (AR-20, AR-23: bars 3.7 .. 30.3).
    let mut app = App::open(1000.0, 920.0);
    let (end, w) = app.state(|s| (s.song_fit_end(), s.s.arrangement.with_untracked(|a| a.view_w)));
    assert!(end >= 16 * TICKS_PER_BAR && w < end as f32 / TICKS_PER_BAR as f32 * 24.0, "the song doesn't fit at 24 px a bar: {end} ticks, {w} px");
    for a in [Action::ZoomToFit, Action::FitSong] {
        app.state(|s| s.s.arrangement.update(|a| a.view = state::Viewport { px_per_tick: 160.0 / TICKS_PER_BAR as f64, scroll_ticks: 3.0 * TICKS_PER_BAR as f64 }));
        app.send(AppEvent::Run(a));
        let v = app.view();
        assert_eq!(v.scroll_ticks, 0.0, "{a:?}: from the song's start");
        assert!(v.x_to_tick(w as f64) >= end as f64, "{a:?}: to its end ({} of {end})", v.x_to_tick(w as f64));
    }

    // H is the arrangement's key for it (the piano roll's H fits its notes).
    use crate::shortcuts::{lookup, Ctx};
    assert_eq!(lookup(Code::KeyH, &Modifiers::empty(), Ctx::Arrangement), Some(Action::FitTracks));
    assert_eq!(lookup(Code::KeyH, &Modifiers::empty(), Ctx::PianoRoll), Some(Action::FitHeight));

    // H: the eight tracks share the height (taller than the smallest row);
    // H again, the heights before.
    let heights = |app: &mut App| app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.height).collect::<Vec<f32>>()));
    let before = heights(&mut app);
    app.state(|s| s.s.arrangement.update(|a| a.lanes[1].height = 120.0));
    let tall = heights(&mut app);
    app.send(AppEvent::Run(Action::FitTracks));
    let fit = heights(&mut app);
    assert!(fit.iter().all(|h| *h == fit[0]) && fit[0] > state::ROW_H_MIN, "every track the same height: {fit:?} (before {before:?})");
    let (sum, space) = app.state(|s| (s.s.arrangement.with_untracked(|a| a.lanes_height()), s.lane_viewport_h()));
    assert!(sum <= space && sum > space - fit.len() as f32 * (state::ROW_H_STEP + state::ROW_HAIRLINE), "they fill the height: {sum} of {space}");
    assert_eq!(app.state(|s| s.s.lane_scroll_max.get_untracked()), 0.0, "nothing to scroll");
    app.send(AppEvent::Run(Action::FitTracks));
    assert_eq!(heights(&mut app), tall, "H again: back");
}

#[test]
fn h_fits_many_tracks_as_compact_rows_and_follow_shows_its_pause() {
    in_child("arr_view_tests::compact_in_its_own_process");
}

#[test]
fn compact_in_its_own_process() {
    if !is_child() {
        return;
    }
    // BA16 / AR-24: more tracks than fit at 72 px; H shrinks them under the
    // old 72 px floor until every one fits, as Live's Optimize Arrangement
    // Height does, and a new track still comes at 72 px.
    let mut app = App::open(1000.0, 1200.0);
    for _ in 0..12 {
        app.send(AppEvent::Run(Action::InsertTrack));
    }
    let n = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.len()));
    assert!(n >= 20, "{n} tracks");
    let last = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.last().map(|l| l.height)));
    assert_eq!(last, Some(state::ROW_H_DEFAULT), "a new track is 72 px");
    app.lay_out();
    app.send(AppEvent::Tick);
    assert!(app.state(|s| s.s.lane_scroll_max.get_untracked()) > 0.0, "setup: the tracks overflow");
    app.send(AppEvent::Run(Action::FitTracks));
    let h = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].height));
    assert!((state::ROW_H_MIN..state::ROW_H_DEFAULT).contains(&h) && h % state::ROW_H_STEP == 0.0, "compact: {h}");
    let (sum, space) = app.state(|s| (s.s.arrangement.with_untracked(|a| a.lanes_height()), s.lane_viewport_h()));
    assert_eq!(app.state(|s| s.s.lane_scroll_max.get_untracked()), 0.0, "every track fits: {n} x {h}: {sum} of {space}");

    // Follow paused by a hand scroll: the switch takes it back up rather
    // than turning it off (Live's greyed Follow switch).
    app.state(|s| s.s.piano.update(|p| p.follow = true));
    app.state(|s| s.s.follow_paused.set(true));
    assert!(crate::follow_help(true, true).starts_with("Follow is paused"), "the hover line says so");
    app.send(AppEvent::TogglePianoFollow);
    assert!(!app.paused() && app.state(|s| s.s.piano.with_untracked(|p| p.follow)), "un-paused, still on");
    app.send(AppEvent::TogglePianoFollow);
    assert!(!app.state(|s| s.s.piano.with_untracked(|p| p.follow)), "not paused: the switch turns it off");
}
