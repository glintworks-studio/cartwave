//! Screen 1 of the Studio | NES spec (§1, SN2): "New project: what's it
//! for?". Three choices, one selected (the last one, remembered); beside
//! them the parts the project starts with, updated with the choice; under
//! them the way to move a song to another console. Buttons: Start from a
//! MIDI file…, Open an example song, Cancel and **Create**, the one white
//! default button (Enter). Esc cancels.
//!
//! The panel is built inside the modal frame (`modal.rs`): a choice opens the
//! modal again with that choice, and the panel is rebuilt; the dialog module
//! keeps the focused button across the rebuild.

use vizia::prelude::*;

use super::dialog;
use super::modal::Modal;
use crate::new_project::{self as np, Choice};
use crate::{AppEvent, HelpExt};

/// The panel's width (logical px, the mockup's; on the 4 px grid).
pub const PANEL_W: f32 = 1000.0;
/// The choices' column.
const CHOICES_W: f32 = 520.0;

/// The panel's content for `choice`.
pub fn build(cx: &mut Context, choice: Choice) {
    Label::new(cx, np::TITLE).class("np-title");
    Label::new(cx, np::SUBTITLE).class("np-sub");
    Element::new(cx).class("modal-rule");
    HStack::new(cx, |cx| {
        VStack::new(cx, |cx| {
            for c in Choice::ALL {
                option(cx, c, c == choice);
            }
        })
        .class("np-choices")
        .width(Pixels(CHOICES_W));
        VStack::new(cx, |cx| {
            Label::new(cx, np::PARTS_HEAD).class("np-head");
            for p in np::parts(choice) {
                HStack::new(cx, |cx| {
                    let h = crate::state::rgb_hex(p.colour());
                    Element::new(cx).class("np-swatch").background_color(Color::rgb((h >> 16) as u8, (h >> 8) as u8, h as u8));
                    Label::new(cx, p.role.name()).class("np-part");
                    // "Just music": no voices, so nothing beside the name.
                    if let Some(ch) = p.channel {
                        Label::new(cx, np::voice_name(ch)).class("np-voice");
                    }
                })
                .class("np-part-row");
            }
            Label::new(cx, choice.parts_line()).class("np-small").class("np-parts-line");
        })
        .class("np-parts");
    })
    .class("np-body");
    Element::new(cx).class("modal-rule");
    Label::new(cx, np::MOVE_LINE).class("np-small");
    HStack::new(cx, |cx| {
        let midi = Button::new(cx, |cx| Label::new(cx, np::FROM_MIDI))
            .class("btn")
            .class("np-btn")
            .id("np-from-midi")
            .on_press(|cx| cx.emit(AppEvent::NewProjectMidi))
            .help("Start from a MIDI file: its parts become this project's parts, on its voices.");
        dialog::place(midi);
        let ex = Button::new(cx, |cx| Label::new(cx, np::EXAMPLE))
            .class("btn")
            .class("np-btn")
            .id("np-example")
            .on_press(|cx| cx.emit(AppEvent::NewProjectExample))
            .help("Open the example song to look around and listen.");
        dialog::place(ex);
        Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
        let cancel = Button::new(cx, |cx| Label::new(cx, np::CANCEL))
            .class("btn")
            .class("np-btn")
            .id("np-cancel")
            .on_press(|cx| cx.emit(AppEvent::NewProjectCancel))
            .help("Cancel (Esc).");
        dialog::place(cancel);
        dialog::default_button(cx, np::CREATE, Some(|cx| cx.emit(AppEvent::NewProjectCreate)))
            .class("np-btn")
            .id("np-create")
            .help("Create the project (Enter).");
    })
    .class("np-buttons");
}

/// One choice: a radio, its title and what it means. Pressing it selects it.
fn option(cx: &mut Context, c: Choice, on: bool) {
    let b = Button::new(cx, move |cx| {
        HStack::new(cx, move |cx| {
            Element::new(cx).class("np-radio").toggle_class("on", on);
            VStack::new(cx, move |cx| {
                Label::new(cx, c.title()).class("np-opt-title");
                Label::new(cx, c.says()).class("np-opt-says");
            })
            .class("np-opt-text");
        })
        .class("np-opt-row")
    })
    .class("np-opt")
    .toggle_class("sel", on)
    .id(choice_id(c))
    .checked(on)
    .on_press(move |cx| cx.emit(AppEvent::OpenModal(Modal::NewProject(c))));
    dialog::place(b);
}

/// A choice's id (the state file lists its rectangle while the screen shows).
pub fn choice_id(c: Choice) -> &'static str {
    match c {
        Choice::JustMusic => "np-just-music",
        Choice::Nes => "np-nes",
        Choice::NesExtra => "np-nes-extra",
    }
}
