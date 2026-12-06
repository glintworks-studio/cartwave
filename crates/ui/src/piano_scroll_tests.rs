//! The piano roll's scrolling and header on the real interface (R13): the
//! whole app built with no window, laid out by the toolkit, sent the window
//! events a wheel, a trackpad and a mouse send, and read back. The model reads
//! its folders from the environment, so each test runs in a process of its own
//! (as `barfit_tests`).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_PIANO_SCROLL_CHILD";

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
fn the_wheel_scrolls_pitch_and_shift_scrolls_time() {
    in_child("piano_scroll_tests::wheel_in_its_own_process");
}

#[test]
fn the_scroll_bar_drags_the_rows() {
    in_child("piano_scroll_tests::bar_in_its_own_process");
}

#[test]
fn the_header_keeps_its_buttons() {
    in_child("piano_scroll_tests::header_in_its_own_process");
}

struct App {
    cx: BackendContext,
    ev: EventManager,
    scale: f32,
}

impl App {
    /// The app in a `w` x `h` logical px window at `scale`, with the first
    /// clip of the first track open in the piano roll.
    fn open(w: f32, h: f32, scale: f32) -> App {
        let cx = crate::headless::app();
        let mut app = App { cx: BackendContext::new(cx), ev: EventManager::new(), scale };
        app.size(w, h);
        let id = app.state(|s| {
            s.s.arrangement.with_untracked(|a| a.clips.iter().filter(|c| c.lane == 0).min_by_key(|c| c.start_ticks).map(|c| c.id))
        });
        app.send(AppEvent::OpenPiano(id.expect("a clip on the first track")));
        app.lay_out();
        app
    }

    fn size(&mut self, w: f32, h: f32) {
        self.cx.set_scale_factor(self.scale as f64);
        self.cx.set_window_size(Entity::root(), w * self.scale, h * self.scale);
        self.lay_out();
        // The model reads the window's size on its tick.
        self.send(AppEvent::Tick);
        self.lay_out();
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
    }

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.flush();
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    /// (top, scroll ticks, px per tick) of the piano roll's view.
    fn view(&mut self) -> (f32, f64, f64) {
        self.state(|s| s.s.piano.with_untracked(|p| (p.top, p.scroll_ticks, p.px_per_tick)))
    }

    /// The box of the view with `id`, in logical px.
    fn bounds(&mut self, id: &str) -> BoundingBox {
        let s = self.scale;
        let cx = EventContext::new(self.cx.context());
        let e = cx.resolve_entity_identifier(id).unwrap_or_else(|| panic!("no {id}"));
        let b = cx.cache.get_bounds(e);
        BoundingBox { x: b.x / s, y: b.y / s, w: b.w / s, h: b.h / s }
    }

    /// The pointer to (x, y) logical px of the window.
    fn point(&mut self, x: f32, y: f32) {
        let s = self.scale;
        self.window(WindowEvent::MouseMove(x * s, y * s));
    }

    fn mods(&mut self, m: Modifiers) {
        *self.cx.modifiers() = m;
    }

    /// The largest `top` for this pane: rows minus the rows that fit.
    fn max_top(&mut self) -> f32 {
        // Scroll far down; the view stops at the last row.
        self.window(WindowEvent::MouseScroll(0.0, -1000.0));
        let (top, ..) = self.view();
        self.window(WindowEvent::MouseScroll(0.0, 1000.0));
        top
    }
}

#[test]
fn wheel_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(1440.0, 920.0, scale);
        let roll = app.bounds("piano-roll");
        assert!(roll.w > 600.0 && roll.h > 200.0, "the piano roll is open: {roll:?}");
        // Over the note grid.
        app.point(roll.x + roll.w * 0.5, roll.y + roll.h * 0.4);
        let (top0, t0, ppt) = app.view();
        assert!(top0 > 3.0, "{scale}: opened mid-range ({top0})");

        // The wheel down one notch: 3 rows lower, time unchanged.
        app.window(WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(app.view(), (top0 + 3.0, t0, ppt), "{scale}: wheel down");
        // Up one notch: back.
        app.window(WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(app.view(), (top0, t0, ppt), "{scale}: wheel up");

        // The edges: no further than the first and last row, and back at once.
        app.window(WindowEvent::MouseScroll(0.0, 1000.0));
        assert_eq!(app.view().0, 0.0, "{scale}: stops at the highest row");
        app.window(WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(app.view().0, 3.0, "{scale}: no overshoot to scroll back from at the top");
        let max = app.max_top();
        assert!(max > 3.0, "{scale}: the rows overflow ({max})");
        app.window(WindowEvent::MouseScroll(0.0, -1000.0));
        assert_eq!(app.view().0, max, "{scale}: stops at the lowest row");
        app.window(WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(app.view().0, max - 3.0, "{scale}: no overshoot to scroll back from at the bottom");
        app.window(WindowEvent::MouseScroll(0.0, -1.0));

        // Shift + wheel down: later in time, rows unchanged (60 px a notch).
        app.mods(Modifiers::SHIFT);
        app.window(WindowEvent::MouseScroll(0.0, -2.0));
        let (top, t, _) = app.view();
        assert_eq!(top, max, "{scale}: Shift keeps the rows");
        assert!((t - (t0 + 120.0 / ppt)).abs() < 1e-6, "{scale}: Shift+wheel down scrolls later: {t}");
        // Shift with a sideways delta (macOS sends Shift+wheel that way).
        app.window(WindowEvent::MouseScroll(2.0, 0.0));
        assert!((app.view().1 - t0).abs() < 1e-6, "{scale}: Shift+sideways back");
        app.mods(Modifiers::empty());

        // A trackpad: pixel deltas arrive as fractions of a notch, both axes
        // in one event (left and up: content moves right and down).
        let (top, t, _) = app.view();
        app.window(WindowEvent::MouseScroll(-0.5, 0.25));
        let (top2, t2, _) = app.view();
        assert!((top2 - (top - 0.75)).abs() < 1e-5, "{scale}: a swipe scrolls rows smoothly: {top} -> {top2}");
        assert!((t2 - (t + 30.0 / ppt)).abs() < 1e-6, "{scale}: and time at once: {t} -> {t2}");

        // Ctrl / Cmd + wheel still zooms time.
        app.mods(Modifiers::CTRL);
        app.window(WindowEvent::MouseScroll(0.0, 1.0));
        let (top3, _, ppt3) = app.view();
        assert!((ppt3 / ppt - 1.15).abs() < 1e-9, "{scale}: Ctrl+wheel zooms: {ppt} -> {ppt3}");
        assert_eq!(top3, top2, "{scale}: zoom keeps the rows");
        app.mods(Modifiers::empty());
    }
}

#[test]
fn bar_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(1440.0, 920.0, scale);
        let roll = app.bounds("piano-roll");
        // From the top.
        app.point(roll.x + roll.w * 0.5, roll.y + roll.h * 0.4);
        app.window(WindowEvent::MouseScroll(0.0, 1000.0));
        let max = app.max_top();
        let (_, t0, _) = app.view();

        // The bar: 4 px wide, 4 px in from the grid's right edge, from 4 px
        // under the ruler (18) to 4 px over the grid's bottom (the volume
        // lane, 56 + 6, is below it).
        let x = roll.x + roll.w - 6.0;
        let (y0, y1) = (roll.y + 18.0 + 4.0, roll.y + roll.h - 62.0 - 4.0);
        let len = y1 - y0;
        // The thumb is at the top: grab it and drag it all the way down.
        app.point(x, y0 + 2.0);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.point(x, y0 + len * 0.5);
        let mid = app.view().0;
        assert!(mid > 0.0 && mid < max, "{scale}: half way: {mid} of {max}");
        app.point(x, y1 + 200.0);
        assert_eq!(app.view().0, max, "{scale}: the thumb stops at the lowest row");
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        assert_eq!(app.view().1, t0, "{scale}: the bar doesn't scroll time");
        let notes = app.state(|s| {
            let id = s.s.piano.with_untracked(|p| p.clip).unwrap();
            s.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.notes.len()))
        });

        // A press on the track above the thumb jumps there.
        app.point(x, y0 + 4.0);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        assert!(app.view().0 < max * 0.25, "{scale}: a press on the track jumps: {}", app.view().0);
        // A double-click on the bar adds no note.
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        app.window(WindowEvent::MouseDoubleClick(MouseButton::Left));
        let after = app.state(|s| {
            let id = s.s.piano.with_untracked(|p| p.clip).unwrap();
            s.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.notes.len()))
        });
        assert_eq!(after, notes, "{scale}: the bar takes presses, not the grid");
    }
}

#[test]
fn header_in_its_own_process() {
    if !is_child() {
        return;
    }
    // The longest read-outs: a piano row's and the noise rows' note.
    let long = [
        "C#3   period 1234   +12.3 cents".to_string(),
        "noise period index 15   (the Period control overrides the row)".to_string(),
    ];
    for scale in [1.0f32, 1.5] {
        for w in [crate::MIN_WINDOW_SIZE.0 as f32, 1280.0, 1440.0, 1920.0] {
            let mut app = App::open(w, 920.0, scale);
            for text in long.iter().chain([&String::new()]) {
                app.state(|s| s.s.piano.update(|p| p.hover = text.clone()));
                app.lay_out();
                let panel = app.bounds("piano-roll");
                let close = app.bounds("piano-close");
                let readout = app.bounds("piano-readout");
                let hint = app.bounds("piano-hint");
                let eps = 1.0 / scale + 0.01;
                let at = format!("{w} px at {scale} with {text:?}");
                // Close is whole and inside the panel, on the roll's right edge.
                assert!(close.w >= 40.0, "{at}: Close is squeezed: {close:?}");
                assert!(close.x + close.w <= panel.x + panel.w + eps, "{at}: Close is cut: {close:?} panel {panel:?}");
                // Left to right, nothing overlaps.
                assert!(readout.x + readout.w <= hint.x + eps, "{at}: read-out {readout:?} over hint {hint:?}");
                assert!(hint.x + hint.w <= close.x + eps, "{at}: hint {hint:?} over Close {close:?}");
                assert!(readout.w <= 280.0 + eps, "{at}: read-out wider than its slot: {readout:?}");
                println!("{at}: readout {:.0}+{:.0} hint {:.0}+{:.0} close {:.0}+{:.0}", readout.x, readout.w, hint.x, hint.w, close.x, close.w);
            }
        }
    }
}
