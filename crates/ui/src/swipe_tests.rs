//! A trackpad's swipe in the arrangement (BA24, d-2026-12-07-4): a notch's
//! worth of small deltas with Alt is one height step (AR-28), and a diagonal
//! swipe over overflowing tracks moves time too (AR-07). The whole app,
//! built with no window; each test in a process of its own, as
//! `arr_view_tests` (the model reads its folders from the environment).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::input::WheelSteps;
use crate::state::{self, TICKS_PER_BAR};
use crate::views::{arrangement::Arrangement, chrome::TrackRow};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_SWIPE_CHILD";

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
    /// The app (the demo song) in a `w` x `h` logical px window at `scale`.
    fn open(w: f32, h: f32, scale: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(scale as f64);
        app.cx.set_window_size(Entity::root(), w * scale, h * scale);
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

    fn find<V: View>(&mut self) -> Entity {
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        all.into_iter().find(|e| ecx.get_view_with::<V>(*e).is_some()).expect("the view is built")
    }

    /// The centre of the first view of type `V` (physical px, what the
    /// pointer moves by).
    fn centre<V: View>(&mut self) -> (f32, f32) {
        let e = self.find::<V>();
        let b = self.cx.cache().get_bounds(e);
        assert!(b.w > 0.0 && b.h > 0.0, "laid out: {b:?}");
        (b.x + b.w * 0.5, b.y + b.h * 0.5)
    }

    fn notch(&mut self, at: (f32, f32), (x, y): (f32, f32)) {
        self.window(WindowEvent::MouseMove(at.0, at.1));
        self.window(WindowEvent::MouseScroll(x, y));
    }

    fn heights(&mut self) -> Vec<f32> {
        self.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.height).collect()))
    }
}

/// AR-28: a notch's worth of small deltas is one step, however it is split
/// (Windows precision touchpads: deltas below 120).
#[test]
fn small_deltas_add_up_to_whole_notches() {
    for parts in [2, 3, 5, 6, 10, 12, 24] {
        for sign in [1.0f32, -1.0] {
            let mut w = WheelSteps::default();
            let d = sign / parts as f32;
            let steps: Vec<i32> = (0..parts * 2).map(|_| w.steps(d)).collect();
            let total: i32 = steps.iter().sum();
            assert_eq!(total, 2 * sign as i32, "{parts} parts of {d}: {steps:?}");
            assert_eq!(steps.iter().filter(|&&n| n != 0).count(), 2, "one step per notch's worth: {steps:?}");
        }
    }
    let mut w = WheelSteps::default();
    assert_eq!(w.steps(1.0), 1, "a mouse notch is one step");
    assert_eq!(w.steps(-1.0), -1, "and back");
}

#[test]
fn a_notch_worth_of_alt_swipe_is_one_height_step() {
    in_child("swipe_tests::alt_swipe_in_its_own_process");
}

/// AR-28: a precision touchpad sends a notch as several small deltas
/// (Windows: six of 20/120). With Alt over a lane or a header they add up
/// to one height step, as one notch of a wheel does, not one step each.
#[test]
fn alt_swipe_in_its_own_process() {
    if !is_child() {
        return;
    }
    let step = crate::views::chrome::ROW_WHEEL_STEP;
    for scale in [1.0, 1.5] {
        let mut app = App::open(1440.0, 920.0, scale);
        for (name, at) in [("lane", app.centre::<Arrangement>()), ("header", app.centre::<TrackRow>())] {
            let h0 = app.heights();
            app.window(WindowEvent::MouseMove(at.0, at.1));
            *app.cx.modifiers() = Modifiers::ALT;
            for _ in 0..6 {
                app.window(WindowEvent::MouseScroll(0.0, 20.0 / 120.0));
            }
            *app.cx.modifiers() = Modifiers::empty();
            app.flush();
            let h1 = app.heights();
            let changed: Vec<(usize, f32)> =
                h0.iter().zip(&h1).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, b - a)).collect();
            assert_eq!(changed.len(), 1, "{name} at {scale}: one track changed height: {changed:?}");
            assert!(
                (changed[0].1 - step).abs() < 0.01,
                "{name} at {scale}: a notch's worth is one step of {step} px, not {}",
                changed[0].1
            );
            // A mouse notch is still one step.
            let h2 = app.heights();
            *app.cx.modifiers() = Modifiers::ALT;
            app.notch(at, (0.0, -1.0));
            *app.cx.modifiers() = Modifiers::empty();
            let h3 = app.heights();
            let back: f32 = h2.iter().zip(&h3).map(|(a, b)| b - a).sum();
            assert!((back + step).abs() < 0.01, "{name} at {scale}: a notch back is one step, not {back}");
        }
    }
}

#[test]
fn a_diagonal_swipe_over_the_lanes_moves_time_and_tracks() {
    in_child("swipe_tests::diagonal_in_its_own_process");
}

/// AR-07: with more tracks than fit, a diagonal swipe over the lanes
/// scrolls the tracks and time together (it moved the tracks only).
#[test]
fn diagonal_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 360.0, 1.0);
    app.state(|s| {
        s.s.arrangement.update(|a| a.view = state::Viewport { px_per_tick: 160.0 / TICKS_PER_BAR as f64, scroll_ticks: 0.0 })
    });
    assert!(app.state(|s| s.s.lane_scroll_max.get_untracked()) > 0.0, "setup: the tracks overflow");
    let at = app.centre::<Arrangement>();
    let view = |app: &mut App| app.state(|s| (s.s.arrangement.with_untracked(|a| a.view.scroll_ticks), s.s.lane_scroll.get_untracked()));
    let (t0, r0) = view(&mut app);
    // winit's sign: negative x and y show what is right of and below the view.
    app.notch(at, (-0.5, -0.5));
    let (t1, r1) = view(&mut app);
    assert!(t1 > t0, "time moved later: {t0} -> {t1}");
    assert!(r1 > r0, "the tracks moved down: {r0} -> {r1}");
}
