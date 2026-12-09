//! The fix list (Studio | NES spec §4, screens 4 and 5; SN4): a panel 640 px
//! wide at the right, under the top bar, over the lanes, so the parts stay
//! in view. One row per kind of thing per part: the part (amber) and where,
//! one sentence, the fix choices as radio buttons, Listen and Apply, and in
//! grey why the default was chosen. The checker's IDs never show here: they
//! stay in the report's details (Details…), with the NES file's counts.

use vizia::prelude::*;

use crate::fixes::{self, Row};
use crate::theme::tokens::{STATUS_BAR_HEIGHT, TOPBAR_HEIGHT, TOPBAR_ROW2_H};
use crate::{AppEvent, HelpExt, Signals};

/// The panel's width (spec §4).
pub const WIDTH: f32 = 640.0;

pub fn build(cx: &mut Context, s: Signals) {
    Binding::new(cx, s.fix_open, move |cx| {
        if !s.fix_open.get() {
            super::dialog::closed();
            return;
        }
        // A fresh list starts at its top, unless it opens at a row.
        if s.fix_goto.get_untracked().is_none() {
            s.fix_scroll.set(0.0);
        }
        // Clicks beside the panel close it; nothing is dimmed (the parts stay in view).
        super::modal::Backdrop::new(cx, AppEvent::FixClose).class("fix-backdrop").position_type(PositionType::Absolute).width(Stretch(1.0)).height(Stretch(1.0));
        Binding::new(cx, s.checked, move |cx| {
            Binding::new(cx, s.fix_choices, move |cx| {
                Binding::new(cx, s.fix_listening, move |cx| panel(cx, s));
            });
        });
    });
}

fn panel(cx: &mut Context, s: Signals) {
    let rows: Vec<Row> = s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| fixes::rows(a, c)));
    let picked = s.fix_choices.get_untracked();
    let playing = s.fix_listening.get_untracked();
    let n_apply = fixes::appliable(&rows);
    super::dialog::begin();
    // Under the banner (spec §4) when it shows.
    let top = crate::menubar::height() + TOPBAR_HEIGHT + TOPBAR_ROW2_H + super::banner::height(&s);
    let goto = s.fix_goto.get_untracked().and_then(|k| rows.iter().position(|r| r.key == k));
    let bottom = if crate::status_bar_shown() { STATUS_BAR_HEIGHT } else { 0.0 };
    let p = VStack::new(cx, move |cx| {
        super::dialog::Keys.build(cx);
        Label::new(cx, fixes::title(rows.len())).class("fix-title");
        Label::new(cx, fixes::SUBTITLE).class("fix-sub");
        // The scroll position is kept when a choice rebuilds the panel (it
        // went back to the top: job 1's finding).
        ScrollView::new(cx, move |cx| {
            VStack::new(cx, move |cx| {
                    for (i, r) in rows.into_iter().enumerate() {
                        let pick = picked.iter().find(|p| p.0 == r.key).map(|p| p.1);
                        row(cx, s, i, r, pick, playing, goto == Some(i));
                    }
                })
                .id("fix-rows")
                .height(Auto)
                .gap(Pixels(0.0));
        })
        .id("fix-scroll")
        .scroll_y(s.fix_scroll.get_untracked())
        .on_scroll(move |_, _, y| s.fix_scroll.set(y))
        .height(Stretch(1.0));
        Label::new(cx, fixes::KEPT_NOTE).class("fix-sub").class("fix-note");
        HStack::new(cx, move |cx| {
            if n_apply > 0 {
                let b = Button::new(cx, move |cx| Label::new(cx, fixes::apply_all_label(n_apply)))
                    .class("btn")
                    .id("fix-apply-all")
                    .on_press(|cx| cx.emit(AppEvent::FixApplyAll))
                    .help("Apply every fix in the list, each with its choice. One undo step; every part keeps its original.");
                super::dialog::place(b);
            }
            let d = Button::new(cx, |cx| Label::new(cx, fixes::DETAILS))
                .class("btn")
                .id("fix-details")
                .on_press(|cx| cx.emit(AppEvent::ReportOpen))
                .help("The checker's report: every rule it checks, and the NES file's numbers.");
            super::dialog::place(d);
            Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
            super::dialog::default_button(cx, fixes::CLOSE, Some(|cx| cx.emit(AppEvent::FixClose))).id("fix-close").help("Close (Esc or Enter). Nothing changes.");
        })
        .class("fix-foot");
    })
    .class("fix-panel")
    .id("fix-panel")
    .position_type(PositionType::Absolute)
    .left(Stretch(1.0))
    .right(Pixels(0.0))
    .top(Pixels(top))
    .bottom(Pixels(bottom))
    .width(Pixels(WIDTH))
    .height(Stretch(1.0));
    super::dialog::frame(p);
}

/// A row of the list. The row the list opens at (a click on a tag or a
/// badge), once laid out, scrolls the list so that it sits at the top.
struct RowBox {
    s: Signals,
    goto: bool,
}

impl View for RowBox {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, _| {
            if let WindowEvent::GeometryChanged(_) = we {
                if !self.goto {
                    return;
                }
                let (Some(sv), Some(rows)) = (cx.resolve_entity_identifier("fix-scroll"), cx.resolve_entity_identifier("fix-rows")) else { return };
                let (view, content, row) = (cx.cache.get_bounds(sv), cx.cache.get_bounds(rows), cx.bounds());
                if content.h <= 0.0 || row.h <= 0.0 {
                    return;
                }
                let y = scroll_to(row.y - content.y, content.h, view.h);
                self.goto = false;
                self.s.fix_goto.set(None);
                self.s.fix_scroll.set(y);
                cx.emit_to(sv, ScrollEvent::SetY(y));
            }
        });
    }
}

/// The scroll position (0..1) that puts a row `row_top` px into content
/// `content_h` px tall at the top of a view `view_h` px tall (as far as the
/// list goes: the last rows sit lower).
pub fn scroll_to(row_top: f32, content_h: f32, view_h: f32) -> f32 {
    if content_h <= view_h {
        return 0.0;
    }
    (row_top / (content_h - view_h)).clamp(0.0, 1.0)
}

fn row(cx: &mut Context, s: Signals, i: usize, r: Row, pick: Option<fixes::Choice>, playing: Option<fixes::Key>, goto: bool) {
    let key = r.key;
    let chosen = r.chosen(pick);
    RowBox { s, goto }.build(cx, move |cx| {
        HStack::new(cx, |cx| {
            Label::new(cx, r.part.clone()).class("fix-part");
            Label::new(cx, r.place.clone()).class("fix-where");
            Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
            Label::new(cx, r.why.clone()).class("fix-why");
        })
        .class("fix-head");
        Label::new(cx, r.says.clone()).class("fix-says");
        if r.choices.is_empty() {
            return;
        }
        // A single fix is said as a sentence, not a lone radio button
        // (d-2026-12-08-20).
        if let [one] = r.choices.as_slice() {
            Label::new(cx, r.sentence(*one)).class("fix-says").class("fix-one").id(format!("fix-one-{i}"));
        } else {
            VStack::new(cx, |cx| {
                for (j, c) in r.choices.iter().copied().enumerate() {
                    let on = Some(c) == chosen;
                    let text = r.label(c);
                    let b = Button::new(cx, move |cx| {
                        HStack::new(cx, move |cx| {
                            Element::new(cx).class("np-radio").toggle_class("on", on);
                            Label::new(cx, text).class("fix-opt-text");
                        })
                        .class("fix-opt-row")
                    })
                    .class("fix-opt")
                    .checked(on)
                    .id(format!("fix-opt-{i}-{j}"))
                    .on_press(move |cx| cx.emit(AppEvent::FixChoose(key, c)));
                    super::dialog::place(b);
                }
            })
            .class("fix-opts");
        }
        let is_playing = playing == Some(key);
        HStack::new(cx, move |cx| {
            let l = Button::new(cx, move |cx| Label::new(cx, if is_playing { fixes::STOP } else { fixes::LISTEN }))
                .class("btn")
                .toggle_class("fix-playing", is_playing)
                .id(format!("fix-listen-{i}"))
                .on_press(move |cx| cx.emit(AppEvent::FixListen(key)))
                .help("Hear this fix on the NES side, looped over its bars. Nothing changes until you apply it.");
            super::dialog::place(l);
            let a = Button::new(cx, |cx| Label::new(cx, fixes::APPLY))
                .class("btn")
                .id(format!("fix-apply-{i}"))
                .on_press(move |cx| cx.emit(AppEvent::FixApply(key)))
                .help("Change the part with this fix. One undo step; your original is kept (right-click the part).");
            super::dialog::place(a);
        })
        .class("fix-keys");
    })
    .class("fix-row")
    .id(format!("fix-row-{i}"));
}
