//! The pointer leaving the window and coming back where it left (T41, BA19).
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
    // The pointer is outside the window (BA19): from the window's leave to
    // its enter.
    let outside = Rc::new(Cell::new(false));
    cx.add_global_listener(move |cx, event| {
        let mut stale = false;
        event.map(|we: &WindowEvent, meta| match *we {
            // The window's own enter event (from the window system) comes
            // from the window; the toolkit's per-view ones come from none.
            WindowEvent::MouseEnter if meta.origin != Entity::null() && { outside.set(false); cx.hovered() == Entity::null() } => {
                let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                sent.set(true);
                // Direct: the window system's moves travel Up; this marks ours.
                cx.emit_custom(Event::new(WindowEvent::MouseMove(x, y)).origin(meta.origin).direct(meta.origin));
            }
            // The pointer leaving the window (BA19): the toolkit forgets the
            // view under it without telling that view, so its tooltip and
            // the status bar's hover line stayed up (a row's, after a
            // wheel whose pointer left the window, or leaving by the
            // headers' edge). Tell it, as a move off it would, and clear
            // the line.
            WindowEvent::MouseLeave if meta.origin != Entity::null() && { outside.set(true); cx.hovered() != Entity::null() } => {
                let h = cx.hovered();
                cx.emit_custom(Event::new(WindowEvent::MouseLeave).direct(h));
                cx.emit_custom(Event::new(WindowEvent::MouseOut).target(h));
                cx.emit(crate::AppEvent::HoverHelp(String::new()));
            }
            // Outside, the toolkit's own moves (sent after a relayout, at
            // the last position it knew, inside) would find the view the
            // pointer left and put its line back: dropped. The window
            // system sends none out there unless a button is held (a drag
            // goes on outside, so those pass).
            // Only a move to where the pointer already was: a real one (the
            // window system's, should it come before the enter) goes through.
            WindowEvent::MouseMove(x, y)
                if outside.get()
                    && meta.propagation == Propagation::Up
                    && (x, y) == (cx.mouse().cursor_x, cx.mouse().cursor_y)
                    && cx.mouse().left.state != MouseButtonState::Pressed
                    && cx.mouse().right.state != MouseButtonState::Pressed =>
            {
                stale = true;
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
        left: Rc<RefCell<Vec<&'static str>>>,
    }

    impl View for Pad {
        fn event(&mut self, _cx: &mut EventContext, event: &mut Event) {
            event.map(|we, _| match we {
                WindowEvent::MouseDown(MouseButton::Left) => self.log.borrow_mut().push("down"),
                WindowEvent::MouseDoubleClick(MouseButton::Left) => self.log.borrow_mut().push("double"),
                // BA19: what the view hears of the pointer leaving (kept
                // apart from the presses the T41 tests count).
                WindowEvent::MouseLeave => self.left.borrow_mut().push("leave"),
                WindowEvent::MouseOut => self.left.borrow_mut().push("out"),
                _ => {}
            });
        }
    }

    struct Win {
        cx: BackendContext,
        ev: EventManager,
        log: Rc<RefCell<Vec<&'static str>>>,
        left: Rc<RefCell<Vec<&'static str>>>,
    }

    impl Win {
        fn new(fix: bool) -> Win {
            let mut cx = crate::headless::context();
            if fix {
                super::find_view_on_return(&mut cx);
            }
            let log = Rc::new(RefCell::new(Vec::new()));
            let l = log.clone();
            let left = Rc::new(RefCell::new(Vec::new()));
            Pad { log: l, left: left.clone() }.build(&mut cx, |_| {}).width(Stretch(1.0)).height(Stretch(1.0));
            let mut cx = BackendContext::new(cx);
            cx.set_scale_factor(1.0);
            cx.set_window_size(Entity::root(), 400.0, 300.0);
            let mut w = Win { cx, ev: EventManager::new(), log, left };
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

    /// BA19: the pointer leaves the window over a view (a row with its
    /// tooltip up): the view hears it, as it would a move off it, so its
    /// tooltip closes and the hover line clears. Without the listener it
    /// hears nothing (the row's tooltip and line stayed up).
    #[test]
    fn the_view_under_the_pointer_hears_it_leave_the_window() {
        for fix in [true, false] {
            let mut w = Win::new(fix);
            w.send(WindowEvent::MouseMove(70.0, 150.0));
            w.left.borrow_mut().clear();
            w.send(WindowEvent::MouseLeave);
            let heard = std::mem::take(&mut *w.left.borrow_mut());
            if fix {
                assert_eq!(heard, ["leave", "out"]);
            } else {
                assert!(heard.is_empty(), "{heard:?}");
            }
            assert_eq!(w.hovered(), Entity::null());
            // A relayout's move at the last position known (inside) finds
            // the view again only without the listener.
            w.send(WindowEvent::MouseMove(70.0, 150.0));
            assert_eq!(w.hovered() == Entity::null(), fix, "fix {fix}");
        }
        // Back in, a move finds the view as before.
        let mut w = Win::new(true);
        w.send(WindowEvent::MouseMove(70.0, 150.0));
        w.send(WindowEvent::MouseLeave);
        w.send(WindowEvent::MouseEnter);
        w.send(WindowEvent::MouseMove(80.0, 150.0));
        assert_ne!(w.hovered(), Entity::null());
    }
}
