//! A click isn't undone by the toolkit's late pointer move (MS8; MS6's song
//! run, 6.2 and 6.3). After a relayout the toolkit sends itself a pointer
//! move at the place the pointer was then, through its own queue. When the
//! app is behind (just back from a system chooser), the window system's newer
//! moves and a press can come first: that old move then lands between the
//! press and the release, the release happens "elsewhere", and the click
//! does nothing (File ▸ Exit stayed open; the export key opened no dialog).
//! The whole app with no window, sent the window events in that order.

use std::time::Duration;

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_LATE_MOVE_CHILD";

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

#[test]
fn a_late_move_between_press_and_release_doesnt_undo_the_click() {
    in_child("late_move_tests::export_key_in_its_own_process");
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    fn open() -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), 1440.0, 920.0);
        app.lay_out();
        app.cx.with_current(Entity::root(), |cx| cx.emit(AppEvent::Tick));
        app.lay_out();
        app
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.ev.flush_events(self.cx.context(), |_| {});
        }
    }

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn center(&mut self, id: &str) -> (f32, f32) {
        let cx = EventContext::new(self.cx.context());
        let e = cx.resolve_entity_identifier(id).expect("built");
        let b = cx.cache.get_bounds(e);
        (b.x + b.w / 2.0, b.y + b.h / 2.0)
    }

    fn dialog(&mut self) -> bool {
        self.cx.context().data::<AppState>().s.export_dlg.with_untracked(|d| d.is_some())
    }

    fn close(&mut self) {
        self.cx.context().data::<AppState>().s.export_dlg.set(None);
        self.lay_out();
    }
}

#[test]
fn export_key_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    let key = app.center("key-export");
    let old = (key.0 - 600.0, 300.0);

    // The pointer comes from the lanes to the key and presses; the move the
    // toolkit sent itself while the pointer was on the lanes comes after the
    // press, then the release.
    app.window(WindowEvent::MouseMove(old.0, old.1));
    app.window(WindowEvent::MouseMove(key.0 - 1.0, key.1));
    app.window(WindowEvent::MouseMove(key.0, key.1));
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseMove(old.0, old.1));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    app.lay_out();
    assert!(app.dialog(), "the export key's click opened no dialog");
    app.close();

    // A person who presses the key and leaves it before letting go still
    // cancels the click (a new place, not an old one).
    app.window(WindowEvent::MouseMove(key.0, key.1));
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseMove(key.0 - 300.0, key.1 + 200.0));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    app.lay_out();
    assert!(!app.dialog(), "a release off the key still cancels");

    // Coming back to an old place later in a drag is a real move: it counts.
    app.window(WindowEvent::MouseMove(old.0, old.1));
    app.window(WindowEvent::MouseMove(key.0, key.1));
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    std::thread::sleep(Duration::from_millis(250));
    app.window(WindowEvent::MouseMove(old.0, old.1));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    app.lay_out();
    assert!(!app.dialog(), "a slow drag back to an old place is the person's own");
}
