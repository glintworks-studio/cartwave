//! KB1: keys our vizia fork can't deliver aren't bound. The fork maps winit's
//! right Alt to no physical code (MK1's finding: it arrives as `NonConvert`),
//! so a binding to `Code::AltRight` could never fire; the in-window menu
//! bar's Alt toggle is the left Alt (and F10) only. That bar is drawn only
//! where `menubar::SHOWN` (Linux); on Windows and macOS the system's menu bar
//! has these keys, and the test checks none of them opens ours.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::AppState;

const CHILD: &str = "CARTWAVE_TEST_KEYS_CHILD";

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
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    fn open() -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), 1400.0, 1000.0);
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

    fn press(&mut self, code: Code, k: Key, mods: Modifiers) {
        *self.cx.modifiers() = mods;
        self.cx.emit_window_event(Entity::root(), WindowEvent::KeyDown(code, Some(k.clone())));
        self.cx.emit_window_event(Entity::root(), WindowEvent::KeyUp(code, Some(k)));
        *self.cx.modifiers() = Modifiers::empty();
        self.lay_out();
    }

    fn bar_open(&mut self) -> bool {
        self.cx.context().data::<AppState>().s.menubar.get_untracked().is_open()
    }
}

#[test]
fn the_menu_bar_s_alt_toggle_is_the_left_alt_only() {
    in_child("keys_tests::alt_in_its_own_process");
}

#[test]
fn alt_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    if !crate::menubar::SHOWN {
        // Windows and macOS: no in-window bar (`menubar::SHOWN`); the
        // system's own menu bar takes F10 and Alt, so none of them opens ours.
        for (code, k, m) in [(Code::F10, Key::F10, Modifiers::empty()), (Code::AltRight, Key::Alt, Modifiers::ALT), (Code::AltLeft, Key::Alt, Modifiers::ALT)] {
            app.press(code, k, m);
            assert!(!app.bar_open(), "{code:?}: no in-window menu bar here");
        }
        return;
    }
    app.press(Code::F10, Key::F10, Modifiers::empty());
    assert!(app.bar_open(), "F10 opens the menu bar");
    app.press(Code::AltRight, Key::Alt, Modifiers::ALT);
    assert!(app.bar_open(), "right Alt isn't bound: the bar stays open");
    app.press(Code::AltLeft, Key::Alt, Modifiers::ALT);
    assert!(!app.bar_open(), "left Alt leaves the bar");
}
