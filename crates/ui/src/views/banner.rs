//! The banner (Studio | NES spec §2, screen 3; SN4 job 2): on the NES side
//! only, and only when something differs, a 40 px band under the top bar
//! over the parts and lanes: the amber mark, "You're hearing your song the
//! way a real NES plays it." then, in `#9A9A9A`, "3 things sound different
//! from Studio." and **Show me** (the fix list). The count is the fix list's
//! row count. Nothing differs, or the Studio side: no banner (VISION
//! principle 6).

use vizia::prelude::*;

use crate::nes_marks::{self, NesMarks};
use crate::{AppEvent, HelpExt, Signals};

/// The band's height (spec §2).
pub const HEIGHT: f32 = 40.0;
/// The mark's width at 100 % (screen 3: 14 × 13).
const MARK_W: f32 = 14.0;

/// The band's height now: 40 px when it shows, else 0.
pub fn height(s: &Signals) -> f32 {
    if s.nes.with_untracked(|m| shown(m)) {
        HEIGHT
    } else {
        0.0
    }
}

/// Whether the banner lies over the Overview's row instead of taking a
/// row of its own: whenever the Overview shows (MS6, F15). The lanes then
/// stay where they are when it comes and goes, as on the Studio side.
pub fn overlays(s: &Signals) -> bool {
    s.settings.with_untracked(|st| st.show_overview)
}

/// The height the banner takes from the lanes now: none when it
/// [`overlays`] the Overview, else [`height`].
pub fn taken(s: &Signals) -> f32 {
    if overlays(s) {
        0.0
    } else {
        height(s)
    }
}

/// Whether the banner shows for these marks (none on the Studio side: its
/// marks are empty).
pub fn shown(m: &NesMarks) -> bool {
    m.rows > 0
}

/// The band; `overlay`: over the Overview's row ([`overlays`]), at the top
/// of its parent and out of its layout.
pub fn build(cx: &mut Context, s: Signals, overlay: bool) {
    let rows = Memo::new(move |_| s.nes.with(|m| m.rows));
    Binding::new(cx, rows, move |cx| {
        let n = rows.get();
        if n == 0 {
            return;
        }
        let band = HStack::new(cx, move |cx| {
            Mark.build(cx, |_| {}).width(Pixels(MARK_W)).height(Pixels(13.0)).class("nes-banner-mark");
            Label::new(cx, nes_marks::BANNER).class("nes-banner-text").id("nes-banner-text");
            Label::new(cx, nes_marks::banner_count(n)).class("nes-banner-count").id("nes-banner-count");
            Element::new(cx).width(Stretch(1.0)).height(Pixels(1.0));
            Button::new(cx, |cx| Label::new(cx, nes_marks::SHOW_ME))
                .class("btn")
                .id("nes-banner-show")
                .on_press(|cx| cx.emit(AppEvent::FixOpen))
                .help("Show what sounds different on the NES, each with a fix you can listen to first.");
        })
        .class("nes-banner")
        .id("nes-banner")
        .height(Pixels(HEIGHT));
        if overlay {
            band.position_type(PositionType::Absolute).top(Pixels(0.0)).left(Pixels(0.0));
        }
    });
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
