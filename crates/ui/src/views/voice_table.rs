//! The MIDI import's voice table (Studio | NES spec §3, screen 6; SN3): the
//! only question an import asks, and only when a part of the file gets no
//! voice (`voices::Assignment::asks`). One row per part: IN THE FILE · NOTES
//! · BECOMES · PLAYS ON THE NES. A part with no voice shows the amber menu
//! "Studio only: no free voice ▾" (Studio only · Take <voice> from <part>,
//! each with its line; the owner, d-2026-12-06-2: no Share). The line under
//! the table says every note comes in as written. **Import** is the one white
//! default button (Enter), **Cancel** beside it (Esc), as in every in-app
//! dialog (`dialog.rs`). Rows and words come from `voices`; this file only
//! lays them out.

use vizia::prelude::*;

use crate::voices::Assignment;
use crate::{AppEvent, HelpExt, Signals};

/// The buttons, as the state file names them.
pub const IMPORT: &str = "Import";
pub const CANCEL: &str = "Cancel";

/// The open table: the file's name and the parts' roles and voices.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceTable {
    pub name: String,
    pub assign: Assignment,
}

impl VoiceTable {
    pub fn title(&self) -> String {
        format!("Import a MIDI file: {}", self.name)
    }

    /// Each row as the state file reports it: "Lead · 412 · Melody · Pulse 1".
    pub fn lines(&self) -> Vec<String> {
        (0..self.assign.rows.len()).map(|i| {
            let r = &self.assign.rows[i];
            format!("{} · {} · {} · {}", r.name, r.notes, r.role.name(), self.assign.voice_text(i))
        }).collect()
    }
}

pub fn build(cx: &mut Context, s: Signals) {
    Binding::new(cx, s.voice_table, move |cx| {
        let Some(t) = s.voice_table.get() else {
            super::dialog::closed();
            return;
        };
        // Dims the window and takes every click; a click there answers nothing.
        super::modal::Backdrop::holding(cx).class("modal-backdrop").position_type(PositionType::Absolute).width(Stretch(1.0)).height(Stretch(1.0));
        super::dialog::begin();
        let panel = VStack::new(cx, |cx| {
            super::dialog::Keys.build(cx);
            Label::new(cx, t.title()).class("voice-title");
            Label::new(cx, t.assign.summary()).class("voice-sub");
            HStack::new(cx, |cx| {
                for (h, c) in [("IN THE FILE", "voice-name"), ("NOTES", "voice-notes"), ("BECOMES", "voice-role"), ("PLAYS ON THE NES", "voice-cell")] {
                    Label::new(cx, h).class("section-title").class(c);
                }
            })
            .class("voice-row");
            for (i, r) in t.assign.rows.iter().enumerate() {
                HStack::new(cx, |cx| {
                    Label::new(cx, r.name.clone()).class("voice-name").class("voice-strong").help(r.name.clone());
                    Label::new(cx, r.notes.to_string()).class("voice-notes");
                    Label::new(cx, r.role.name()).class("voice-role");
                    match r.voice {
                        Some(c) => {
                            Label::new(cx, crate::voices::voice_name(c)).class("voice-cell");
                        }
                        None => {
                            let b = Button::new(cx, |cx| {
                                HStack::new(cx, |cx| {
                                    Label::new(cx, crate::voices::STUDIO_ONLY).class("voice-amber");
                                    Label::new(cx, "▾").class("voice-caret");
                                })
                                .class("voice-menu-face")
                            })
                            .class("btn")
                            .class("voice-cell")
                            .class("voice-menu")
                            .id(format!("voice-menu-{i}"))
                            .on_press(move |cx| {
                                let b = cx.bounds();
                                let s = cx.scale_factor();
                                cx.emit(AppEvent::VoiceMenu(i, b.x / s, (b.y + b.h) / s + 4.0));
                            })
                            .help("No free voice for this part: you hear it in Studio, and the NES leaves it out. Open the menu to take a voice from another part.");
                            super::dialog::place(b);
                        }
                    }
                })
                .class("voice-row");
            }
            Label::new(cx, crate::voices::UNDER_TABLE).class("voice-sub");
            HStack::new(cx, |cx| {
                let no = Button::new(cx, |cx| Label::new(cx, CANCEL))
                    .class("btn")
                    .id("voice-cancel-key")
                    .on_press(|cx| cx.emit(AppEvent::VoiceCancel))
                    .help("Cancel: nothing is imported (Esc).");
                super::dialog::place(no);
                super::dialog::default_button(cx, IMPORT, Some(|cx| cx.emit(AppEvent::VoiceImport)))
                    .id("voice-import-key")
                    .help("Import every part as the table says (Enter). Every note comes in as written.");
            })
            .class("restore-buttons")
            .gap(Pixels(8.0))
            .height(Auto);
        })
        .class("export-dialog")
        .class("voice-dialog")
        .position_type(PositionType::Absolute)
        .left(Stretch(1.0))
        .right(Stretch(1.0))
        .top(Pixels(crate::menubar::height() + crate::theme::tokens::TOPBAR_HEIGHT + 24.0));
        super::dialog::frame(panel);
    });
}
