//! The top bar's real layout (T28; UX.md TB7, TB8): the whole interface
//! built with no window, laid out by the toolkit at a window size and scale,
//! and the bar's boxes read back. The model reads its folders from the
//! environment, so it runs in a process of its own (as `audition_tests`).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::views::barfit;
use crate::{AppEvent, AppState, MIN_WINDOW_SIZE, TOPBAR_MIN_W};

const CHILD: &str = "CARTWAVE_TEST_BARFIT_CHILD";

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
fn nothing_in_the_bar_is_cut_or_overlaps() {
    in_child("barfit_tests::layout_in_its_own_process");
}

#[test]
fn the_toggle_is_a_setting() {
    in_child("barfit_tests::toggle_in_its_own_process");
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

/// Every control of the bar, left to right.
const IDS: [&str; 13] = [
    "key-arrangement",
    "key-mixer",
    "key-play",
    "key-stop",
    "key-record",
    "key-loop",
    "key-auto-arm",
    "key-re-enable",
    "key-lock-envelopes",
    "display",
    "key-tap",
    "spectrum",
    "cpu-mem",
];

impl App {
    fn new() -> App {
        let cx = crate::headless::app();
        App { cx: BackendContext::new(cx), ev: EventManager::new() }
    }

    fn flush(&mut self) {
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn lay_out(&mut self) {
        self.cx.process_style_updates();
        self.cx.process_visual_updates();
        self.flush();
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.flush();
    }

    /// Every shown control of the bar (id, left, right), in logical px, in a
    /// window `w` logical px wide at `scale`.
    fn boxes(&mut self, w: f32, scale: f32) -> Vec<(&'static str, f32, f32)> {
        self.cx.set_scale_factor(scale as f64);
        self.cx.set_window_size(Entity::root(), w * scale, 920.0 * scale);
        self.lay_out();
        // The model reads the window's size on its tick.
        self.send(AppEvent::Tick);
        // Layout skips a hidden view and leaves its last box in the cache, so
        // every box is cleared first: what has one afterwards was laid out.
        {
            let cx = EventContext::new(self.cx.context());
            for id in IDS {
                if let Some(e) = cx.resolve_entity_identifier(id) {
                    cx.cache.set_bounds(e, BoundingBox::default());
                }
            }
        }
        self.cx.set_window_size(Entity::root(), w * scale, 920.0 * scale);
        self.lay_out();
        let cx = EventContext::new(self.cx.context());
        let mut out = Vec::new();
        for id in IDS {
            let e = cx.resolve_entity_identifier(id).unwrap_or_else(|| panic!("no {id}"));
            let b = cx.cache.get_bounds(e);
            if b.w > 0.0 {
                // The control bar's band, below the in-window menu bar on Linux
                // (menubar::height() is 0 on Windows and macOS): as strict as before.
                let top = crate::menubar::height() * scale;
                assert!(b.h > 0.0 && b.y >= top && b.y + b.h <= top + 76.0 * scale, "{id} {b:?}");
                out.push((id, b.x / scale, (b.x + b.w) / scale));
            }
        }
        out
    }
}

#[test]
fn layout_in_its_own_process() {
    // Never on the user's folders, nor on their audio device.
    if !is_child() {
        return;
    }
    let mut app = App::new();
    let min = MIN_WINDOW_SIZE.0;
    assert_eq!(min, TOPBAR_MIN_W, "the top bar sets the minimum width");
    let mut widths: Vec<u32> = (min..1508).step_by(4).collect();
    widths.extend([min + 1, 1197, 1198, 1280, 1385, 1386, 1430, 1439, 1481, 1482, 1680, 1920]);
    for scale in [1.0f32, 1.5] {
        for &w in &widths {
            // A real window is a whole number of device pixels wide.
            let w = (w as f32 * scale).round() / scale;
            let at_min = w == min as f32;
            let b = app.boxes(w, scale);
            // The owner's measuring widths (2026-12-02), the start size, the
            // minimum and a wide screen.
            if at_min || [1280.0, 1430.0, 1440.0, 1680.0, 1920.0].contains(&w) {
                println!("{w} px at {scale}: {b:?}");
            }
            // The layout rounds to device pixels.
            let eps = 1.0 / scale + 0.01;
            assert!(b[0].1 >= 16.0 - eps, "{w} at {scale}: cut at the left: {b:?}");
            assert!(b.last().unwrap().2 <= w - 16.0 + eps, "{w} at {scale}: cut at the right: {b:?}");
            // Nothing is squeezed: every key, TAP and the display keep their size.
            for (id, x0, x1) in &b {
                let want = match *id {
                    "spectrum" | "cpu-mem" => continue,
                    "display" => 560.0,
                    "key-tap" => 56.0,
                    _ => 40.0,
                };
                assert!((x1 - x0 - want).abs() <= eps, "{w} at {scale}: {id} is {} px, not {want}", x1 - x0);
            }
            for p in b.windows(2) {
                assert!(p[1].1 - p[0].2 >= 8.0 - eps, "{w} at {scale}: {} and {} overlap or touch", p[0].0, p[1].0);
            }
            // 12 px between the groups: keys, display, read-outs. The
            // transport never hides: every key, the display and TAP are there.
            let at = |id: &str| b.iter().find(|x| x.0 == id).copied();
            for id in &IDS[..11] {
                assert!(at(id).is_some(), "{w} at {scale}: {id} is hidden");
            }
            let lock = at("key-lock-envelopes").unwrap();
            let (display, tap) = (at("display").unwrap(), at("key-tap").unwrap());
            let before = display.1 - lock.2;
            assert!(before >= barfit::GAP - eps, "{w} at {scale}: {before} px before the display");
            // What shows matches the fit the model asked for.
            let fit = barfit::fit(w, true);
            assert_eq!(at("cpu-mem").is_some(), fit.cpu_mem, "{w} at {scale}: CPU / MEM");
            match at("spectrum") {
                Some(sp) => {
                    assert!((sp.2 - sp.1 - fit.spectrum).abs() <= eps, "{w} at {scale}: spectrum {sp:?}, fit {fit:?}");
                    let after = sp.1 - tap.2;
                    assert!(after >= barfit::GAP - eps, "{w} at {scale}: {after} px after TAP");
                }
                None => {
                    assert_eq!(fit.spectrum, 0.0, "{w} at {scale}: the spectrum is hidden");
                    // The display group keeps its 12 px on the right too.
                    let after = w - 16.0 - tap.2;
                    assert!(after >= barfit::GAP - eps, "{w} at {scale}: {after} px after TAP");
                }
            }
            // At the constant nothing is left over either: with every
            // utility collapsed, the keys, the display and TAP fill it to
            // within the 4 px grid.
            if at_min {
                assert!(at("spectrum").is_none() && at("cpu-mem").is_none(), "{min} px: a utility is still shown: {b:?}");
                let after = w - 16.0 - tap.2;
                let slack = before + after - 2.0 * barfit::GAP;
                assert!(slack < 4.0, "{min} px and the content disagree: {slack} px over");
            }
        }
    }
}

/// The real model: a setting, so no undo step and no unsaved mark, from the
/// key's action and the menu's alike.
#[test]
fn toggle_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::new();
    app.send(AppEvent::Commit);
    let look = |app: &mut App| {
        let mut r = None;
        app.cx.with_current(Entity::root(), |cx| {
            let m = cx.data::<AppState>();
            let shown = m.s.settings.with_untracked(crate::views::lockkey::lit);
            r = Some((m.settings.lock_envelopes, shown, m.history.can_undo(), m.s.dirty.get_untracked()));
        });
        r.unwrap()
    };
    let before = look(&mut app);
    assert!(!before.0 && !before.1);
    app.send(AppEvent::Run(crate::views::lockkey::ACTION));
    assert_eq!(look(&mut app), (true, true, before.2, before.3));
    app.send(AppEvent::Run(crate::shortcuts::Action::LockEnvelopes));
    assert_eq!(look(&mut app), before, "the menu's command takes it off again");
}

#[test]
fn the_read_outs_give_way_in_order() {
    use crate::theme::tokens::SPECTRUM_W;
    let f = |w: f32| {
        let f = barfit::fit(w, true);
        (f.spectrum, f.cpu_mem)
    };
    assert_eq!(f(1920.0), (SPECTRUM_W, true));
    // SN11: CPU / MEMORY is 112 px (84 with "MEM"), so each step is 28 px wider.
    // SN7: the export key (40 px and its 12 px gap) comes first, so every
    // step is 52 px wider than before it (1482 → 1534, 1386 → 1438, 1198 → 1250).
    assert_eq!(f(1534.0), (SPECTRUM_W, true), "everything, 12 px apart");
    assert_eq!(f(1533.0), (208.0, true), "a bar at a time");
    assert_eq!(f(1440.0), (120.0, true), "the start size");
    assert_eq!(f(1438.0), (120.0, true));
    assert_eq!(f(1437.0), (SPECTRUM_W, false), "then CPU / MEMORY");
    assert_eq!(f(1250.0), (56.0, false), "the spectrum's last 4 bars");
    assert_eq!(f(1249.0), (0.0, false), "then the spectrum");
    // The owner's measuring widths (2026-12-02).
    assert_eq!(f(1680.0), (SPECTRUM_W, true));
    assert_eq!(f(1430.0), (SPECTRUM_W, false));
    assert_eq!(f(1280.0), (80.0, false));
    assert_eq!(f(TOPBAR_MIN_W as f32), (0.0, false));
    // Without the automation keys (a dev hook) the old minimum shows CPU /
    // MEMORY and all but 10 bars; everything from 1376 px.
    assert_eq!(barfit::fit(1296.0, false), barfit::BarFit { spectrum: 136.0, cpu_mem: true });
    assert_eq!(barfit::fit(1376.0, false), barfit::BarFit { spectrum: SPECTRUM_W, cpu_mem: true });
    // The whole mix is in a narrow spectrum: every band, in order, once.
    for w in [216.0, 200.0, 152.0, 120.0, 56.0] {
        let n = barfit::bars(w);
        assert!(12.0 + n as f32 * 8.0 - 4.0 <= w - 8.0, "{n} bars in {w}");
        let all: Vec<usize> = (0..n).flat_map(|k| barfit::bands(k, n)).collect();
        assert_eq!(all, (0..24).collect::<Vec<_>>(), "{w}");
        assert!((0..n).all(|k| !barfit::bands(k, n).is_empty()), "{w}: a bar with no band");
    }
    assert_eq!(barfit::bars(216.0), 24);
    assert_eq!(barfit::bars(120.0), 12);
}

/// The owner's order (2026-12-02): as the window narrows the right-hand
/// utilities collapse first, then labels shorten; the transport never hides.
/// The keys, the display and TAP have one fixed size (`barfit`), so every
/// allowed width is in the first stage: the minimum is where the utilities
/// have all collapsed, and no label ever needs to shorten.
#[test]
fn the_utilities_collapse_first_and_nothing_else_gives_way() {
    let utilities = |w: f32| {
        let f = barfit::fit(w, true);
        f.spectrum + if f.cpu_mem { barfit::GAP + crate::views::topbar::CPU_MEM_W } else { 0.0 }
    };
    // Narrowing never widens the utilities (the spectrum can widen again
    // once CPU / MEM has gone, but together they only shrink).
    let mut last = utilities(1920.0);
    for w in (TOPBAR_MIN_W..=1920).rev() {
        let u = utilities(w as f32);
        assert!(u <= last, "{w} px: the utilities widen from {last} to {u} as the window narrows");
        last = u;
    }
    // At the minimum they have all gone, and the keys, the display and TAP
    // fill the bar: the minimum is their width on the 4 px grid.
    assert_eq!(utilities(TOPBAR_MIN_W as f32), 0.0, "a utility is left at the minimum");
    let fixed = barfit::fixed_w(true);
    assert_eq!(TOPBAR_MIN_W as f32, (fixed / 4.0).ceil() * 4.0, "the minimum is the fixed controls' width ({fixed}) on the grid");
    // And the window's minimum is the bar's, not wider: 1280 px is allowed.
    assert_eq!(MIN_WINDOW_SIZE.0, TOPBAR_MIN_W);
    assert!(MIN_WINDOW_SIZE.0 <= 1280);
}
