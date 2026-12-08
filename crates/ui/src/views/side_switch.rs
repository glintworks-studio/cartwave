//! The Studio | NES switch (docs/specs/studio-nes.md §2, SN1): at the right
//! end of the top bar's second row. A well 224 × 40 holding two segments
//! 108 × 32, STUDIO and the console's short name; the lit one is filled lime
//! (a toggle's on-state, VISUAL-SPEC §1), the other is grey text. One click on
//! the unlit segment flips what is heard; nothing else moves. Not shown in a
//! "Just music" project (`side::shown`).

use vizia::prelude::*;
use vizia::vg;

use super::gfx::{self, Face};
use crate::parts::Side;
use crate::theme::tokens::*;
use crate::{AppEvent, Signals};

/// The segments' text: Inter 700 12, tracked .06em, uppercase.
const TEXT_PX: f32 = 12.0;
const TRACKING: f32 = 0.06;

pub struct SideSwitch {
    s: Signals,
}

impl SideSwitch {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        Self { s }
            .build(cx, |_| {})
            .class("side-switch")
            .id("side-switch")
            .width(Pixels(SWITCH_W))
            .height(Pixels(SWITCH_H))
            .cursor(CursorIcon::Hand)
            .bind(s.side, |mut h| h.needs_redraw())
            .bind(s.target, |mut h| h.needs_redraw())
    }

    /// The segment under logical x (from the switch's left edge): STUDIO
    /// left, the console right; `None` in the inset around them.
    pub fn segment_at(x: f32) -> Option<Side> {
        let left = SWITCH_INSET;
        let mid = left + SWITCH_SEG_W;
        if (left..mid).contains(&x) {
            Some(Side::Studio)
        } else if (mid..mid + SWITCH_SEG_W).contains(&x) {
            Some(Side::Nes)
        } else {
            None
        }
    }
}

impl View for SideSwitch {
    fn element(&self) -> Option<&'static str> {
        Some("side-switch")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| {
            if let WindowEvent::MouseDown(MouseButton::Left) = we {
                let s = cx.scale_factor();
                let x = (cx.mouse().cursor_x - cx.bounds().x) / s;
                if let Some(side) = Self::segment_at(x) {
                    if side != self.s.side.get_untracked() {
                        cx.emit(AppEvent::SetSide(side));
                    }
                }
                meta.consume();
            }
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Chrome);
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        let hl = gfx::hairline(s);
        // The well: fill, a 1 px border, the inset shadow.
        let rr = gfx::rrect(r, RADIUS_KEY_BIG * s);
        canvas.draw_rrect(rr, &gfx::fill(SWITCH_WELL));
        gfx::css_inset_shadow(canvas, &rr, 0.0, s, 3.0 * s, 0.0, Rgba::black(0.8));
        let mut ring = gfx::stroke(STROKE, hl);
        ring.set_anti_alias(true);
        canvas.draw_rrect(gfx::rrect(r.with_inset((hl * 0.5, hl * 0.5)), RADIUS_KEY_BIG * s - hl * 0.5), &ring);
        let lit = self.s.side.get_untracked();
        let words = [(Side::Studio, crate::side::STUDIO), (Side::Nes, crate::side::console_word(self.s.target.get_untracked()))];
        let f = gfx::font(Face::Bold, TEXT_PX * s);
        let tr = TRACKING * TEXT_PX * s;
        for (k, (side, word)) in words.into_iter().enumerate() {
            let left = (r.left + (SWITCH_INSET + k as f32 * SWITCH_SEG_W) * s).round();
            let top = (r.top + SWITCH_INSET * s).round();
            let seg = vg::Rect::from_xywh(left, top, (SWITCH_SEG_W * s).round(), (SWITCH_SEG_H * s).round());
            let ink = if side == lit {
                // The mockup's `.switch b.on`: a soft lime glow (0 0 8px
                // .35), the fill, a 1 px top highlight (inset, white .45).
                let seg_rr = gfx::rrect(seg, SWITCH_SEG_RADIUS * s);
                canvas.draw_rrect(seg_rr, &super::topbar::glow(ACCENT.with_alpha(0.35), 8.0 * s));
                let paint = gfx::shaded(gfx::linear((0.0, seg.top), (0.0, seg.bottom), &[SWITCH_LIT_TOP, SWITCH_LIT_BOTTOM], None));
                canvas.draw_rrect(seg_rr, &paint);
                gfx::css_inset_shadow(canvas, &seg_rr, 0.0, s, 0.0, 0.0, Rgba::white(0.45));
                SWITCH_LIT_INK
            } else {
                TEXT_MID
            };
            let w = gfx::tracked_width(word, &f, tr);
            let base = gfx::css_baseline(&f, seg.top, seg.height()).round();
            gfx::draw_text_tracked(canvas, word, (seg.left + (seg.width() - w) * 0.5).round(), base, &f, tr, ink);
        }
    }
}

#[cfg(test)]
#[path = "side_switch_tests.rs"]
mod tests;
