//! Cartwave's own save question (LX10): Save / Don't Save / Cancel, asked
//! in the window when the system can't ask it. On Linux rfd asks its
//! questions only through zenity (never the desktop portal), so without
//! zenity "Save changes?" came back as a Cancel and a person with unsaved
//! changes couldn't close the window, start a new song or open another one.
//! Everywhere else, and on Linux with zenity, the native question stays.
//!
//! It is an in-app dialog like the restore offer (`views/restore.rs`,
//! `views/dialog.rs`): the window dims, **Save** is the one white default
//! button on the right (Enter), Cancel beside it (Esc), Don't Save on the
//! left (D; ⌘⌫ on macOS), Tab / Shift+Tab move between them and Space
//! presses the focused one. A click on the dimmed window answers nothing.
//!
//! The native question blocks until it is answered; this one can't, so the
//! action that asked (closing, New, Open, a drop…) stops and waits. Its
//! answer runs that action again at once, and the action's own question
//! finds the answer there instead of asking (`Pending`), so every caller
//! keeps its one code path for Save, Don't Save and Cancel.

use vizia::prelude::*;

use crate::{AppEvent, AppState, HelpExt, Signals};

/// The buttons, as the state file names them.
pub const SAVE: &str = "Save";
pub const DONT_SAVE: &str = "Don't Save";
pub const CANCEL: &str = "Cancel";

/// The buttons in reading order: Don't Save apart on the left, then Cancel,
/// then Save, the default, on the right (macOS and GNOME put them so).
pub const BUTTONS: [&str; 3] = [DONT_SAVE, CANCEL, SAVE];

/// The buttons' ids (the state file's regions while it shows).
pub const REGIONS: [&str; 3] = ["sq-dont-save-key", "sq-cancel-key", "sq-save-key"];

/// What the person answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Save,
    DontSave,
    Cancel,
}

impl Answer {
    /// As the native question's answer (`AppState::ask`): `Some(true)` Save,
    /// `Some(false)` Don't Save, `None` Cancel.
    pub fn choice(self) -> Option<bool> {
        match self {
            Answer::Save => Some(true),
            Answer::DontSave => Some(false),
            Answer::Cancel => None,
        }
    }
}

/// What the save question does when it must be Cartwave's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// It opens, on top of everything.
    Open,
    /// One already waits: it stays, and this action stops.
    Waiting,
    /// Another in-app dialog is open (Settings, Export, the voice table…):
    /// the question would be drawn under it yet take its keys (D would close
    /// the window unsaved), so it doesn't open; the action stops and the
    /// status line says why (review of batch 9, finding 1).
    Refused,
}

/// Whether the question opens: `waiting`, one already does; `other_dialog`,
/// another in-app dialog is open.
pub fn opening(waiting: bool, other_dialog: bool) -> Opening {
    if waiting {
        Opening::Waiting
    } else if other_dialog {
        Opening::Refused
    } else {
        Opening::Open
    }
}

/// The status line when the question can't open over another dialog.
pub const CLOSE_DIALOG_FIRST: &str = "Close the open dialog first: Cartwave needs to ask whether to save your changes.";

/// The action that asked, run again once the question is answered.
pub type Again = Box<dyn FnOnce(&mut AppState, &mut EventContext)>;

/// The question while it waits (`again`: what asked), then its answer while
/// that action runs again.
pub struct Pending<A> {
    again: Option<A>,
    answer: Option<Answer>,
}

impl<A> Default for Pending<A> {
    fn default() -> Self {
        Pending { again: None, answer: None }
    }
}

impl<A> Pending<A> {
    /// Opens the question for `again`. `false`: one is already waiting, and
    /// it stays (a second ✕ or Ctrl+N while it shows asks nothing new).
    pub fn open(&mut self, again: A) -> bool {
        if self.again.is_some() {
            return false;
        }
        self.again = Some(again);
        true
    }

    pub fn is_open(&self) -> bool {
        self.again.is_some()
    }

    /// The person answered: the question closes. Save and Don't Save hand
    /// back the action to run again (its question then takes the answer);
    /// Cancel runs nothing.
    pub fn answer(&mut self, a: Answer) -> Option<A> {
        let again = self.again.take()?;
        if a == Answer::Cancel {
            return None;
        }
        self.answer = Some(a);
        Some(again)
    }

    /// The answer, for the action running again (once).
    pub fn take(&mut self) -> Option<Answer> {
        self.answer.take()
    }

    /// The action has run again: an answer it didn't take (it stopped before
    /// asking) is dropped, so no later question is answered by it.
    pub fn done(&mut self) {
        self.answer = None;
    }
}

/// The question's lines as shown: the question, then what happens without
/// saving (the native question's paragraphs).
pub fn lines(text: &str) -> Vec<String> {
    text.split("\n\n").map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

/// An action that is an event, run again through the app's own handler.
pub fn again<M: Send + 'static>(message: M) -> Again {
    Box::new(move |s, cx| {
        let mut e = Event::new(message);
        Model::event(s, cx, &mut e);
    })
}

/// Closing the window, run again: once the answer lets it close, the window
/// is asked to close (the app no longer stops it).
pub fn again_close() -> Again {
    Box::new(|s, cx| {
        let mut e = Event::new(WindowEvent::WindowClose);
        Model::event(s, cx, &mut e);
        if s.quitting {
            cx.emit(WindowEvent::WindowClose);
        }
    })
}

impl AppState {
    /// The save question for `ask_save`: while an action runs again after
    /// Cartwave's own question, its answer; else the native question; else
    /// (Linux without zenity) Cartwave's own question opens and the action
    /// stops for now (`None`, as a Cancel; `again` runs it once answered).
    pub(crate) fn save_question(&mut self, cx: &mut EventContext, text: &str, again: Again) -> Option<bool> {
        if let Some(a) = self.save_q.take() {
            return a.choice();
        }
        if crate::dialogs::can_ask() {
            return self.ask(cx, text, SAVE, Some(DONT_SAVE));
        }
        match opening(self.save_q.is_open(), self.s.dialog_open()) {
            Opening::Waiting => {}
            Opening::Refused => self.set_status(CLOSE_DIALOG_FIRST.to_string()),
            Opening::Open => {
                self.save_q.open(again);
                if crate::dev::enabled() {
                    eprintln!("dev: save question (in the app) | {}", text.replace('\n', " / "));
                }
                // A menu closes, as for any dialog.
                self.s.menu.set(None);
                self.s.save_question.set(Some(text.to_string()));
            }
        }
        None
    }

    /// An answer to Cartwave's own save question (a button or its key).
    pub(crate) fn save_question_answer(&mut self, cx: &mut EventContext, a: Answer) {
        self.s.save_question.set(None);
        self.last_activity = std::time::Instant::now();
        if let Some(again) = self.save_q.answer(a) {
            again(self, cx);
            self.save_q.done();
        }
    }

    /// Whether Cartwave's own save question shows.
    pub(crate) fn save_question_open(&self) -> bool {
        self.save_q.is_open()
    }
}

/// The dialog, while the question waits.
pub fn build(cx: &mut Context, s: Signals) {
    Binding::new(cx, s.save_question, move |cx| {
        let Some(text) = s.save_question.get() else {
            // It shares the dialogs' focus state (`views/dialog.rs`), which
            // is safe: it opens only when no other in-app dialog is open
            // (`opening`), and none opens over it (its backdrop takes every
            // click, its frame every key, and a MIDI drop waits).
            crate::views::dialog::closed();
            return;
        };
        // Dims the window and takes every click; a click there answers nothing.
        crate::views::modal::Backdrop::holding(cx).class("modal-backdrop").position_type(PositionType::Absolute).width(Stretch(1.0)).height(Stretch(1.0));
        crate::views::dialog::begin();
        let panel = VStack::new(cx, |cx| {
            crate::views::dialog::Keys.build(cx);
            for line in lines(&text) {
                Label::new(cx, line).class("restore-text");
            }
            HStack::new(cx, |cx| {
                let no = Button::new(cx, |cx| Label::new(cx, DONT_SAVE))
                    .class("btn")
                    .id(REGIONS[0])
                    .on_press(|cx| cx.emit(AppEvent::SaveQuestion(Answer::DontSave)))
                    .help(if crate::shortcuts::MACOS { "Don't save: your changes are lost (⌘⌫)." } else { "Don't save: your changes are lost (D)." });
                crate::views::dialog::place(no);
                let cancel = Button::new(cx, |cx| Label::new(cx, CANCEL))
                    .class("btn")
                    .id(REGIONS[1])
                    .on_press(|cx| cx.emit(AppEvent::SaveQuestion(Answer::Cancel)))
                    .help("Cancel: nothing happens, and your changes stay (Esc).");
                crate::views::dialog::place(cancel);
                crate::views::dialog::default_button(cx, SAVE, Some(|cx| cx.emit(AppEvent::SaveQuestion(Answer::Save))))
                    .id(REGIONS[2])
                    .help("Save your changes first (Enter).");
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
        crate::views::dialog::frame(panel);
    });
}
