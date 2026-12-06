//! Dev mode (UX.md §4, F-02): debug keys (F3–F7) and every test-only hook
//! (`CARTWAVE_STRESS`, `CARTWAVE_PROJECT`, `CARTWAVE_FRAMELOG`, …) work only in a
//! debug build or with `CARTWAVE_DEV=1`. A release build without it ignores
//! them, so a stray key or variable can't swap the user's song for a test set.
//!
//! Plain configuration stays available in every build: `CARTWAVE_DATA_DIR`
//! (where settings and recovery live), `CARTWAVE_AUDIO=0` (no audio device) and
//! `CARTWAVE_VSYNC=0` (a measurement knob). They change no document.
//!
//! `CARTWAVE_STATE_OUT=<path>` (dev mode only, like the hooks above) keeps a
//! JSON snapshot of what a person sees at that path for tests that drive the
//! app with real input: the window, focus, hover, cursor, menus and dialogs,
//! the project, each editor's view and the transport (`state_out.rs`).
//!
//! Every name also works with its pre-rename `CHIPDAW_` prefix (an alias,
//! `engine::env`); dev mode prints a note when one is used.

/// Whether dev mode is on (decided once per process).
pub fn enabled() -> bool {
    engine::env::dev_mode()
}

/// A test hook's environment variable: its value in dev mode, else `None`.
pub fn var(name: &str) -> Option<String> {
    if enabled() {
        engine::env::var(name)
    } else {
        None
    }
}

/// `CARTWAVE_FROZEN_METERS=1`, read once: it is asked every frame, and each
/// environment lookup (two since the rename's aliases) costs more than the
/// frame's meter work (Batch 4c §2).
pub fn frozen_meters() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| var("CARTWAVE_FROZEN_METERS").is_some_and(|v| v == "1"))
}

/// `CARTWAVE_PLAYHEAD=<ticks>` (the playhead held while playing), read once.
pub fn fixed_playhead() -> Option<f64> {
    static AT: std::sync::OnceLock<Option<f64>> = std::sync::OnceLock::new();
    *AT.get_or_init(|| var("CARTWAVE_PLAYHEAD").and_then(|v| v.parse().ok()))
}

/// Dev mode: a stderr line for every mouse press, release, double- and
/// triple-click the window delivers, and the pointer leaving and entering
/// the window, before any view sees it, with the view under the pointer, so
/// a scenario run shows which events arrived, when and where to (T41).
/// Installed by `build_ui`.
pub fn log_mouse(cx: &mut vizia::prelude::Context) {
    if !enabled() {
        return;
    }
    let start = std::time::Instant::now();
    cx.add_global_listener(move |cx, event| {
        event.map(|we: &vizia::prelude::WindowEvent, meta| {
            use vizia::prelude::{GenerationalId, WindowEvent as W};
            // Enter and leave: only the window's own (the toolkit sends
            // per-view ones with no origin).
            if matches!(we, W::MouseEnter | W::MouseLeave) && meta.origin.is_null() {
                return;
            }
            let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
            if let Some(line) = mouse_line(we, x, y, start.elapsed().as_millis()) {
                eprintln!("{line} hovered {:?}", cx.hovered());
            }
        });
    });
}

/// The dev line for a mouse event (`None` for the others): what arrived,
/// the cursor in physical px and the time since launch in ms, when the UI
/// thread handled it (the clock the toolkit's double-click test uses).
pub fn mouse_line(we: &vizia::prelude::WindowEvent, x: f32, y: f32, ms: u128) -> Option<String> {
    use vizia::prelude::WindowEvent as W;
    let what = match we {
        W::MouseDown(b) => format!("down {b:?}"),
        W::MouseUp(b) => format!("up {b:?}"),
        W::MouseDoubleClick(b) => format!("double {b:?}"),
        W::MouseTripleClick(b) => format!("triple {b:?}"),
        W::MouseEnter => "window enter".into(),
        W::MouseLeave => "window leave".into(),
        _ => return None,
    };
    Some(format!("dev: mouse {what} {x:.0} {y:.0} t={ms}"))
}

/// Like [`var`], for paths.
pub fn var_os(name: &str) -> Option<std::ffi::OsString> {
    if enabled() {
        engine::env::var_os(name)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::mouse_line;
    use vizia::prelude::{MouseButton, WindowEvent};

    #[test]
    fn mouse_lines_name_presses_and_double_clicks() {
        let l = |we: WindowEvent| mouse_line(&we, 70.4, 318.6, 1234);
        assert_eq!(l(WindowEvent::MouseDown(MouseButton::Left)).as_deref(), Some("dev: mouse down Left 70 319 t=1234"));
        assert_eq!(l(WindowEvent::MouseUp(MouseButton::Right)).as_deref(), Some("dev: mouse up Right 70 319 t=1234"));
        assert_eq!(l(WindowEvent::MouseDoubleClick(MouseButton::Left)).as_deref(), Some("dev: mouse double Left 70 319 t=1234"));
        assert_eq!(l(WindowEvent::MouseTripleClick(MouseButton::Left)).as_deref(), Some("dev: mouse triple Left 70 319 t=1234"));
        assert_eq!(l(WindowEvent::MouseLeave).as_deref(), Some("dev: mouse window leave 70 319 t=1234"));
        assert_eq!(l(WindowEvent::MouseEnter).as_deref(), Some("dev: mouse window enter 70 319 t=1234"));
        assert_eq!(l(WindowEvent::MouseMove(70.0, 318.0)), None);
    }
}
