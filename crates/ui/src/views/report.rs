//! The checker's report panel (T58, phase A spec §3): every mark with its
//! rule, where it is, a jump to it and, where the spec has one, Fit; the
//! hardware facts (Info) below, plain. Nothing is dimmed; the amber is the
//! badge's.

use vizia::prelude::*;

use crate::checker::panel::{rows, Row};
use crate::{AppEvent, HelpExt, Signals};

pub fn build(cx: &mut Context, s: Signals) {
    Binding::new(cx, s.report_open, move |cx| {
        if !s.report_open.get() {
            super::dialog::closed();
            return;
        }
        super::modal::Backdrop::new(cx, AppEvent::ReportClose)
            .class("modal-backdrop")
            .position_type(PositionType::Absolute)
            .width(Stretch(1.0))
            .height(Stretch(1.0));
        Binding::new(cx, s.checked, move |cx| {
            let list: Vec<Row> = s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| rows(a, c)));
            let marks = list.iter().filter(|r| r.mark).count();
            let any_fit = list.iter().any(|r| r.fit.is_some());
            let details = s.export_details.get_untracked();
            super::dialog::begin();
            let panel = VStack::new(cx, |cx| {
                super::dialog::Keys.build(cx);
                let head = if marks == 0 { "CHECKER · nothing to fix: the export plays what you hear".to_string() } else { format!("CHECKER · {marks} mark(s): the export won't play these as you hear them") };
                Label::new(cx, head).class("section-title");
                ScrollView::new(cx, move |cx| {
                    VStack::new(cx, move |cx| {
                        for r in list {
                            row(cx, r);
                        }
                        // SN7: the counts the export dialog no longer shows
                        // (size, CPU per frame, start-up, loop), from its last
                        // check of an NES file: here, where a person asks for detail.
                        if !details.is_empty() {
                            Label::new(cx, "THE NES FILE IN DETAIL").class("section-title").id("report-details");
                            for l in details.clone() {
                                Label::new(cx, l).class("report-msg");
                            }
                        }
                    })
                    .height(Auto)
                    .gap(Pixels(4.0));
                })
                .height(Pixels(360.0));
                HStack::new(cx, |cx| {
                    // Close is the panel's one white default button (Enter); Fit all
                    // changes the song, so it is a plain button, never the default.
                    if any_fit {
                        let b = Button::new(cx, |cx| Label::new(cx, "Fit all to hardware"))
                            .class("btn")
                            .on_press(|cx| cx.emit(AppEvent::ReportFit(None)))
                            .help("Fit every note that has a Fit: the last note wins (N-01), out-of-range notes move by octaves (N-02), notes with no sample go (N-08). One undo step.");
                        super::dialog::place(b);
                    }
                    super::dialog::default_button(cx, "Close", Some(|cx| cx.emit(AppEvent::ReportClose))).help("Close (Esc or Enter).");
                })
                .gap(Pixels(8.0))
                .height(Auto);
            })
            .class("export-dialog")
            .class("report-dialog")
            .position_type(PositionType::Absolute)
            .left(Stretch(1.0))
            .right(Stretch(1.0))
            .top(Pixels(crate::menubar::height() + crate::theme::tokens::TOPBAR_HEIGHT + 24.0));
            super::dialog::frame(panel);
        });
    });
}

fn row(cx: &mut Context, r: Row) {
    let index = r.index;
    HStack::new(cx, |cx| {
        Label::new(cx, r.rule).class("report-rule").toggle_class("report-mark", r.mark);
        VStack::new(cx, |cx| {
            Label::new(cx, r.place.clone()).class("report-where");
            Label::new(cx, r.message.clone()).class("report-msg");
        })
        .width(Stretch(1.0))
        .height(Auto);
        if r.can_jump {
            let b = Button::new(cx, |cx| Label::new(cx, "Go to"))
                .class("btn")
                .on_press(move |cx| cx.emit(AppEvent::ReportJump(index)))
                .help("Select it: a note opens in the piano roll, a device or strip selects its track.");
            super::dialog::place(b);
        }
        if let Some(fit) = r.fit {
            let (text, why) = match fit {
                crate::checker::Fit::LastNoteWins => ("Fit", "The last note wins: the earlier one is cut where the next starts."),
                crate::checker::Fit::FoldOctaves => ("Fit", "Move this note by octaves into the channel's range."),
                crate::checker::Fit::RemoveNote => ("Fit", "Remove this note (it has no sample)."),
            };
            let b = Button::new(cx, move |cx| Label::new(cx, text)).class("btn").on_press(move |cx| cx.emit(AppEvent::ReportFit(Some(index)))).help(why);
            super::dialog::place(b);
        }
    })
    .class("report-row")
    .toggle_class("report-info", !r.mark);
}
