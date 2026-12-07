//! The restore offer (BA22; owner, Run 16 §3.2): after a crash, or a quit
//! with Don't Save while "Offer recovery after an unsaved quit" is on, a
//! dialog at launch asks whether to restore the song. **Restore** is the one
//! white default button (Enter presses it), **Don't Restore** sits beside it;
//! Tab / Shift+Tab move between them and Space presses the focused one, as in
//! every in-app dialog (`dialog.rs`). Esc is Don't Restore (the owner, Run
//! 17), which keeps the work aside as recovery-declined.cartwave; a click on
//! the dimmed window answers nothing, so the copy is kept until the person
//! chooses. Help for each button goes to the status line (no tooltips).

use vizia::prelude::*;

use crate::{AppEvent, HelpExt, Signals};

/// The buttons, as the state file names them.
pub const RESTORE: &str = "Restore";
pub const DONT_RESTORE: &str = "Don't Restore";

pub fn build(cx: &mut Context, s: Signals) {
    Binding::new(cx, s.recovery_offer, move |cx| {
        if !s.recovery_offer.get() {
            super::dialog::closed();
            return;
        }
        // Dims the window and takes every click; a click there answers nothing.
        super::modal::Backdrop::holding(cx).class("modal-backdrop").position_type(PositionType::Absolute).width(Stretch(1.0)).height(Stretch(1.0));
        super::dialog::begin();
        let panel = VStack::new(cx, |cx| {
            super::dialog::Keys.build(cx);
            Label::new(cx, s.recovery_msg).class("restore-text");
            HStack::new(cx, |cx| {
                // Reading order: Don't Restore, then the default on the right.
                let no = Button::new(cx, |cx| Label::new(cx, DONT_RESTORE))
                    .class("btn")
                    .id("dont-restore-key")
                    .on_press(|cx| cx.emit(AppEvent::RecoverDiscard))
                    .help("Don't restore: start with a new song (Esc). The work is kept aside as recovery-declined.cartwave (File > Open).");
                super::dialog::place(no);
                super::dialog::default_button(cx, RESTORE, Some(|cx| cx.emit(AppEvent::RecoverAccept)))
                    .id("restore-key")
                    .help("Restore the song you were working on (Enter). It opens unsaved: use Save.");
            })
            .class("restore-buttons")
            .gap(Pixels(8.0))
            .height(Auto);
        })
        .class("export-dialog")
        .class("restore-dialog")
        .position_type(PositionType::Absolute)
        .left(Stretch(1.0))
        .right(Stretch(1.0))
        .top(Pixels(crate::menubar::height() + crate::theme::tokens::TOPBAR_HEIGHT + 24.0));
        super::dialog::frame(panel);
    });
}
