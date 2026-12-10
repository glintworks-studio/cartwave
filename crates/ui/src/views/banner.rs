//! The banner (Studio | NES spec §2, screen 3; SN4 job 2): on the NES side
//! only, and only when something differs, in row 2's spectrum box, left of
//! the Studio | NES switch (owner, d-2026-12-10-17; MS12): the amber mark,
//! "You're hearing your song the way a real NES plays it." then, in
//! `#9A9A9A`, "3 things sound different from Studio." and **Show me** (the
//! fix list). The count is the fix list's row count. Nothing differs, or the
//! Studio side: no banner, and the spectrum is in the box (VISION principle
//! 6). Row 2 has a fixed height, so the lanes never move when it comes and
//! goes, in every layout (the Overview shown or hidden, the mixer).

use vizia::prelude::*;

use crate::nes_marks::{self, NesMarks};
use crate::{AppEvent, HelpExt, Signals};

/// The band's height: the switch's (spec §2).
pub const HEIGHT: f32 = crate::theme::tokens::SWITCH_H;
/// The mark's width at 100 % (screen 3: 14 × 13).
const MARK_W: f32 = 14.0;

/// Whether the banner shows for these marks (none on the Studio side: its
/// marks are empty).
pub fn shown(m: &NesMarks) -> bool {
    m.rows > 0
}

/// Row 2's box left of the switch: the banner while it [`shown`], else
/// `spectrum`. Only one of them exists at a time, so a hidden spectrum
/// costs nothing (it isn't drawn or laid out).
pub fn build_box(cx: &mut Context, s: Signals, spectrum: impl Fn(&mut Context) + 'static) {
    let on = Memo::new(move |_| s.nes.with(|m| shown(m)));
    Binding::new(cx, on, move |cx| {
        if on.get() {
            build(cx, s);
        } else {
            spectrum(cx);
        }
    });
}

/// The band, filling the box.
fn build(cx: &mut Context, s: Signals) {
    let rows = Memo::new(move |_| s.nes.with(|m| m.rows));
    HStack::new(cx, move |cx| {
        Mark.build(cx, |_| {}).width(Pixels(MARK_W)).height(Pixels(13.0)).class("nes-banner-mark");
        Label::new(cx, nes_marks::BANNER).class("nes-banner-text").id("nes-banner-text");
        Label::new(cx, rows.map(|n| nes_marks::banner_count(*n))).class("nes-banner-count").id("nes-banner-count");
        Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
        Button::new(cx, |cx| Label::new(cx, nes_marks::SHOW_ME))
            .class("btn")
            .id("nes-banner-show")
            .on_press(|cx| cx.emit(AppEvent::FixOpen))
            .help("Show what sounds different on the NES, each with a fix you can listen to first.");
    })
    .class("nes-banner")
    .id("nes-banner")
    .width(Stretch(1.0))
    .height(Pixels(HEIGHT));
}

/// The amber warning mark, 14 px wide (the status bar's, scaled).
struct Mark;

impl View for Mark {
    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let s = cx.scale_factor();
        let b = cx.bounds();
        let k = MARK_W / super::chrome::WARN_W;
        super::chrome::draw_warn_mark(canvas, ((b.x).round(), (b.y).round()), s * k);
    }
}
