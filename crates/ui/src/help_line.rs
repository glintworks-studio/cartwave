//! The status bar's hover line belongs to the view under the pointer (BA23).
//!
//! There are no tooltips (VISION.md principle 3): a control's help goes to
//! the status line while the pointer is over it. The toolkit tells a view
//! the pointer has left with an out event, and that event can miss: an out
//! aimed at a child that was rebuilt in between reaches nothing, and a moved-
//! from child tells its row nothing (a row sets the line from the moves its
//! children pass up, but is never entered itself). Run 14's clip 6 showed
//! the line saying "S (solo)" while the pointer was in the toolbar.
//!
//! So one listener ([`install`]) clears the line by geometry, not by the
//! events: when the pointer is no longer over the view that set it (as the
//! toolkit's hover pass finds it), on leaving the window, on focus loss, on
//! a dropped file and when a project opens or a new one starts.
//!
//! Its clear is an end of the text that view set ([`crate::AppEvent::HoverHelpEnd`]),
//! never a blank line (FX1): the toolkit tells the listener the hover moved
//! (`MouseOver`) before the next view's line, put up on its enter or move,
//! is applied, so the clear is queued after that line. A blank would wipe
//! the next view's help (Run 16 basics AR-64, CB-16); an end of the old
//! text leaves it. For the same reason a view's own blank, arriving after
//! another view has put up its line, is dropped.

use vizia::prelude::*;

use std::cell::RefCell;
use std::rc::Rc;

#[derive(Default)]
struct Tips {
    /// The view that set the hover line and its text (none: no line, or
    /// one not tied to a view).
    help_from: Option<(Entity, String)>,
}

impl Tips {
    /// Ends the hover line unless `keep` says yes to the view that set it.
    /// It ends that view's text only: a line another view has put up since
    /// stays (FX1).
    fn clear_help(&mut self, cx: &mut EventContext, keep: impl Fn(&mut EventContext, Entity) -> bool) {
        if let Some((e, _)) = &self.help_from {
            if !keep(cx, *e) {
                let (_, text) = self.help_from.take().expect("checked");
                cx.emit(crate::AppEvent::HoverHelpEnd(text));
            }
        }
    }
}

/// Whether the pointer is over `e` as the toolkit's last hover pass found
/// it. Safe for a view that has gone (it is not over anything), where its
/// rectangle can't be asked for.
fn over(cx: &mut EventContext, e: Entity) -> bool {
    cx.with_current(e, |cx| cx.is_over())
}

/// Installs the listener (`build_ui`; every build, every backend).
pub fn install(cx: &mut Context) {
    let tips = Rc::new(RefCell::new(Tips::default()));
    cx.add_global_listener(move |cx, event| {
        let mut t = tips.borrow_mut();
        let mut stale = false;
        event.map(|e: &crate::AppEvent, meta| match e {
            // A view's blank (its leave) after another view has put up its
            // line: the toolkit sends the new view's enter before the old
            // view's leave, so it is late, and not this view's line to end
            // (FX1, CB-16).
            crate::AppEvent::HoverHelp(text) if text.is_empty() && from_a_view(meta.origin) && t.help_from.as_ref().is_some_and(|(e, _)| *e != meta.origin) => {
                stale = true;
            }
            // A view's line; the app's own (from no view, or the window) is
            // not tied to a place.
            crate::AppEvent::HoverHelp(text) => {
                t.help_from = (!text.is_empty() && from_a_view(meta.origin)).then(|| (meta.origin, text.clone()));
            }
            // The line's own view ended it (its leave).
            crate::AppEvent::HoverHelpEnd(text) if t.help_from.as_ref().is_some_and(|(_, h)| h == text) => t.help_from = None,
            crate::AppEvent::OpenProject | crate::AppEvent::OpenRecent(_) | crate::AppEvent::NewProject | crate::AppEvent::NewProjectCreate | crate::AppEvent::NewProjectExample => {
                t.clear_help(cx, |_, _| false);
            }
            _ => {}
        });
        event.map(|we: &WindowEvent, meta| match *we {
            // The hover pass found another view under the pointer: the line
            // stays only if the view that set it is still under it (a row
            // whose line a child's moves set hears no leave of its own).
            WindowEvent::MouseOver => t.clear_help(cx, over),
            // The window's own leave (the toolkit's per-view ones come from
            // no view), focus loss and a dropped file (it may open a project).
            WindowEvent::MouseLeave if meta.origin != Entity::null() => t.clear_help(cx, |_, _| false),
            WindowEvent::WindowFocused(false) | WindowEvent::Drop(DropData::File(_)) => t.clear_help(cx, |_, _| false),
            _ => {}
        });
        // Taken, so the app never sees it (as `hover.rs` drops a stale move).
        if stale {
            event.take(|_: crate::AppEvent, _| {});
        }
    });
}

/// Whether an event came from a view (not from the app itself or the window).
fn from_a_view(origin: Entity) -> bool {
    origin != Entity::null() && origin != Entity::root()
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use vizia::backend::BackendContext;
    use vizia::events::EventManager;
    use vizia::prelude::*;

    use crate::HelpExt;

    /// A row (`TrackRow`'s shape): its hover line is set by the moves that
    /// reach it, its own or a child's; its children are rebuilt when `gen`
    /// changes (a track's controls on an edit).
    struct Row;

    impl View for Row {
        fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
            event.map(|we, _| {
                if let WindowEvent::MouseMove(..) = we {
                    cx.emit(crate::AppEvent::HoverHelp("S (solo)".into()));
                }
            });
        }
    }

    struct Win {
        cx: BackendContext,
        ev: EventManager,
        gen: Signal<u32>,
        help: Rc<RefCell<String>>,
    }

    const W: f32 = 400.0;
    const H: f32 = 300.0;

    impl Win {
        /// A 400x300 window: the row (0..200, 100..140) with a button-sized
        /// child at its right, and empty space around.
        fn new(fix: bool) -> Win {
            let mut cx = crate::headless::context();
            if fix {
                super::install(&mut cx);
            }
            // What the app does with the line (`AppState`): a line replaces
            // it; an end clears it only while it still shows that text.
            let help = Rc::new(RefCell::new(String::new()));
            let h = help.clone();
            cx.add_global_listener(move |_, event| {
                event.map(|e: &crate::AppEvent, _| match e {
                    crate::AppEvent::HoverHelp(t) => *h.borrow_mut() = t.clone(),
                    crate::AppEvent::HoverHelpEnd(t) if *h.borrow() == *t => h.borrow_mut().clear(),
                    _ => {}
                })
            });
            let gen = Signal::new(0u32);
            Row.build(&mut cx, move |cx| {
                Binding::new(cx, gen, |cx| {
                    Element::new(cx).left(Pixels(160.0)).top(Pixels(10.0)).width(Pixels(20.0)).height(Pixels(20.0)).position_type(PositionType::Absolute);
                });
            })
            .left(Pixels(0.0))
            .top(Pixels(100.0))
            .width(Pixels(200.0))
            .height(Pixels(40.0))
            .position_type(PositionType::Absolute);
            // A control with its own line (`.help`, like the TAP key), at
            // (210..250, 100..140): 10 px right of the row.
            Element::new(&mut cx)
                .help("Tap tempo")
                .left(Pixels(210.0))
                .top(Pixels(100.0))
                .width(Pixels(40.0))
                .height(Pixels(40.0))
                .position_type(PositionType::Absolute);
            // A view that puts its line up on moves and blanks it on its
            // leave (the control bar's display well), at (280..380, 240..280).
            Element::new(&mut cx)
                .on_hover(|cx| cx.emit(crate::AppEvent::HoverHelp("Display".into())))
                .on_hover_out(|cx| cx.emit(crate::AppEvent::HoverHelp(String::new())))
                .left(Pixels(280.0))
                .top(Pixels(240.0))
                .width(Pixels(100.0))
                .height(Pixels(40.0))
                .position_type(PositionType::Absolute);
            let mut cx = BackendContext::new(cx);
            cx.set_scale_factor(1.0);
            cx.set_window_size(Entity::root(), W, H);
            let mut w = Win { cx, ev: EventManager::new(), gen, help };
            w.relayout();
            w
        }

        fn relayout(&mut self) {
            for _ in 0..2 {
                self.flush();
                self.cx.process_style_updates();
                self.cx.process_visual_updates();
            }
            self.flush();
        }

        fn flush(&mut self) {
            self.ev.flush_events(self.cx.context(), |_| {});
        }

        fn send(&mut self, we: WindowEvent) {
            self.cx.emit_window_event(Entity::root(), we);
            self.relayout();
        }

        fn help(&self) -> String {
            self.help.borrow().clone()
        }
    }

    /// The pointer lands on the row's child (its S button): the line comes
    /// up. The child is rebuilt (an edit), then the pointer goes to empty
    /// space: the line closes. Before BA23 the out event went to the child
    /// that no longer exists, so the row heard nothing and the line stayed
    /// (Run 14 clip 6).
    #[test]
    fn a_rebuilt_childs_row_clears_its_line_when_the_pointer_leaves() {
        for fix in [true, false] {
            let mut w = Win::new(fix);
            w.send(WindowEvent::MouseMove(170.0, 120.0));
            assert_eq!(w.help(), "S (solo)");
            w.gen.set(1);
            w.relayout();
            w.send(WindowEvent::MouseMove(300.0, 20.0));
            assert_eq!(w.help().is_empty(), fix, "fix {fix}: the line");
        }
    }

    /// FX1 (Run 16 basics AR-64): the pointer goes from the row straight
    /// onto a control with its own line.
    /// The control's line must stay: the listener's clear of the row's line
    /// is queued after the control has put up its own, so it may only clear
    /// the row's text, never whatever the line shows by then.
    #[test]
    fn the_next_views_line_survives_the_clear_of_the_one_before() {
        let mut w = Win::new(true);
        w.send(WindowEvent::MouseMove(170.0, 120.0));
        assert_eq!(w.help(), "S (solo)");
        w.send(WindowEvent::MouseMove(230.0, 120.0));
        assert_eq!(w.help(), "Tap tempo");
        // And back: the row's line replaces the control's.
        w.send(WindowEvent::MouseMove(50.0, 120.0));
        assert_eq!(w.help(), "S (solo)");
    }

    /// FX1 (CB-16): a view that blanks the line on its own leave (the
    /// display well beside TAP) must not blank the next view's line, which
    /// the toolkit puts up first (the new view's enter comes before the old
    /// view's leave). The blank comes from a view that no longer owns the
    /// line: dropped.
    #[test]
    fn a_left_views_blank_leaves_the_next_views_line() {
        for fix in [true, false] {
            let mut w = Win::new(fix);
            w.send(WindowEvent::MouseMove(300.0, 260.0));
            assert_eq!(w.help(), "Display");
            w.send(WindowEvent::MouseMove(230.0, 120.0));
            assert_eq!(w.help() == "Tap tempo", fix, "fix {fix}: the line '{}'", w.help());
        }
    }

    /// The child is not rebuilt: the line set by the row stays without the
    /// listener (the row itself was never entered, so it hears no leave).
    #[test]
    fn the_rows_line_clears_when_the_pointer_leaves_from_its_child() {
        for fix in [true, false] {
            let mut w = Win::new(fix);
            w.send(WindowEvent::MouseMove(170.0, 120.0));
            w.send(WindowEvent::MouseMove(300.0, 20.0));
            assert_eq!(w.help().is_empty(), fix, "fix {fix}");
        }
    }

    /// A wheel turn with the pointer still on the row leaves the line: the
    /// pointer is still on the row.
    #[test]
    fn a_wheel_over_the_row_keeps_its_line() {
        let mut w = Win::new(true);
        w.send(WindowEvent::MouseMove(50.0, 120.0));
        w.send(WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(w.help(), "S (solo)");
    }

    /// Focus loss, the pointer leaving the window and a project opening each
    /// clear the line.
    #[test]
    fn focus_loss_leaving_and_opening_clear_it() {
        let cases: [fn(&mut Win); 3] = [
            |w| w.send(WindowEvent::WindowFocused(false)),
            |w| w.send(WindowEvent::MouseLeave),
            |w| {
                w.cx.context().emit(crate::AppEvent::OpenRecent(0));
                w.relayout();
            },
        ];
        for (i, case) in cases.iter().enumerate() {
            let mut w = Win::new(true);
            w.send(WindowEvent::MouseMove(50.0, 120.0));
            assert_eq!(w.help(), "S (solo)", "case {i}");
            case(&mut w);
            assert!(w.help().is_empty(), "case {i}: the line");
        }
    }
}
