//! The headless UI tests' shared setup (T80): a `Context` prepared the way
//! the app's window backend prepares it, so a test lays out, hit-tests and
//! draws what the app does.
//!
//! `Application::new` (vizia_winit) calls `add_built_in_styles()` before it
//! runs the app's content: vizia's own layout and theme sheets (and its
//! built-in translations) come first and the app's stylesheet after them. A
//! bare `Context::new()` has none of them, so vizia's views lose their sizes
//! and `display` rules: a ScrollView's two Scrollbars each covered the whole
//! list and took every press on a row (T58b). Every headless UI test builds
//! its context here; `no_test_builds_a_bare_context` keeps it that way.

use vizia::prelude::*;

/// An empty context with what the window backend adds before the app's
/// content: vizia's built-in styles, then the root window's bookkeeping.
pub fn context() -> Context {
    let mut cx = Context::new();
    // Before any view or stylesheet of the app's own: it keeps the first three
    // sheets as vizia's and the rest as the user's, as `Application::new` does.
    cx.add_built_in_styles();
    cx.windows.insert(Entity::root(), WindowState::default());
    cx
}

/// The whole app built on [`context`], without the audio engine: a test
/// never opens the machine's audio output (opening it is slow, plays on the
/// owner's device and raced the engine's drop on macOS, EN1). The app then
/// runs as with `CARTWAVE_AUDIO=0`, whatever the environment says. No
/// headless test needs the engine (EN2); one that does builds on [`context`]
/// with `build_ui`.
pub fn app() -> Context {
    let mut cx = context();
    crate::build_ui_with(&mut cx, false);
    cx
}

#[cfg(test)]
mod tests {
    use super::*;
    use vizia::backend::{BackendContext, WindowDescription};
    use vizia::events::EventManager;

    const W: f32 = 400.0;
    const H: f32 = 300.0;

    /// The bounds of each Scrollbar of a ScrollView whose content overflows
    /// both ways, laid out in a `W`×`H` window.
    fn scrollbars(cx: Context) -> Vec<BoundingBox> {
        let mut cx = cx;
        ScrollView::new(&mut cx, |cx| {
            Element::new(cx).width(Pixels(2.0 * W)).height(Pixels(4.0 * H));
        })
        .width(Stretch(1.0))
        .height(Stretch(1.0));
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(W as u32, H as u32), 1.0);
        cx.set_window_size(Entity::root(), W, H);
        let mut ev = EventManager::new();
        for _ in 0..3 {
            ev.flush_events(cx.context(), |_| {});
            cx.process_style_updates();
            cx.process_visual_updates();
        }
        let c = cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let bars: Vec<Entity> = all.into_iter().filter(|e| ecx.get_view_with::<Scrollbar>(*e).is_some()).collect();
        bars.into_iter().map(|e| cx.cache().get_bounds(e)).collect()
    }

    /// With the built-in styles a scroll bar is a thin strip along one edge,
    /// so a press on the content reaches the content.
    #[test]
    fn scroll_bars_are_strips_as_in_the_app() {
        let bars = scrollbars(context());
        assert_eq!(bars.len(), 2, "a vertical and a horizontal bar: {bars:?}");
        for b in &bars {
            assert!(b.w > 0.0 && b.h > 0.0, "laid out: {b:?}");
            assert!(b.w <= 16.0 || b.h <= 16.0, "a strip, not the whole view: {b:?}");
        }
    }

    /// The fault the shared setup removes: without the built-in styles each
    /// bar covers the whole view (T58b measured 788×360 in a 788×360 list).
    #[test]
    fn a_bare_context_lays_out_bars_over_the_content() {
        let mut cx = Context::new();
        cx.windows.insert(Entity::root(), WindowState::default());
        let bars = scrollbars(cx);
        assert!(bars.iter().any(|b| b.w > 16.0 && b.h > 16.0), "a bar over the content: {bars:?}");
    }

    /// Every headless test in this crate builds its context through
    /// [`context`] or [`app`]: a bare `Context::new()` in a test lays out
    /// without vizia's styles and passes or fails for the wrong reason.
    #[test]
    fn no_test_builds_a_bare_context() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let needle = concat!("Context", "::new()");
        let mut found = Vec::new();
        let mut dirs = vec![root.join("src"), root.join("tests")];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("src/headless.rs") {
                    let text = std::fs::read_to_string(&p).unwrap();
                    for (i, line) in text.lines().enumerate() {
                        if line.contains(needle) {
                            found.push(format!("{}:{}", p.strip_prefix(root).unwrap().display(), i + 1));
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "use ui::headless::context() or app(): {found:?}");
    }
}
