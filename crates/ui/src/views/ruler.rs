//! Bar/beat ruler with a draggable playhead handle.

use vizia::prelude::*;
use vizia::vg;

use super::gfx::{self, Face};
use crate::state::*;
use crate::theme::tokens::*;
use crate::{AppEvent, Signals};

pub struct Ruler {
    s: Signals,
    scrubbing: bool,
    /// A press away from the brace, above the scrub area: a click (under
    /// 3 px) sets the playhead as before; a drag navigates (polish 2 §7.1:
    /// vertical zooms, anchored at the grabbed bar; horizontal scrolls).
    /// Shift+drag scrubs (P2-R), as a press in the scrub area or on the
    /// playhead marker does (PH1).
    nav: Option<super::overview::NavDrag>,
    /// Loop brace drag: what's grabbed, press x, and the loop at press.
    brace: Option<(BracePart, f32, f64, f64)>,
    /// Retained background, ticks and labels; re-rendered when the view changes.
    layer: std::cell::RefCell<Option<(u64, vg::Image)>>,
    /// Pre-rendered playhead handle (glow + shape) and its scale factor.
    handle: std::cell::RefCell<Option<(f32, vg::Image)>>,
}

/// Which part of the loop brace a drag holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BracePart {
    Start,
    End,
    Body,
}

/// Loop brace: 4 px along the ruler's top (VISUAL-SPEC.md §2.3); it can be
/// grabbed a little below that, and at its ends (logical px).
const BRACE_TOP: f32 = 0.0;
const BRACE_H: f32 = 4.0;
const BRACE_GRAB_H: f32 = 8.0;
const BRACE_EDGE: f32 = 4.0;
/// The brace's gradient while looping (top → bottom) and its glow; neutral
/// grey while the loop is off.
const BRACE_ON: [Rgba; 2] = [Rgba::hex(0xD3E05E), Rgba::hex(0xA9B83A)];
const BRACE_OFF: [Rgba; 2] = [Rgba::hex(0x5A5A5A), Rgba::hex(0x404040)];
const BRACE_GLOW_A: f32 = 0.45;
const BRACE_GLOW_R: f32 = 6.0;

/// The playhead marker: the mockup's 12 × 18 pentagon-with-stem, its stem
/// ending at the ruler's bottom (logical px; in the arrangement's 28 px ruler
/// its top is 10 px down). The piano roll's ruler draws the same marker.
pub const HANDLE_W: f32 = 12.0;
pub const HANDLE_H: f32 = 18.0;
/// Padding around the handle image (its 1 px stroke).
const HANDLE_PAD: f32 = 2.0;

impl Ruler {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        Self {
            s,
            scrubbing: false,
            nav: None,
            brace: None,
            layer: Default::default(),
            handle: Default::default(),
        }
        .build(cx, |_| {})
        .bind(s.transport, |mut h| h.needs_redraw())
        .bind(s.arrangement, |mut h| h.needs_redraw())
        .bind(s.loop_on, |mut h| h.needs_redraw())
    }

    /// The part of the loop brace under the mouse, if any.
    fn brace_at(&self, cx: &EventContext) -> Option<BracePart> {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let (x, y) = ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s);
        if !(BRACE_TOP - 2.0..=BRACE_TOP + BRACE_GRAB_H).contains(&y) {
            return None;
        }
        let (view, (ls, le)) = (
            self.s.arrangement.with_untracked(|a| a.view),
            self.s.transport.with_untracked(|t| (t.loop_start_ticks, t.loop_end_ticks)),
        );
        let (x0, x1) = (view.tick_to_x(ls) as f32, view.tick_to_x(le) as f32);
        if (x - x0).abs() <= BRACE_EDGE {
            Some(BracePart::Start)
        } else if (x - x1).abs() <= BRACE_EDGE {
            Some(BracePart::End)
        } else if x > x0 && x < x1 {
            Some(BracePart::Body)
        } else {
            None
        }
    }

    fn drag_brace(&self, cx: &mut EventContext) {
        let Some((part, x0, s0, e0)) = self.brace else { return };
        let b = cx.bounds();
        let x = (cx.mouse().cursor_x - b.x) / cx.scale_factor();
        let bypass = crate::input::bypass_snap(cx.modifiers());
        let (start, end) = self.s.arrangement.with_untracked(|a| {
            let (view, snap) = (a.view, a.grid_in());
            let d = view.px_to_ticks((x - x0) as f64);
            let q = |t: f64| -> f64 {
                if bypass {
                    t.max(0.0)
                } else {
                    snap.round(t as i64).max(0) as f64
                }
            };
            // The least loop: one grid step where it ends (Start) or starts
            // (End): the bar there for a bar grid.
            let g = |t: f64| snap.ticks_at(t as i64) as f64;
            match part {
                BracePart::Body => {
                    let ns = q(s0 + d);
                    (ns, ns + (e0 - s0))
                }
                BracePart::Start => (q(s0 + d).min(e0 - g(e0 - 1.0)), e0),
                BracePart::End => (s0, q(e0 + d).max(s0 + g(s0))),
            }
        });
        cx.emit(AppEvent::SetLoop(start, end));
    }

    /// The press is in the scrub area (the ruler's bottom band) or on the
    /// playhead marker (PH1).
    fn scrub_at(&self, cx: &EventContext) -> bool {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let (x, y) = ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s);
        let view = self.s.arrangement.with_untracked(|a| a.view);
        let ph = view.tick_to_x(self.s.transport.with_untracked(|t| t.playhead_ticks)) as f32;
        in_scrub(x, y, b.h / s, ph)
    }

    fn set_from_mouse(&self, cx: &mut EventContext) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let x = ((cx.mouse().cursor_x - b.x) / s) as f64;
        let bypass = crate::input::bypass_snap(cx.modifiers());
        let t = self.s.arrangement.with_untracked(|a| {
            let t = a.view.x_to_tick(x).max(0.0);
            if bypass {
                t
            } else {
                a.grid_in().round(t as i64).max(0) as f64
            }
        });
        cx.emit(AppEvent::SetPlayhead(t));
    }
}

/// Whether (x, y), logical px from a ruler's top left, is in its scrub area:
/// the bottom [`RULER_SCRUB_H`] px, or on the playhead marker at `playhead_x`
/// (PH1). The arrangement's and the piano roll's rulers share it.
pub fn in_scrub(x: f32, y: f32, ruler_h: f32, playhead_x: f32) -> bool {
    in_scrub_band(y, ruler_h) || ((x - playhead_x).abs() <= HANDLE_W * 0.5 && y >= ruler_h - HANDLE_H && y < ruler_h)
}

/// Whether `y` is in a ruler's bottom band, the scrub area proper: there a
/// double-click is two clicks, not Zoom to Fit (above it, on the marker, the
/// second click of a double-click lands on the marker the first one placed).
pub fn in_scrub_band(y: f32, ruler_h: f32) -> bool {
    y >= ruler_h - RULER_SCRUB_H && y < ruler_h
}

/// The scrub area's hover help (PH1).
pub const SCRUB_HELP: &str = "Scrub area: click to place the playhead (while playing, playback jumps there) · drag to move it";

/// The beat-time ruler's hover help (polish 2 §6.5, §7.1).
pub const RULER_HELP: &str = "Ruler: click to place the playhead · drag up or down to zoom, sideways to scroll · Shift+drag scrubs · double-click to fit";

/// The least room (logical px) a bar number gets.
const LABEL_ROOM: f64 = 44.0;

/// Picks a bar-label step so labels never collide.
pub fn label_step(px_per_bar: f64) -> u32 {
    [1u32, 2, 4, 8, 16, 32, 64]
        .into_iter()
        .find(|n| px_per_bar * *n as f64 >= LABEL_ROOM)
        .unwrap_or(128)
}

impl View for Ruler {
    fn element(&self) -> Option<&'static str> {
        Some("ruler")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                if let Some(part) = self.brace_at(cx) {
                    let b = cx.bounds();
                    let x = (cx.mouse().cursor_x - b.x) / cx.scale_factor();
                    let (ls, le) = self
                        .s
                        .transport
                        .with_untracked(|t| (t.loop_start_ticks, t.loop_end_ticks));
                    self.brace = Some((part, x, ls, le));
                    // One brace drag is one undo step (F-33).
                    cx.emit(AppEvent::GestureBegin);
                } else if cx.modifiers().shift() || self.scrub_at(cx) {
                    // PH1: the scrub area places the playhead at once, stopped
                    // or playing, and a drag moves it with the pointer.
                    self.scrubbing = true;
                    self.set_from_mouse(cx);
                } else {
                    let s = cx.scale_factor();
                    let b = cx.bounds();
                    let win = (cx.mouse().cursor_x / s, cx.mouse().cursor_y / s);
                    let view = self.s.arrangement.with_untracked(|a| a.view);
                    self.nav = Some(super::overview::NavDrag::new(win, view, win.0 - b.x / s));
                }
                cx.capture();
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left) if self.brace_at(cx).is_some() => {
                // Double-click the brace to switch the loop on/off.
                cx.emit(AppEvent::ToggleLoop);
                meta.consume();
            }
            // A14, R32: a double-click on the ruler zooms to the time
            // selection, or with none to the whole song.
            WindowEvent::MouseDoubleClick(MouseButton::Left) if !in_scrub_band((cx.mouse().cursor_y - cx.bounds().y) / cx.scale_factor(), cx.bounds().h / cx.scale_factor()) => {
                cx.emit(AppEvent::Run(crate::shortcuts::Action::ZoomToFit));
                meta.consume();
            }
            // A20: Set Loop to Selection, Zoom to Fit.
            WindowEvent::MouseDown(MouseButton::Right) => {
                let s = cx.scale_factor();
                cx.emit(AppEvent::ContextMenu(crate::edit::MenuSite::Ruler, cx.mouse().cursor_x / s, cx.mouse().cursor_y / s));
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) if self.scrubbing => self.set_from_mouse(cx),
            WindowEvent::MouseMove(_, _) if self.nav.is_some() => {
                let s = cx.scale_factor();
                let b = cx.bounds();
                let win = (cx.mouse().cursor_x / s, cx.mouse().cursor_y / s);
                let Some(d) = self.nav.as_mut() else { return };
                if d.update_moved(win) {
                    // The grabbed bar stays under the mouse: content follows
                    // it sideways; up and down zoom around it.
                    let v = d.view(win.1 - d.press.1, win.0 - b.x / s);
                    let before = self.s.arrangement.with_untracked(|a| a.view);
                    self.s.arrangement.update(|a| a.view = v);
                    crate::pause_follow(&self.s, crate::follow_why_of(&before, &v));
                    cx.emit(WindowEvent::SetCursor(CursorIcon::ZoomIn));
                }
            }
            WindowEvent::MouseMove(_, _) if self.brace.is_some() => self.drag_brace(cx),
            // AR-13: the wheel scrolls (and Ctrl / Cmd zooms) as over the lanes.
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) => {
                let b = cx.bounds();
                let x = (cx.mouse().cursor_x - b.x) / cx.scale_factor();
                if let Some(d) = crate::input::Scroll::of(we, cx.scale_factor()) {
                    super::arrangement::wheel(cx, &self.s, x as f64, d, false);
                }
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) => {
                let (icon, help) = match self.brace_at(cx) {
                    Some(BracePart::Start | BracePart::End) => (Some(CursorIcon::EwResize), "Loop brace: drag an end to resize · double-click to switch the loop"),
                    Some(BracePart::Body) => (Some(CursorIcon::Grab), "Loop brace: drag to move · double-click to switch the loop"),
                    // PH1, CU1: the scrub area's own cursor, Live's speaker.
                    None if self.scrub_at(cx) => (None, SCRUB_HELP),
                    // §7.1: the zoom cursor over the beat-time ruler.
                    None => (Some(CursorIcon::ZoomIn), RULER_HELP),
                };
                match icon {
                    Some(icon) => cx.emit(WindowEvent::SetCursor(icon)),
                    None => crate::scrub_cursor::show(cx),
                }
                cx.emit(AppEvent::HoverHelp(help.into()));
            }
            WindowEvent::MouseLeave if self.brace.is_none() && !self.scrubbing && self.nav.is_none() => {
                cx.emit(WindowEvent::SetCursor(CursorIcon::Default));
                cx.emit(AppEvent::HoverHelp(String::new()));
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.nav.is_some() => {
                let d = self.nav.take().unwrap();
                cx.release();
                if !d.moved {
                    // A click: the playhead goes there, as before.
                    self.set_from_mouse(cx);
                }
                if crate::dev::enabled() {
                    let v = self.s.arrangement.with_untracked(|a| a.view);
                    eprintln!("dev: ruler {} px_per_bar {:.2} scroll {:.0}", if d.moved { "drag" } else { "click" }, v.px_per_bar(), v.scroll_ticks);
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.scrubbing || self.brace.is_some() => {
                if self.brace.take().is_some() {
                    cx.emit(AppEvent::GestureEnd);
                }
                self.scrubbing = false;
                cx.release();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Ruler);
        let b = cx.bounds();
        let s = cx.scale_factor();
        let rect: vg::Rect = b.into();
        let (view, loop_end, loop_start) = (
            self.s.arrangement.with_untracked(|a| a.view),
            self.s.transport.with_untracked(|t| t.loop_end_ticks),
            self.s.transport.with_untracked(|t| t.loop_start_ticks),
        );
        let ph = self.s.transport.with_untracked(|t| t.playhead_ticks);
        let loop_on = self.s.loop_on.get_untracked();

        canvas.save();
        canvas.clip_rect(rect, None, None);

        // Static part, retained until the view, loop or bounds change.
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            for v in [rect.left, rect.top, rect.width(), rect.height(), s] {
                v.to_bits().hash(&mut h);
            }
            view.px_per_tick.to_bits().hash(&mut h);
            view.scroll_ticks.to_bits().hash(&mut h);
            loop_end.to_bits().hash(&mut h);
            loop_start.to_bits().hash(&mut h);
            loop_on.hash(&mut h);
            self.s.arrangement.with_untracked(|a| crate::snap::meter_key(&a.meter)).hash(&mut h);
            h.finish()
        };
        let mut layer = self.layer.borrow_mut();
        if layer.as_ref().is_none_or(|(k, _)| *k != key) {
            let (w, h) = (rect.width().ceil() as i32, rect.height().ceil() as i32);
            *layer = canvas
                .new_surface(&vg::ImageInfo::new_n32_premul((w, h), None), None)
                .map(|mut surface| {
                    let lc = surface.canvas();
                    lc.translate((-rect.left, -rect.top));
                    self.s.arrangement.with_untracked(|a| draw_static(lc, rect, s, &view, &a.meter, (loop_start, loop_end), loop_on));
                    (key, surface.image_snapshot())
                });
        }
        match layer.as_ref() {
            Some((_, img)) => {
                canvas.draw_image(img, (rect.left, rect.top), None);
            }
            None => self.s.arrangement.with_untracked(|a| draw_static(canvas, rect, s, &view, &a.meter, (loop_start, loop_end), loop_on)),
        }
        drop(layer);

        // Playhead handle, blitted from a pre-rendered image.
        let px = (rect.left + view.tick_to_x(ph) as f32 * s).round();
        if px >= rect.left - 10.0 * s && px <= rect.right + 10.0 * s {
            let mut handle = self.handle.borrow_mut();
            if handle.as_ref().is_none_or(|(hs, _)| *hs != s) {
                *handle = render_handle(s).map(|img| (s, img));
            }
            if let Some((_, img)) = handle.as_ref() {
                draw_handle(canvas, img, px, rect.top, RULER_HEIGHT, s);
            }
        }
        canvas.restore();
    }
}

/// Bar numbers: Inter 500 11, 4 px after the bar line, baseline 18
/// (logical px); the TRACKS cell shares the baseline.
const LABEL_PX: f32 = 11.0;
pub const LABEL_BASELINE: f32 = 18.0;

/// The bar numbers' baseline (device px) in a band whose snapped top is
/// `top`; the TRACKS cell's label shares it.
pub fn label_base(top: f32, _h: f32, s: f32) -> f32 {
    (top + LABEL_BASELINE * s).round()
}
/// Tick heights from the bottom edge (logical px): beats, sixteenths.
const TICK_BEAT: f32 = 8.0;
const TICK_SIXTEENTH: f32 = 4.0;
/// Narrowest sixteenth (logical px) that still gets a tick.
const SIXTEENTH_MIN_PX: f32 = 5.0;

/// Calls `f` with each bar line the ruler draws over `left .. left + w`
/// (device px): its x (whole px), the bar, and whether it is labelled. The
/// bars are the meter map's, numbered on through changes (batch 5 spec §2.3,
/// MT2). The zoom is a 4/4 bar's width; zoomed out, the lines and labels
/// thin out by each bar's own width.
pub fn each_bar(view: &Viewport, meter: &MeterMap, left: f32, w: f32, s: f32, mut f: impl FnMut(f32, &crate::state::meter::Bar, bool)) {
    let ppb = view.px_per_bar();
    // From the bar at the left edge, the view's width in 4/4 bars and two
    // more, as the ruler has always drawn them.
    let first = meter.bar_at(view.scroll_ticks.max(0.0).floor() as i64);
    let to = first.start + ((w as f64 / s as f64 / ppb).ceil() as i64 + 2) * TICKS_PER_BAR as i64;
    for b in meter.bars(first.start, to) {
        let bar_px = view.px_per_tick * b.sig.bar_ticks() as f64;
        let (step, thin) = (label_step(bar_px) as i64, super::lane_grid::bar_step(bar_px) as i64);
        let bar = b.number - 1;
        if bar.rem_euclid(thin) != 0 {
            continue;
        }
        let x = (left + view.tick_to_x(b.start as f64) as f32 * s).round();
        // A short bar narrower than a label's room isn't labelled, so its
        // number and the next don't overlap.
        let room = !b.is_short() || view.px_per_tick * b.len as f64 >= LABEL_ROOM;
        f(x, &b, room && bar.rem_euclid(step) == 0);
    }
}

/// Background, loop brace, bar lines, ticks, labels and the bottom hairline.
/// The bars are the meter map's, numbered on through changes (batch 5 spec
/// §2.3, MT2); the ticks mark its beats (the signature's note) and the
/// sixteenths between.
fn draw_static(
    canvas: &Canvas,
    rect: vg::Rect,
    s: f32,
    view: &Viewport,
    meter: &MeterMap,
    (loop_start, loop_end): (f64, f64),
    loop_on: bool,
) {
    canvas.draw_rect(rect, &gfx::fill(RULER_BG));
    let hl = gfx::hairline(s);

    let f = gfx::font(Face::Medium, LABEL_PX * s);
    let major_ink = gfx::fill(RULER_TICK);
    let minor_ink = gfx::fill(RULER_TICK_MINOR);
    let ticks_bottom = rect.bottom - hl;
    let ppb = view.px_per_bar();
    let six_px = ppb as f32 / 16.0;
    each_bar(view, meter, rect.left, rect.width(), s, |x, b, major| {
        if major {
            // A labelled bar: a line the ruler's full height, and its number.
            canvas.draw_rect(vg::Rect::from_ltrb(x, rect.top, x + hl, ticks_bottom), &major_ink);
            let label = format!("{}", b.number);
            gfx::draw_text(canvas, &label, (x + 4.0 * s).round(), label_base(rect.top, rect.height(), s), &f, TEXT_LO);
        } else {
            canvas.draw_rect(vg::Rect::from_ltrb(x, ticks_bottom - TICK_BEAT * s, x + hl, ticks_bottom), &major_ink);
        }
        // Beat ticks (8 px) and sixteenth ticks (4 px) when there is room.
        if ppb >= 60.0 {
            let (six, beat) = (TICKS_PER_BAR / 16, b.sig.beat_ticks());
            for k in (1..).take_while(|k| k * six < b.len) {
                let beat = (k * six).is_multiple_of(beat);
                if !beat && six_px < SIXTEENTH_MIN_PX {
                    continue;
                }
                let tx = (x + k as f32 * six_px * s).round();
                let h = if beat { TICK_BEAT } else { TICK_SIXTEENTH } * s;
                canvas.draw_rect(vg::Rect::from_ltrb(tx, ticks_bottom - h, tx + hl, ticks_bottom), if beat { &major_ink } else { &minor_ink });
            }
        }
    });

    // The loop brace over the loop range: lime while looping (with a soft
    // glow), neutral grey while off. Drag the body to move it, the ends to
    // resize it; a double-click switches the loop.
    let lx0 = (rect.left + view.tick_to_x(loop_start) as f32 * s).round();
    let lx1 = (rect.left + view.tick_to_x(loop_end) as f32 * s).round();
    let brace = vg::Rect::from_ltrb(lx0, rect.top + BRACE_TOP * s, lx1, rect.top + (BRACE_TOP + BRACE_H) * s);
    if brace.right > rect.left && brace.left < rect.right {
        let [top, bottom] = if loop_on { BRACE_ON } else { BRACE_OFF };
        if loop_on {
            let mut g = gfx::fill(ACCENT.with_alpha(BRACE_GLOW_A));
            g.set_mask_filter(vg::MaskFilter::blur(vg::BlurStyle::Normal, BRACE_GLOW_R * 0.5 * s, false));
            canvas.draw_rect(brace, &g);
        }
        canvas.draw_rect(brace, &gfx::vgrad(brace, top, bottom));
    }

    // The one hairline where the ruler meets the tracks.
    canvas.draw_rect(vg::Rect::from_ltrb(rect.left, rect.bottom - hl, rect.right, rect.bottom), &gfx::fill(LINE_SOFT));
}

/// Draws the marker image at the playhead's device x `px` in a ruler whose
/// top is `top` (device px) and height `ruler_h` (logical px); the marker's
/// centre sits on the playhead line's centre.
pub fn draw_handle(canvas: &Canvas, img: &vg::Image, px: f32, top: f32, ruler_h: f32, s: f32) {
    let pad = HANDLE_PAD * s;
    let left = (px + 0.5 * gfx::hairline(s) - HANDLE_W * 0.5 * s - pad).round();
    let top = (top + (ruler_h - HANDLE_H) * s - pad).round();
    canvas.draw_image(img, (left, top), None);
}

/// The playhead marker: a pentagon (`#E6E6E6`, 1 px white stroke) with a
/// 1 px stem down to the ruler's bottom ([`HANDLE_H`] in all), rendered once
/// per scale.
pub fn render_handle(s: f32) -> Option<vg::Image> {
    let pad = HANDLE_PAD * s;
    let stem_end = HANDLE_H * s;
    let iw = (HANDLE_W * s + 2.0 * pad).ceil() as i32;
    let ih = (stem_end + 2.0 * pad).ceil() as i32;
    let mut surface = vg::surfaces::raster_n32_premul((iw, ih))?;
    let c = surface.canvas();
    c.clear(vg::Color::TRANSPARENT);
    let o = (pad, pad);
    let body = gfx::svg_path("M1 0.5H11V7.5L6 13L1 7.5Z", o, s);
    c.draw_path(&body, &gfx::fill(NEUTRAL_HI));
    let mut edge = gfx::stroke(Rgba::white(1.0), s);
    edge.set_stroke_join(vg::PaintJoin::Round);
    c.draw_path(&body, &edge);
    // The stem: x 5.5..6.5 of the marker, from its tip to the ruler's bottom.
    c.draw_rect(vg::Rect::from_ltrb(pad + 5.5 * s, pad + 13.0 * s, pad + 6.5 * s, pad + stem_end), &gfx::fill(NEUTRAL_HI));
    Some(surface.image_snapshot())
}
