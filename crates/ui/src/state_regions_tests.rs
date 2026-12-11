//! The state file lists only what shows (LX8; the basics line WN-01 on the
//! hub). A view hidden with `Display::None` keeps the bounds of its last
//! layout, so in the narrowest window the export key and CPU / MEMORY, gone
//! from the top bar, were still listed where they were at the old width,
//! past the window's right edge. The whole app with no window writes its
//! state file (`CARTWAVE_STATE_OUT`, dev mode) at 1440 and then at 1144 px.

use std::path::Path;
use std::time::Duration;

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::{state_out, AppEvent};

const CHILD: &str = "CARTWAVE_TEST_STATE_REGIONS_CHILD";

fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env("CARTWAVE_AUDIO", "0")
        // The state file is a dev-mode hook: on in a debug build, and in a
        // release build (the gates' test-release) only through CARTWAVE_DEV.
        .env("CARTWAVE_DEV", "1")
        .env("CARTWAVE_STATE_OUT", dir.join("state.json"))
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
fn the_state_file_leaves_out_what_the_narrowest_window_hides() {
    in_child("state_regions_tests::regions_at_two_widths_in_their_own_process");
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    fn open(w: f32, h: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.resize(w, h);
        app
    }

    /// The window at `w` x `h`, then two ticks with their layouts (the first
    /// sets what the bar shows, the second's layout shows it), each tick
    /// after the state file's gap so it writes.
    fn resize(&mut self, w: f32, h: f32) {
        self.cx.set_window_size(Entity::root(), w, h);
        for _ in 0..2 {
            self.lay_out();
            std::thread::sleep(state_out::MIN_GAP + Duration::from_millis(10));
            self.cx.with_current(Entity::root(), |cx| cx.emit(AppEvent::Tick));
            self.ev.flush_events(self.cx.context(), |_| {});
        }
        self.lay_out();
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.ev.flush_events(self.cx.context(), |_| {});
        }
    }

    /// The state file's window width and its regions (name, [x, y, w, h]).
    fn state(&self) -> (i64, Vec<(String, [i64; 4])>) {
        let path = std::env::var_os("CARTWAVE_STATE_OUT").expect("set by in_child");
        let text = std::fs::read_to_string(Path::new(&path)).expect("the state file is written");
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let regions = v["regions"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, r)| {
                let n = |i: usize| r[i].as_i64().unwrap();
                (k.clone(), [n(0), n(1), n(2), n(3)])
            })
            .collect();
        (v["window"]["w"].as_i64().unwrap(), regions)
    }
}

#[test]
fn regions_at_two_widths_in_their_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let names = |r: &[(String, [i64; 4])]| r.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>();
    let mut app = App::open(1440.0, 920.0);
    let (w, r) = app.state();
    assert_eq!(w, 1440);
    for want in [state_out::EXPORT_KEY, "cpu-mem"] {
        assert!(names(&r).iter().any(|k| k == want), "{want} isn't listed at 1440 px: {:?}", names(&r));
    }

    // The narrowest window: the bar has room for its fixed controls only.
    let (mw, mh) = crate::MIN_WINDOW_SIZE;
    app.resize(mw as f32, mh as f32);
    let (w, r) = app.state();
    assert_eq!(w, mw as i64, "the state file is the narrow window's");
    for gone in [state_out::EXPORT_KEY, "cpu-mem"] {
        assert!(!names(&r).iter().any(|k| k == gone), "{gone} is listed at {w} px though the bar hides it: {:?}", r);
    }
    // Nothing listed runs past the window's right edge.
    let past: Vec<_> = r.iter().filter(|(_, b)| b[2] > 0 && b[0] + b[2] > w).collect();
    assert!(past.is_empty(), "listed past the right edge at {w} px: {past:?}");
}
