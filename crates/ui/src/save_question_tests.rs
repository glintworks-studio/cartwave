//! LX10: Cartwave's own Save / Don't Save / Cancel (`save_question.rs`), for
//! Linux without zenity, where rfd can't ask (its questions run only through
//! zenity, never the desktop portal) and a person with unsaved changes
//! couldn't close the window. Also: Import MIDI's chooser says so when none
//! can open (`midi_drop.rs`, LX4's check in `dialogs.rs`).

use vizia::prelude::{Code, Modifiers};

use crate::dialogs::{self, Chooser};
use crate::save_question::{self, Answer, Pending};
use crate::shortcuts::{self, Action, Ctx};

#[test]
fn only_linux_without_zenity_asks_in_the_app() {
    // Windows and macOS always have their own question.
    assert!(dialogs::native_questions(false, false));
    assert!(dialogs::native_questions(false, true));
    // Linux: rfd asks with zenity only.
    assert!(dialogs::native_questions(true, true));
    assert!(!dialogs::native_questions(true, false));
}

#[test]
fn the_answers_mean_what_the_native_question_meant() {
    assert_eq!(Answer::Save.choice(), Some(true));
    assert_eq!(Answer::DontSave.choice(), Some(false));
    assert_eq!(Answer::Cancel.choice(), None);
}

#[test]
fn the_question_waits_for_one_answer_and_runs_its_action_again_once() {
    let mut q: Pending<&str> = Pending::default();
    assert!(!q.is_open());
    assert_eq!(q.take(), None, "no answer before a question");
    assert!(q.open("close"), "the first question opens");
    assert!(q.is_open());
    // A second action while it shows (the ✕ again, Ctrl+N): the first stays.
    assert!(!q.open("new"));
    assert_eq!(q.take(), None, "no answer while it waits");
    // Don't Save: the waiting action runs again and finds its answer, once.
    assert_eq!(q.answer(Answer::DontSave), Some("close"));
    assert!(!q.is_open());
    assert_eq!(q.take(), Some(Answer::DontSave));
    assert_eq!(q.take(), None, "an answer is taken once");
    q.done();

    // Save: the same, with Save.
    assert!(q.open("open"));
    assert_eq!(q.answer(Answer::Save), Some("open"));
    assert_eq!(q.take(), Some(Answer::Save));
    q.done();
}

#[test]
fn cancel_runs_nothing_and_a_left_answer_never_reaches_a_later_question() {
    let mut q: Pending<&str> = Pending::default();
    assert!(q.open("close"));
    assert_eq!(q.answer(Answer::Cancel), None, "Cancel runs nothing again");
    assert!(!q.is_open());
    assert_eq!(q.take(), None, "Cancel leaves no answer");

    // The action ran again but never asked (its file had gone): the answer
    // it left is dropped, so a later question can't be answered by it.
    assert!(q.open("open recent"));
    assert_eq!(q.answer(Answer::DontSave), Some("open recent"));
    q.done();
    assert_eq!(q.take(), None);

    // An answer with no question open does nothing.
    assert_eq!(q.answer(Answer::DontSave), None);
    assert_eq!(q.take(), None);
}

#[test]
fn buttons_in_reading_order_with_save_the_default_on_the_right() {
    // As the restore offer (`views/restore.rs`): the default is the one
    // white button, on the right; Cancel next to it; Don't Save first, apart
    // from Save (macOS, GNOME).
    assert_eq!(save_question::BUTTONS, [save_question::DONT_SAVE, save_question::CANCEL, save_question::SAVE]);
    assert_eq!(save_question::SAVE, "Save");
    assert_eq!(save_question::DONT_SAVE, "Don't Save");
    assert_eq!(save_question::CANCEL, "Cancel");
    assert_eq!(save_question::REGIONS.len(), 3);
}

#[test]
fn the_question_shows_as_the_native_one_said_it() {
    let text = "Do you want to save the changes to \"Song\" before closing?\n\nIf you don't save, your changes will be lost.";
    assert_eq!(
        save_question::lines(text),
        vec!["Do you want to save the changes to \"Song\" before closing?".to_string(), "If you don't save, your changes will be lost.".to_string()]
    );
    assert_eq!(save_question::lines("Just one line"), vec!["Just one line".to_string()]);
}

#[test]
fn keys_enter_saves_esc_cancels_d_does_not_save_on_linux_only() {
    let none = Modifiers::empty();
    assert_eq!(shortcuts::lookup(Code::Enter, &none, Ctx::Modal), Some(Action::ConfirmDialog));
    assert_eq!(shortcuts::lookup(Code::Escape, &none, Ctx::Modal), Some(Action::CloseDialog));
    let d = shortcuts::lookup(Code::KeyD, &none, Ctx::Modal);
    let alt_d = shortcuts::lookup(Code::KeyD, &Modifiers::ALT, Ctx::Modal);
    if cfg!(target_os = "linux") {
        assert_eq!((d, alt_d), (Some(Action::DontSave), Some(Action::DontSave)));
    } else {
        // Review finding 2: Windows and macOS always ask natively (their own
        // keys), so the table binds nothing there.
        assert_eq!((d, alt_d), (None, None));
        for m in [Modifiers::SUPER, Modifiers::CTRL] {
            assert_ne!(shortcuts::lookup(Code::Backspace, &m, Ctx::Modal), Some(Action::DontSave));
            assert_ne!(shortcuts::lookup(Code::KeyD, &m, Ctx::Modal), Some(Action::DontSave));
        }
    }
    // Only in a dialog: D in the song is still what it was.
    assert_ne!(shortcuts::lookup(Code::KeyD, &none, Ctx::Arrangement), Some(Action::DontSave));
}

#[test]
fn the_shortcut_sheet_lists_dont_save_on_linux_only() {
    let listed = |mac: bool| shortcuts::sheet(mac).iter().any(|(_, rows)| rows.iter().any(|(name, _)| name.starts_with("Don't Save")));
    assert_eq!(listed(false), cfg!(target_os = "linux"), "Help > Keyboard Shortcuts, Windows / Linux layout");
    assert!(!listed(true), "macOS never shows Cartwave's own question");
}

#[test]
fn the_question_never_opens_under_another_dialog() {
    use save_question::{opening, Opening};
    // Review finding 1: Settings (or any in-app dialog) open, then the
    // window's close is asked for: the question would be drawn under it yet
    // take D. It doesn't open; the action stops and the status line says why,
    // so a "d" typed next goes to Settings and nothing closes.
    assert_eq!(opening(false, true), Opening::Refused);
    assert_eq!(opening(false, false), Opening::Open);
    // One already waits: it stays (whatever else is open).
    assert_eq!(opening(true, false), Opening::Waiting);
    assert_eq!(opening(true, true), Opening::Waiting);
    let w = save_question::CLOSE_DIALOG_FIRST;
    assert!(w.len() <= 105, "fits the status bar's message slot: {} chars", w.len());
    assert!(w.contains("dialog") && w.contains("save"), "{w}");

    // And with the question refused, a D (or any answer) finds nothing to
    // answer: nothing runs again.
    let mut q: Pending<&str> = Pending::default();
    assert_eq!(q.answer(Answer::DontSave), None);
    assert_eq!(q.take(), None);
}

#[test]
fn import_midi_has_its_chooser_and_says_so_when_none_opens() {
    let c = Chooser::midi();
    assert_eq!(c.filters, vec![("MIDI file".to_string(), vec!["mid".to_string(), "midi".to_string()])]);
    assert_eq!(c.folder, None);
    assert_eq!(c.name, None);
    let w = dialogs::no_chooser_words(dialogs::IMPORT_MIDI);
    assert!(w.starts_with("Import needs your system's file chooser"), "{w}");
}
