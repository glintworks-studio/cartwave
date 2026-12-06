//! What every in-app dialog shares (docs/qa/BASICS.md, DG; owner's answer
//! 2026-12-06): **one white default button**, Enter presses it, Esc closes
//! the dialog, and Tab / Shift+Tab move a visible focus ring through the
//! dialog's buttons in reading order without leaving the dialog (Space
//! presses the focused one). The reference: Live 12 manual, "Accessibility
//! and Keyboard Navigation" (Tab and Shift+Tab move between the options of
//! the Settings tabs, Ctrl/Option+Tab between the tabs, Esc closes them).
//!
//! Dialogs rebuild themselves when a choice changes, so the focused button
//! is remembered by its place in build order and put back after a rebuild.
//! A dialog that opens focuses its default button quietly (no ring until the
//! keyboard is used), so Tab starts inside it.

use std::cell::Cell;

use vizia::prelude::*;

thread_local! {
    /// The next button's place in the dialog being built.
    static NEXT: Cell<u32> = const { Cell::new(0) };
    /// The focused button's place (`None`: a dialog just opened).
    static FOCUS: Cell<Option<u32>> = const { Cell::new(None) };
    /// A place to focus at the next rebuild, with its ring (Ctrl+Tab).
    static WANT: Cell<Option<u32>> = const { Cell::new(None) };
    /// Whether the focus shows its ring (it came from the keyboard).
    static RING: Cell<bool> = const { Cell::new(false) };
    /// Whether a button of the dialog being built took the focus.
    static TOOK: Cell<bool> = const { Cell::new(false) };
    /// The open dialog's default button, while it can be pressed.
    static DEFAULT: Cell<Option<Entity>> = const { Cell::new(None) };
    /// The open dialog's frame (the focus falls back to it).
    static FRAME: Cell<Option<Entity>> = const { Cell::new(None) };
}

/// The first place of a part of a dialog that rebuilds on its own (Settings'
/// rows), so its places never collide with the head's.
pub const ROWS: u32 = 100;

/// The default button's place, whatever comes before it.
const DEFAULT_PLACE: u32 = u32::MAX;

/// No dialog is open: the next one starts on its default button.
pub fn closed() {
    FOCUS.set(None);
    WANT.set(None);
    RING.set(false);
    DEFAULT.set(None);
    FRAME.set(None);
}

/// A dialog (or its whole frame) is being built again.
pub fn begin() {
    NEXT.set(0);
    TOOK.set(false);
    DEFAULT.set(None);
    if let Some(w) = WANT.take() {
        FOCUS.set(Some(w));
        RING.set(true);
    }
}

/// A part of the dialog that rebuilds on its own starts its places at `base`.
pub fn scope(base: u32) {
    NEXT.set(base);
}

/// Focus the button at `place` (with its ring) when the dialog is next built.
pub fn want(place: u32) {
    WANT.set(Some(place));
}

/// The keyboard moved the focus (Tab): show the ring from now on; a click
/// hides it again.
pub fn ring(on: bool) {
    RING.set(on);
}

fn take_place() -> u32 {
    let at = NEXT.get();
    NEXT.set(at + 1);
    at
}

/// Whether a button at `at` takes the focus when it is built: it held the
/// focus before the rebuild, or it is the enabled default of a dialog that
/// just opened.
fn takes_focus(at: u32, focus: Option<u32>, default: bool, enabled: bool) -> bool {
    enabled && (focus == Some(at) || (focus.is_none() && default))
}

fn track<'a, V: View>(h: Handle<'a, V>, at: u32, default: bool) -> Handle<'a, V> {
    h.on_focus_in(move |_| FOCUS.set(Some(at))).on_build(move |cx| {
        let enabled = !cx.is_disabled();
        if default && enabled {
            DEFAULT.set(Some(cx.current()));
        }
        if takes_focus(at, FOCUS.get(), default, enabled) {
            let ring = RING.get() && FOCUS.get().is_some();
            cx.focus_with_visibility(ring);
            TOOK.set(true);
        }
    })
}

/// A button of the dialog: Tab reaches it in reading order, and it keeps the
/// focus when the dialog rebuilds.
pub fn place<'a, V: View>(h: Handle<'a, V>) -> Handle<'a, V> {
    let at = take_place();
    track(h, at, false)
}

/// The dialog's one white default button (Enter presses it). `None` for
/// `action`: shown but not pressable (it says why on its wrapper).
pub fn default_button<'a>(cx: &'a mut Context, text: &'static str, action: Option<fn(&mut EventContext)>) -> Handle<'a, Button> {
    // Its own place, outside build order: rows that come and go above it
    // (the checker's report) never hand its focus to another button.
    let at = DEFAULT_PLACE;
    let b = Button::new(cx, move |cx| Label::new(cx, text)).class("btn").class("default");
    let b = match action {
        Some(f) => b.on_press(f),
        None => b.disabled(true),
    };
    track(b, at, true)
}

/// The dialog's frame: Tab stays inside it; if no button took the focus
/// (its default can't be pressed), the frame holds it, so keys still can't
/// press anything behind the dialog.
pub fn frame<'a, V: View>(h: Handle<'a, V>) -> Handle<'a, V> {
    h.lock_focus_to_within().on_build(|cx| {
        FRAME.set(Some(cx.current()));
        if !TOOK.get() {
            cx.focus_with_visibility(false);
        }
    })
}

/// The dialog's keys. A frame keeps the keyboard inside it (the toolkit
/// stops key events at the focus lock), so the app's own key handler never
/// sees them: this model, built inside the frame, looks the key up in the
/// dialog context of the one shortcut table and hands the action to the app.
/// Nothing else gets through to the song (DG-16).
pub struct Keys;

impl Model for Keys {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| {
            if let WindowEvent::KeyDown(code, _) = we {
                let mods = *cx.modifiers();
                if *code == Code::Tab {
                    ring(true);
                }
                if let Some(a) = crate::shortcuts::lookup(*code, &mods, crate::shortcuts::Ctx::Modal) {
                    cx.emit(crate::AppEvent::DialogAction(a));
                }
                meta.consume();
            }
        });
    }
}

/// Enter in a dialog. `true`: the default button has the focus, and the
/// toolkit presses it itself when the key comes up. `false`: the caller does
/// the default's action; this moves the focus off the button the toolkit
/// would otherwise press on key-up (only the default button answers Enter).
pub fn enter(cx: &mut EventContext) -> bool {
    let default = DEFAULT.get();
    if default.is_some_and(|d| d == cx.focused()) {
        return true;
    }
    if let Some(e) = default.or(FRAME.get()) {
        let ring = RING.get();
        cx.with_current(e, |cx| cx.focus_with_visibility(ring));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_opens_on_its_default_and_keeps_the_focused_place() {
        // Just opened: only the enabled default takes the focus.
        assert!(takes_focus(3, None, true, true));
        assert!(!takes_focus(0, None, false, true));
        assert!(!takes_focus(3, None, true, false), "a disabled default never takes the focus");
        // Rebuilt after a choice: the button that had the focus takes it back, not the default.
        assert!(takes_focus(5, Some(5), false, true));
        assert!(!takes_focus(3, Some(5), true, true));
        // The default keeps its own place, so rows added above it never take its focus.
        assert!(takes_focus(DEFAULT_PLACE, Some(DEFAULT_PLACE), true, true));
        assert!(!takes_focus(0, Some(DEFAULT_PLACE), false, true));
    }

    #[test]
    fn places_count_in_build_order_and_ctrl_tab_wins_at_the_rebuild() {
        closed();
        begin();
        assert_eq!((take_place(), take_place(), take_place()), (0, 1, 2));
        scope(ROWS);
        assert_eq!(take_place(), ROWS);
        want(4);
        begin();
        assert_eq!((FOCUS.get(), RING.get(), NEXT.get()), (Some(4), true, 0));
        closed();
        assert_eq!((FOCUS.get(), RING.get()), (None, false));
    }
}
