//! The pointer coming back into the window where it left (T41).
//!
//! When the pointer leaves the window (another window passes over it, a
//! notification, a switch to another app), the toolkit forgets which view is
//! under it. It finds that view again on the next pointer move. If the
//! pointer comes back on the pixel it left from, the window system reports
//! the return but no move, so nothing finds the view: the next presses reach
//! no view, and a double-click on a note does nothing until the mouse moves.
//!
//! On that return this sends the window one move at the pointer's position,
//! which makes the toolkit find the view under it. If a real move was
//! already queued behind the return (the pointer came back somewhere else),
//! that move has found the view and moved the pointer; the copy here would
//! be out of date, so it is dropped.

use std::cell::Cell;
use std::rc::Rc;

use vizia::prelude::*;

/// Installs the listener (`build_ui`; every build, every backend).
pub fn find_view_on_return(cx: &mut Context) {
    let sent = Rc::new(Cell::new(false));
    cx.add_global_listener(move |cx, event| {
        let mut stale = false;
        event.map(|we: &WindowEvent, meta| match *we {
            // The window's own enter event (from the window system) comes
            // from the window; the toolkit's per-view ones come from none.
            WindowEvent::MouseEnter if meta.origin != Entity::null() && cx.hovered() == Entity::null() => {
                let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                sent.set(true);
                // Direct: the window system's moves travel Up; this marks ours.
                cx.emit_custom(Event::new(WindowEvent::MouseMove(x, y)).origin(meta.origin).direct(meta.origin));
            }
            WindowEvent::MouseMove(x, y) if sent.get() && meta.propagation == Propagation::Direct && meta.origin != Entity::null() => {
                sent.set(false);
                stale = (cx.mouse().cursor_x, cx.mouse().cursor_y) != (x, y);
            }
            _ => {}
        });
        // Taken, not consumed: a global listener's consume doesn't stop the
        // toolkit's own pointer update; an event with no message does nothing.
        if stale {
            event.take(|_: WindowEvent, _| {});
        }
    });
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use vizia::backend::BackendContext;
    use vizia::events::EventManager;
    use vizia::prelude::*;

    /// A view filling the window that records the presses it gets.
    struct Pad {
        log: Rc<RefCell<Vec<&'static str>>>,
    }

    impl View for Pad {
        fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
            event.map(|we, _| match we {
                WindowEvent::MouseDown(MouseButton::Left) => self.log.borrow_mut().push("down"),
                WindowEvent::MouseDoubleClick(MouseButton::Left) => self.log.borrow_mut().push("double"),
                _ => {}
            });
        }
    }

    struct Win {
        cx: BackendContext,
        ev: EventManager,
        log: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Win {
        fn new(fix: bool) -> Win {
            let mut cx = Context::new();
            cx.windows.entry(Entity::root()).or_default();
            if fix {
                super::find_view_on_return(&mut cx);
            }
            let log = Rc::new(RefCell::new(Vec::new()));
            let l = log.clone();
            Pad { log: l }.build(&mut cx, |_| {}).width(Stretch(1.0)).height(Stretch(1.0));
            let mut cx = BackendContext::new(cx);
            cx.set_scale_factor(1.0);
            cx.set_window_size(Entity::root(), 400.0, 300.0);
            let mut w = Win { cx, ev: EventManager::new(), log };
            w.cx.process_style_updates();
            w.cx.process_visual_updates();
            w.flush();
            w
        }

        fn flush(&mut self) {
            self.ev.flush_events(self.cx.context(), |_| {});
        }

        /// One window-system event, as the window backend sends it.
        fn send(&mut self, we: WindowEvent) {
            self.cx.emit_window_event(Entity::root(), we);
            self.flush();
        }

        /// Two presses and releases on the spot (a double-click).
        fn double_click(&mut self) {
            for _ in 0..2 {
                self.send(WindowEvent::MouseDown(MouseButton::Left));
                self.send(WindowEvent::MouseUp(MouseButton::Left));
            }
        }

        fn hovered(&mut self) -> Entity {
            EventContext::new(self.cx.context()).hovered()
        }

        fn take(&mut self) -> Vec<&'static str> {
            std::mem::take(&mut *self.log.borrow_mut())
        }
    }

    /// The pointer leaves and comes back on the same pixel (no move), then
    /// double-clicks: the view under it gets both presses and the
    /// double-click (AT-09's lost second double-click, T41).
    #[test]
    fn a_double_click_after_the_pointer_returns_on_the_same_pixel_arrives() {
        let mut w = Win::new(true);
        w.send(WindowEvent::MouseMove(70.0, 150.0));
        assert_ne!(w.hovered(), Entity::null());
        w.send(WindowEvent::MouseLeave);
        assert_eq!(w.hovered(), Entity::null());
        w.send(WindowEvent::MouseEnter);
        assert_ne!(w.hovered(), Entity::null());
        w.double_click();
        assert_eq!(w.take(), ["down", "double"]);
    }

    /// Without the listener the same input loses both presses: the test
    /// above fails for the reason T41 found, not another.
    #[test]
    fn without_it_the_presses_reach_no_view() {
        let mut w = Win::new(false);
        w.send(WindowEvent::MouseMove(70.0, 150.0));
        w.send(WindowEvent::MouseLeave);
        w.send(WindowEvent::MouseEnter);
        assert_eq!(w.hovered(), Entity::null());
        w.double_click();
        assert_eq!(w.take(), Vec::<&str>::new());
    }

    /// The pointer comes back somewhere else: the window system's enter and
    /// move arrive together, and the move wins (the copy at the old place is
    /// dropped, so the pointer isn't put back where it left).
    #[test]
    fn a_real_move_with_the_return_wins() {
        let mut w = Win::new(true);
        w.send(WindowEvent::MouseMove(70.0, 150.0));
        w.send(WindowEvent::MouseLeave);
        w.cx.emit_window_event(Entity::root(), WindowEvent::MouseEnter);
        w.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(200.0, 100.0));
        w.flush();
        let at = {
            let cx = EventContext::new(w.cx.context());
            (cx.mouse().cursor_x, cx.mouse().cursor_y)
        };
        assert_eq!(at, (200.0, 100.0));
        assert_ne!(w.hovered(), Entity::null());
        w.double_click();
        assert_eq!(w.take(), ["down", "double"]);
    }
}
