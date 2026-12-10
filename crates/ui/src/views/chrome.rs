//! The window chrome from the reference prototype (docs/design/reference.png):
//! keys (M/S and friends), split stat pills, the transport capsule with the
//! time read-out, the spectrum box, and the track rows.
//!
//! Everything is drawn procedurally. The prototype's look lives in its 1 px
//! *gradient strokes* (a centre-bright sheen on the top edge of keys and
//! pills, bright-left / dark-right edges on colour strips), so those are
//! drawn as rings inside each shape with `gfx::ring*` / `gfx::top_sheen`.

use std::cell::{Cell, RefCell};

use vizia::prelude::*;
use vizia::vg;

use super::gfx::{self, Face};
use crate::theme::tokens::*;
use crate::{AppEvent, Signals};

/// Logical mouse position relative to the view.
fn local_mouse(cx: &EventContext) -> (f32, f32) {
    let b = cx.bounds();
    let s = cx.scale_factor();
    ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s)
}

fn mouse_inside(cx: &EventContext) -> bool {
    let b = cx.bounds();
    let (x, y) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
    x >= b.x && x <= b.x + b.w && y >= b.y && y <= b.y + b.h
}

/// A soft glow behind a path or text: the same shape blurred in `color`.
fn glow_paint(color: Rgba, blur: f32) -> vg::Paint {
    let mut p = gfx::fill(color);
    p.set_mask_filter(vg::MaskFilter::blur(vg::BlurStyle::Normal, blur, false));
    p
}

// ───────────────────────────────── Keys ─────────────────────────────────

/// What a key does and what lights it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Mute(usize),
    Solo(usize),
}

impl KeyAction {
    fn event(self) -> AppEvent {
        match self {
            KeyAction::Mute(i) => AppEvent::ToggleMute(i),
            KeyAction::Solo(i) => AppEvent::ToggleSolo(i),
        }
    }
}

/// Glyph size of single-letter keys and of word keys (logical px).
const KEY_LETTER_PX: f32 = 12.0;
const KEY_WORD_PX: f32 = 9.0;

/// What a plain track row's hover line starts with.
const TRACK_HELP_LEAD: &str = "Track: ";

/// A small hardware-style key: lit from below (dark top, lighter bottom),
/// a plain stroke with a centre-bright sheen along the top edge. Lit keys
/// (mute/solo on) get an accent glyph with a soft glow, like the loop light.
pub struct Key {
    s: Signals,
    label: &'static str,
    action: KeyAction,
    pressed: bool,
    hover: bool,
}

impl Key {
    pub fn new<'a>(
        cx: &'a mut Context,
        s: Signals,
        label: &'static str,
        action: KeyAction,
    ) -> Handle<'a, Self> {
        Self {
            s,
            label,
            action,
            pressed: false,
            hover: false,
        }
        .build(cx, |_| {})
        .class("key")
        .cursor(CursorIcon::Hand)
        .bind(s.mute, |mut h| h.needs_redraw())
        .bind(s.solo, |mut h| h.needs_redraw())
    }

    fn lit(&self) -> bool {
        match self.action {
            KeyAction::Mute(i) => self.s.arrangement.with_untracked(|a| a.lanes.get(i).is_some_and(|l| self.s.mute.with_untracked(|m| m.contains(l.id)))),
            KeyAction::Solo(i) => self.s.arrangement.with_untracked(|a| a.lanes.get(i).is_some_and(|l| self.s.solo.with_untracked(|m| m.contains(l.id)))),
        }
    }
}

impl View for Key {
    fn element(&self) -> Option<&'static str> {
        Some("key")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                self.pressed = true;
                cx.capture();
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.pressed => {
                self.pressed = false;
                cx.release();
                if mouse_inside(cx) {
                    cx.emit(self.action.event());
                }
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseEnter => {
                self.hover = true;
                cx.needs_redraw();
            }
            WindowEvent::MouseLeave => {
                self.hover = false;
                cx.needs_redraw();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Chrome);
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        // The keys repaint whenever their row does (every frame while the
        // meters move): each look is rendered once and blitted (polish pass).
        let key = (self.label, self.lit(), self.hover, self.pressed, r.width() as i32, r.height() as i32, (s * 100.0).round() as u32);
        let img = KEY_IMAGES.with(|c| {
            c.borrow_mut()
                .entry(key)
                .or_insert_with(|| {
                    // A surface like the window's (GPU): the cached key looks
                    // exactly like one drawn in place.
                    let mut surface = canvas.new_surface(&vg::ImageInfo::new_n32_premul((key.4.max(1), key.5.max(1)), None), None)?;
                    let lc = surface.canvas();
                    lc.clear(vg::Color::TRANSPARENT);
                    self.draw_key(lc, vg::Rect::from_xywh(0.0, 0.0, key.4 as f32, key.5 as f32), s);
                    Some(surface.image_snapshot())
                })
                .clone()
        });
        match img {
            Some(img) => {
                canvas.draw_image(&img, (r.left, r.top), None);
            }
            None => self.draw_key(canvas, r, s),
        }
    }
}

/// A key look: (label, lit, hover, pressed, w, h, scale×100).
type KeyLookKey = (&'static str, bool, bool, bool, i32, i32, u32);

thread_local! {
    /// Rendered key looks: (label, lit, hover, pressed, w, h, scale×100).
    static KEY_IMAGES: RefCell<std::collections::HashMap<KeyLookKey, Option<vg::Image>>> = RefCell::new(std::collections::HashMap::new());
}

impl Key {
    fn draw_key(&self, canvas: &Canvas, r: vg::Rect, s: f32) {
        let lit = self.lit();
        let lift = if self.hover && !self.pressed { 0.05 } else { 0.0 };
        // The key material (VISUAL-SPEC.md §1): unchanged when lit; only
        // the glyph turns lime.
        gfx::key_material(canvas, r, RADIUS_KEY * s, s, gfx::KeyLook { lift, pressed: self.pressed });

        // Glyph (Inter 700 12), nudged down 1 px while pressed.
        let px = if self.label.chars().count() == 1 { KEY_LETTER_PX } else { KEY_WORD_PX };
        let f = gfx::font(Face::Bold, px * s);
        let w = gfx::text_width(&f, self.label);
        let x = (r.left + (r.width() - w) * 0.5).round();
        let press_dy = if self.pressed { s } else { 0.0 };
        let base = gfx::baseline_for_center(&f, r.center_y()).round() + press_dy;
        if lit {
            // text-shadow: 0 0 6px lime .85, 0 0 2px lime .9.
            canvas.draw_str(self.label, (x, base), &f, &super::topbar::glow(ACCENT.with_alpha(0.85), 6.0 * s));
            canvas.draw_str(self.label, (x, base), &f, &super::topbar::glow(ACCENT.with_alpha(0.9), 2.0 * s));
            gfx::draw_text(canvas, self.label, x, base, &f, ACCENT);
        } else {
            let ink = if self.hover { TEXT_MID.lighten(0.2) } else { TEXT_MID };
            gfx::draw_text(canvas, self.label, x, base, &f, ink);
        }
    }
}

/// A menu panel: flat interior, flat 1 px stroke (prototype values).
fn draw_box(canvas: &Canvas, rr: &vg::RRect, s: f32) {
    canvas.draw_rrect(*rr, &gfx::fill(BG_2));
    gfx::ring(canvas, rr, gfx::hairline(s), &gfx::fill(STROKE));
}

/// m:ss.cc: minutes, seconds and hundredths (a full stop before the
/// hundredths, as audio editors write it).
pub fn clock_string(secs: f64) -> String {
    let cs = (secs.max(0.0) * 100.0).floor() as u64;
    format!("{}:{:02}.{:02}", cs / 6000, (cs / 100) % 60, cs % 100)
}

// ───────────────────────────── Spectrum well ─────────────────────────────

/// The spectrum well (VISUAL-SPEC.md §2.2): 24 square bars, 4 px wide on an
/// 8 px pitch, 12 px side padding, 8 px bottom padding. A narrower well
/// shows fewer bars (`barfit`).
use super::barfit::{SPECTRUM_BARS, SPECTRUM_BAR_W, SPECTRUM_PAD_X, STEP as SPECTRUM_PITCH};
const SPECTRUM_PAD_BOTTOM: f32 = 8.0;
/// The peak mark: 2 px, 4 px above its bar.
const PEAK_H: f32 = 2.0;
const PEAK_GAP: f32 = 4.0;
/// Attack / release time constants (s) and peak hold / fall.
const SPEC_ATTACK: f32 = 0.02;
const SPEC_RELEASE: f32 = 0.16;
const PEAK_HOLD: f32 = 0.6;
const PEAK_FALL_PER_SEC: f32 = 0.5;
/// Bar gradient, foot → 60% → top (the mockup's `0deg` gradient), and the
/// peak mark (`#C8C8C8` at 55%).
const BAR_FOOT: Rgba = Rgba::hex(0x4A4A4A);
const BAR_MID: Rgba = Rgba::hex(0x9A9A9A);
const BAR_TOP: Rgba = Rgba::hex(0xD6D6D6);
const PEAK_INK: Rgba = Rgba::hex(0xC8C8C8);
const PEAK_ALPHA: f32 = 0.55;
/// LED segments: 2 px lit, 2 px gap.
const LED_H: f32 = 2.0;
const LED_PITCH: f32 = 4.0;

/// How the spectrum draws (its right-click menu; settings.json).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpectrumStyle {
    Bars,
    Leds,
    Line,
    Dots,
}

impl SpectrumStyle {
    pub const ALL: [SpectrumStyle; 4] = [SpectrumStyle::Bars, SpectrumStyle::Leds, SpectrumStyle::Line, SpectrumStyle::Dots];

    pub fn key(self) -> &'static str {
        match self {
            SpectrumStyle::Bars => "bars",
            SpectrumStyle::Leds => "leds",
            SpectrumStyle::Line => "line",
            SpectrumStyle::Dots => "dots",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SpectrumStyle::Bars => "Bars",
            SpectrumStyle::Leds => "LED Segments",
            SpectrumStyle::Line => "Line",
            SpectrumStyle::Dots => "Peak Dots",
        }
    }

    /// Unknown keys fall back to Bars (settings.json never fails).
    pub fn from_key(k: &str) -> Self {
        Self::ALL.into_iter().find(|s| s.key() == k).unwrap_or(SpectrumStyle::Bars)
    }
}

/// Where each channel sits in the spectrum: (centre bar, spread in bars,
/// gain). Low channels left, noise spread wide on the right. The bars are
/// the whole mix: the channels sum into one neutral display.
const CHANNEL_BANDS: [(f32, f32, f32); 8] = [
    (10.0, 3.0, 0.85), // Pulse 1
    (12.0, 3.0, 0.8),  // Pulse 2
    (3.0, 2.5, 1.0),   // Triangle
    (19.0, 5.0, 0.75), // Noise
    (6.0, 4.0, 0.7),   // DPCM
    (14.0, 3.0, 0.75), // VRC6 Pulse 1
    (16.0, 3.0, 0.7),  // VRC6 Pulse 2
    (7.0, 3.5, 0.9),   // VRC6 Saw
];

#[derive(Default)]
struct SpectrumState {
    bars: [f32; SPECTRUM_BARS],
    peaks: [f32; SPECTRUM_BARS],
    hold: [f32; SPECTRUM_BARS],
    /// Shimmer phase, advanced by time so the bars breathe while held notes ring.
    phase: f32,
}

/// The spectrum well: the mix's levels spread into frequency bands, with
/// peak marks. Right-click for its styles.
pub struct SpectrumBox {
    s: Signals,
    st: RefCell<SpectrumState>,
    last_draw: Cell<Option<Instant>>,
    animating: std::rc::Rc<Cell<bool>>,
}

impl SpectrumBox {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        let animating = std::rc::Rc::new(Cell::new(false));
        let style = RefCell::new(s.settings.with_untracked(|st| st.spectrum_style.clone()));
        Self {
            s,
            st: RefCell::new(SpectrumState::default()),
            last_draw: Cell::new(None),
            animating: animating.clone(),
        }
        .build(cx, |_| {})
        .class("spectrum")
        .id("spectrum")
        .bind(s.meters, |mut h| h.needs_redraw())
        .bind(s.settings, move |mut h| {
            let now = s.settings.with_untracked(|st| st.spectrum_style.clone());
            if *style.borrow() != now {
                *style.borrow_mut() = now;
                h.needs_redraw();
            }
        })
        .bind(s.frame, move |mut h| {
            if animating.get() {
                h.needs_redraw();
            }
        })
    }

    fn step(&self, dt: f32) -> bool {
        // Stopped: let everything fall (the engine can report a held DC
        // level on a silent channel).
        let playing = self.s.transport.with_untracked(|t| t.playing);
        // Each band follows the tracks of its channel type (a studio Pulse
        // track lights the pulse band).
        let level = if playing {
            let mut l = [0.0f32; 8];
            self.s.arrangement.with_untracked(|a| {
                self.s.meters.with_untracked(|m| {
                    for (i, t) in a.lanes.iter().enumerate() {
                        let c = t.layout_chan().0;
                        l[c] = l[c].max(m.level_of(i));
                    }
                })
            });
            l
        } else {
            [0.0; 8]
        };
        let mut st = self.st.borrow_mut();
        st.phase = (st.phase + dt * 7.0) % 1000.0;
        let phase = st.phase;
        let mut moving = false;
        for k in 0..SPECTRUM_BARS {
            let kf = k as f32;
            let mut e = 0.0;
            for (c, (centre, spread, gain)) in CHANNEL_BANDS.iter().enumerate() {
                let d = (kf - centre) / spread;
                e += level[c] * gain * (-d * d).exp();
            }
            // A little per-bar movement so sustained notes don't look frozen.
            let shimmer = 0.88 + 0.12 * (phase * (1.0 + 0.37 * kf) + kf * 2.1).sin();
            let target = (e * shimmer).clamp(0.0, 1.0);
            let tau = if target > st.bars[k] { SPEC_ATTACK } else { SPEC_RELEASE };
            st.bars[k] = gfx::approach(st.bars[k], target, dt, tau);
            if st.bars[k] < 0.002 && target == 0.0 {
                st.bars[k] = 0.0;
            }
            if st.bars[k] >= st.peaks[k] {
                st.peaks[k] = st.bars[k];
                st.hold[k] = PEAK_HOLD;
            } else if st.hold[k] > 0.0 {
                st.hold[k] -= dt;
            } else {
                st.peaks[k] = (st.peaks[k] - PEAK_FALL_PER_SEC * dt).max(st.bars[k]);
            }
            moving |= st.bars[k] > 0.0 || st.peaks[k] > 0.0;
        }
        moving
    }
}

impl View for SpectrumBox {
    fn element(&self) -> Option<&'static str> {
        Some("spectrum-box")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| {
            if let WindowEvent::MouseDown(MouseButton::Right) = we {
                let s = cx.scale_factor();
                cx.emit(AppEvent::ContextMenu(crate::edit::MenuSite::Spectrum, cx.mouse().cursor_x / s, cx.mouse().cursor_y / s));
                meta.consume();
            }
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Spectrum);
        let b = cx.bounds();
        let s = cx.scale_factor();
        let r = gfx::snap(b.into());
        let dt = gfx::frame_dt(&self.last_draw);
        self.animating.set(self.step(dt));
        gfx::well_cached(canvas, r, RADIUS_KEY_BIG * s, s);
        let well = gfx::well_image(r, RADIUS_KEY_BIG * s, s);
        let style = SpectrumStyle::from_key(&self.s.settings.with_untracked(|st| st.spectrum_style.clone()));

        let st = self.st.borrow();
        draw_spectrum_on(canvas, r, s, style, &st.bars, &st.peaks, well.as_ref());
    }
}

/// The spectrum without the well's image (the tests draw it on a plain
/// background): [`draw_spectrum_on`] with the peak marks as one region.
#[cfg(test)]
pub(crate) fn draw_spectrum(canvas: &Canvas, r: vg::Rect, s: f32, style: SpectrumStyle, bars: &[f32; SPECTRUM_BARS], peaks: &[f32; SPECTRUM_BARS]) {
    draw_spectrum_on(canvas, r, s, style, bars, peaks, None);
}

/// The spectrum's bars, peak marks or line inside the well `r` (device px),
/// over the well's image `well` drawn at `r`'s top left (gfx::well_image).
///
/// PF1 and PF2 (Run 20): the wide well (row 2, SN1) has ~144 bars, and
/// drawing each bar and each peak mark on its own (a gradient made per bar)
/// cost the Windows gate +1.9 M UI cycles a frame; Skia's GPU backend spends
/// about 1 µs per filled rect in any form. Now the bars, and the peak marks
/// when `well` is given, are copied from a sheet in one atlas draw each
/// ([`BarSheet`]); the LEDs, the dots and the marks without `well` are one
/// region each. Every rect is on whole device pixels and none overlap, so the
/// pixels are the same (spectrum_draw_tests.rs and spectrum_sheet_tests.rs
/// compare them with the old way).
pub(crate) fn draw_spectrum_on(canvas: &Canvas, r: vg::Rect, s: f32, style: SpectrumStyle, bars: &[f32; SPECTRUM_BARS], peaks: &[f32; SPECTRUM_BARS], well: Option<&vg::Image>) {
    let hl = gfx::hairline(s);
    let foot = (r.bottom - hl - SPECTRUM_PAD_BOTTOM * s).round();
    // The tallest bar leaves room for its peak mark under the top border.
    let full = foot - (r.top + hl) - (PEAK_H + PEAK_GAP) * s;
    let w = (SPECTRUM_BAR_W * s).round();
    let x_of = |k: usize| (r.left + hl + (SPECTRUM_PAD_X + k as f32 * SPECTRUM_PITCH) * s).round();
    let bar_paint = |top: f32| gfx::shaded(gfx::linear((0.0, foot), (0.0, top), &[BAR_FOOT, BAR_MID, BAR_TOP], Some(&[0.0, 0.6, 1.0])));
    // A narrow well shows fewer bars, each the tallest of its bands; a
    // wide one (row 2, SN1) more, the bands drawn as a curve.
    let n_bars = super::barfit::bars(r.width() / s + 0.5);
    let tallest = |v: &[f32; SPECTRUM_BARS], k: usize| super::barfit::level(v, k, n_bars);
    let height = |k: usize| (tallest(bars, k) * full).round();
    let peak_h = (PEAK_H * s).round();
    let sheet = if style == SpectrumStyle::Line { None } else { BarSheet::get(canvas, foot, full.round(), w, &bar_paint, well.map(|i| (i, peak_h))) };
    match style {
        SpectrumStyle::Bars => {
            // (height, bar) for the bars that show, by height: one region and one gradient per height.
            let shown: Vec<(f32, f32)> = (0..n_bars).map(|k| (x_of(k), height(k))).filter(|(_, h)| *h >= 1.0).collect();
            if let Some(sheet) = &sheet {
                sheet.draw_bars(canvas, &shown);
            } else {
                let mut by_h = shown;
                by_h.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
                for run in by_h.chunk_by(|a, b| a.1 == b.1) {
                    let h = run[0].1;
                    let rects: Vec<vg::Rect> = run.iter().map(|&(x, _)| vg::Rect::from_ltrb(x, foot - h, x + w, foot)).collect();
                    fill_rects(canvas, &rects, bar_paint(foot - h));
                }
            }
        }
        SpectrumStyle::Leds => {
            // Segments share one gradient over the full height, so
            // taller columns reach the brighter LEDs.
            let mut rects = Vec::new();
            for k in 0..n_bars {
                let n = (height(k) / (LED_PITCH * s)).floor() as i32;
                for i in 0..n {
                    let y = foot - (i as f32 + 1.0) * LED_PITCH * s + (LED_PITCH - LED_H) * s;
                    rects.push(vg::Rect::from_xywh(x_of(k), y.round(), w, (LED_H * s).round()));
                }
            }
            fill_rects(canvas, &rects, bar_paint(foot - full));
        }
        SpectrumStyle::Line => {
            if bars.iter().any(|b| *b > 0.0) {
                let mut line = vg::PathBuilder::new();
                for k in 0..n_bars {
                    let p = (x_of(k) + w * 0.5, foot - height(k));
                    if k == 0 {
                        line.move_to(p);
                    } else {
                        line.line_to(p);
                    }
                }
                let path = line.detach();
                // A faint fill under the line, then the line.
                let mut area = vg::PathBuilder::new();
                area.add_path(&path);
                area.line_to((x_of(n_bars - 1) + w * 0.5, foot));
                area.line_to((x_of(0) + w * 0.5, foot));
                area.close();
                canvas.draw_path(&area.detach(), &gfx::fill(BAR_MID.with_alpha(0.15)));
                let mut p = gfx::stroke(BAR_TOP, 1.5 * s);
                p.set_stroke_join(vg::PaintJoin::Round);
                canvas.draw_path(&path, &p);
            }
        }
        SpectrumStyle::Dots => {
            let rects: Vec<vg::Rect> = (0..n_bars).filter(|&k| height(k) >= 1.0).map(|k| vg::Rect::from_xywh(x_of(k), foot - height(k), w, w)).collect();
            fill_rects(canvas, &rects, gfx::fill(BAR_TOP));
        }
    }
    // The peak marks (not on the line, which is its own peak), one path. A
    // mark sits above its own bar and the bars are apart, so drawing them
    // after the bars changes nothing they cover.
    if style != SpectrumStyle::Line {
        let mut rects = Vec::new();
        for k in 0..n_bars {
            let peak_v = tallest(peaks, k);
            if peak_v > 0.01 {
                let top = foot - (peak_v * full).round().max(height(k)) - (PEAK_GAP + PEAK_H) * s;
                rects.push(vg::Rect::from_xywh(x_of(k), top.round(), w, peak_h));
            }
        }
        match &sheet {
            Some(sheet) if sheet.mark.is_some() => sheet.draw_marks(canvas, &rects),
            _ => fill_rects(canvas, &rects, gfx::fill(PEAK_INK.with_alpha(PEAK_ALPHA))),
        }
    }
}

/// Fills whole-device-pixel rects that don't overlap with one paint, as one
/// region. Not anti-aliased: on whole pixels that covers the same pixels, and
/// an anti-aliased region (or path) of many rects goes through Skia's path
/// rendering on the GPU. Measured on Windows (PF1 job pf1c, pf1e): about the
/// same as one anti-aliased path per height, below a draw per rect.
fn fill_rects(canvas: &Canvas, rects: &[vg::Rect], paint: vg::Paint) {
    let mut paint = paint;
    paint.set_anti_alias(false);
    let mut region = vg::Region::new();
    for r in rects {
        region.op_rect(r.round(), vg::region::RegionOp::Union);
    }
    canvas.draw_region(&region, &paint);
}

/// What a bar sheet was drawn for: (foot, tallest height, bar width, the
/// sheet's top in device px, dither on, the well image's id and the peak
/// mark's height when the marks are on it).
type BarSheetKey = (i32, i32, i32, i32, bool, Option<(u32, i32)>);

thread_local! {
    static BAR_SHEET: RefCell<Option<(BarSheetKey, vg::Image)>> = const { RefCell::new(None) };
}

/// The dither pattern's period in device px (Skia's 8x8 ordered dither, on
/// both backends, follows the device pixel).
const DITHER: i32 = 8;

/// Every bar height drawn once, and one peak mark over the well, on a sheet
/// the spectrum's bars and peak marks are copied from: one atlas draw each a
/// frame (PF2, Run 20).
///
/// PF1 measured Skia's GPU backend at about 1 µs per filled rect, whatever
/// form the rects take (paths, regions, a draw each). The sheet is drawn once
/// per foot, size and scale on a surface like the window's (`new_surface`), so
/// the gradient is computed by the same backend. For the copies to be the
/// same pixels as drawing in place:
/// - each height is drawn with the same gradient and the same local
///   coordinates as on screen; only the device moves, by whole multiples of
///   the dither period, so the dither lines up;
/// - each height's strip is the bar's width plus 7 px, and a bar at `x` takes
///   the columns from `x mod 8`, so its dither columns match;
/// - the bars are opaque and copied whole-pixel with nearest sampling;
/// - the peak marks are translucent, so the sheet's mark is the mark as it
///   lands on the well: the well image's own pixels from its middle, then
///   the mark filled over them with the same paint as on screen, an opaque
///   result copied whole-pixel. Under every mark the well is flat (the marks
///   stay inside the side padding, which is wider than the corner radius,
///   below the top border and above the bottom highlight). An opaque mark
///   copied with the paint's alpha instead comes out one level off on the
///   raster backend (PF2: 117 against 116).
///
/// Without the well's image the marks are one region, as before.
///
/// spectrum_draw_tests.rs and spectrum_sheet_tests.rs compare the pixels.
struct BarSheet {
    image: vg::Image,
    /// Where the peak mark is on the sheet, when it is.
    mark: Option<vg::Rect>,
    foot: f32,
    w: f32,
    hmax: i32,
    strip: i32,
    top: i32,
}

impl BarSheet {
    /// The sheet for this well, made if the well changed; None when no
    /// surface can be made (the caller then fills the rects itself).
    fn get(canvas: &Canvas, foot: f32, tallest: f32, w: f32, paint: &dyn Fn(f32) -> vg::Paint, well: Option<(&vg::Image, f32)>) -> Option<Self> {
        let (foot_i, hmax, wi) = (foot as i32, tallest as i32, w as i32);
        if hmax < 1 || wi < 1 {
            return None;
        }
        let top = (foot_i - hmax).div_euclid(DITHER) * DITHER;
        let strip = (wi + DITHER - 1).div_euclid(DITHER) * DITHER + DITHER;
        // The peak mark sits right of the strips, at the top.
        let mark = well.map(|(_, ph)| vg::Rect::from_xywh((strip * hmax) as f32, 0.0, w, ph));
        let (sw, sh) = (strip * hmax + mark.map_or(0, |m| m.width() as i32), (foot_i - top).max(mark.map_or(0, |m| m.height() as i32)));
        if sw > 8192 {
            return None;
        }
        let key = (foot_i, hmax, wi, top, gfx::dither_on(), well.map(|(img, ph)| (img.unique_id(), ph as i32)));
        let image = BAR_SHEET.with(|c| {
            let mut c = c.borrow_mut();
            if c.as_ref().is_none_or(|(k, _)| *k != key) {
                *c = None;
                let info = vg::ImageInfo::new_n32_premul((sw, sh), canvas.image_info().color_space());
                let mut surface = canvas.new_surface(&info, None)?;
                let lc = surface.canvas();
                lc.clear(vg::Color::TRANSPARENT);
                for h in 1..=hmax {
                    // Strip h-1 starts at device x (h-1)*strip; local x 0 lands there.
                    lc.save();
                    lc.translate((((h - 1) * strip) as f32, -(top as f32)));
                    lc.draw_rect(vg::Rect::from_ltrb(0.0, foot - h as f32, strip as f32, foot), &paint(foot - h as f32));
                    lc.restore();
                }
                if let (Some(m), Some((img, _))) = (mark, well) {
                    // The well's middle, then the mark over it.
                    let src = vg::Rect::from_xywh((img.width() / 2) as f32, ((img.height() - m.height() as i32) / 2) as f32, m.width(), m.height());
                    lc.draw_image_rect(img, Some((&src, vg::canvas::SrcRectConstraint::Strict)), m, &vg::Paint::default());
                    lc.draw_rect(m, &gfx::fill(PEAK_INK.with_alpha(PEAK_ALPHA)));
                }
                *c = Some((key, surface.image_snapshot()));
            }
            c.as_ref().map(|(_, img)| img.clone())
        })?;
        Some(Self { image, mark, foot, w, hmax, strip, top })
    }

    /// The bars `(x, height)`, whole device px, standing on the foot.
    fn draw_bars(&self, canvas: &Canvas, bars: &[(f32, f32)]) {
        let (xform, tex): (Vec<vg::RSXform>, Vec<vg::Rect>) = bars
            .iter()
            .map(|&(x, h)| {
                let h = (h as i32).clamp(1, self.hmax);
                let sx = (h - 1) * self.strip + (x as i32).rem_euclid(DITHER);
                let sy = self.foot as i32 - h - self.top;
                (vg::RSXform::new(1.0, 0.0, (x, self.foot - h as f32)), vg::Rect::from_xywh(sx as f32, sy as f32, self.w, h as f32))
            })
            .unzip();
        canvas.draw_atlas(&self.image, &xform, &tex, None, vg::BlendMode::SrcOver, vg::SamplingOptions::default(), None, None);
    }

    /// The peak marks (whole device px, the mark's size), over the well.
    fn draw_marks(&self, canvas: &Canvas, rects: &[vg::Rect]) {
        let Some(src) = self.mark else { return };
        let xform: Vec<vg::RSXform> = rects.iter().map(|r| vg::RSXform::new(1.0, 0.0, (r.left, r.top))).collect();
        canvas.draw_atlas(&self.image, &xform, &vec![src; rects.len()], None, vg::BlendMode::SrcOver, vg::SamplingOptions::default(), None, None);
    }
}

#[cfg(test)]
#[path = "spectrum_draw_tests.rs"]
mod spectrum_draw_tests;

#[cfg(test)]
#[path = "spectrum_sheet_tests.rs"]
mod spectrum_sheet_tests;

// ─────────────────────────────── Context menu ───────────────────────────────

/// Menu geometry (logical px).
const MENU_W: f32 = 240.0;
const MENU_ROW_H: f32 = 28.0;
const MENU_SEP_H: f32 = 8.0;
const MENU_PAD: f32 = 4.0;
const MENU_TEXT_X: f32 = 12.0;
const MENU_TEXT_PX: f32 = 12.0;
/// The reason line under a menu with disabled rows (F-24): two lines of text.
const MENU_REASON_H: f32 = 40.0;
const MENU_REASON_PX: f32 = 11.0;
/// Colour swatch size and the room the tick takes.
const MENU_SWATCH: f32 = 12.0;
const MENU_CHECK_W: f32 = 16.0;

/// The colour grid inside a menu (polish §3.4): 16 px cells, 4 px apart,
/// 14 to a row, 8 px in from the menu's padding.
const GRID_CELL: f32 = 16.0;
const GRID_GAP: f32 = 4.0;
const GRID_COLS: usize = crate::theme::palette::COLS;
const GRID_PAD: f32 = 8.0;

fn row_h(it: &crate::state::MenuItem) -> f32 {
    if it.grid {
        0.0
    } else if it.action == crate::state::MenuAction::Separator {
        MENU_SEP_H
    } else {
        MENU_ROW_H
    }
}

/// The grid block's size (logical px) for `n` cells.
fn grid_size(n: usize) -> (f32, f32) {
    if n == 0 {
        return (0.0, 0.0);
    }
    let rows = n.div_ceil(GRID_COLS) as f32;
    let cols = n.min(GRID_COLS) as f32;
    (2.0 * GRID_PAD + cols * GRID_CELL + (cols - 1.0) * GRID_GAP, 2.0 * GRID_PAD + rows * GRID_CELL + (rows - 1.0) * GRID_GAP)
}

/// A menu's size (logical px).
pub fn menu_size_of(items: &[crate::state::MenuItem]) -> (f32, f32) {
    let rows: f32 = items.iter().map(row_h).sum();
    let reason = if items.iter().any(|i| !i.enabled) { MENU_REASON_H } else { 0.0 };
    let (gw, gh) = grid_size(items.iter().filter(|i| i.grid).count());
    (MENU_W.max(gw + 2.0 * MENU_PAD), MENU_PAD * 2.0 + rows + gh + reason)
}

/// Where to open a menu for a click at (x, y) so it stays inside a window of
/// `win` (logical px): flipped left / up near the edges.
pub fn menu_origin_in(win: (f32, f32), x: f32, y: f32, items: &[crate::state::MenuItem]) -> (f32, f32) {
    let (w, h) = menu_size_of(items);
    let x = if x + w > win.0 - SP_1 { (x - w).max(0.0) } else { x };
    let y = if y + h > win.1 - SP_1 { (win.1 - SP_1 - h).max(0.0) } else { y };
    (x, y)
}

/// Catches clicks outside the menu and closes it.
pub struct MenuBackdrop;

impl MenuBackdrop {
    pub fn new(cx: &mut Context) -> Handle<'_, Self> {
        Self.build(cx, |_| {})
    }
}

impl View for MenuBackdrop {
    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| {
            if let WindowEvent::MouseDown(_) = we {
                cx.emit(AppEvent::CloseMenu);
                meta.consume();
            }
        });
    }
}

/// A right-click menu in the capsule style: label left, shortcut right,
/// the hovered row lit in the accent. Disabled rows are dimmed and say why
/// in the line at the bottom; a row ending in ▸ opens its submenu.
pub struct ContextMenu {
    items: Vec<crate::state::MenuItem>,
    hover: Option<usize>,
    /// This is a submenu (no submenus of its own).
    nested: bool,
    /// The keys lit the row (MN-09): only a pointer over a row takes it.
    keyed: bool,
}

/// A key for the open context menus (BA21, MN-09; FX3), sent to every menu
/// from the window; only the deepest open one (`sub`: the submenu) acts.
pub struct MenuKey {
    pub nav: MenuNav,
    pub sub: bool,
}

/// What a key does in a context menu (Tab is ↓, Shift+Tab ↑).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuNav {
    Up,
    Down,
    /// Enter: run the lit row, or open its submenu.
    Run,
    /// →: open the lit row's submenu.
    Open,
}

/// Tab and Shift+Tab in an open context menu are ↓ and ↑ (KEYBOARD_FOCUS
/// §3.9; FX3). Taken before the toolkit's own Tab handling, which would move
/// the keyboard focus to a control behind the menu (and the app's, which
/// switches the view).
pub fn menu_tab(cx: &mut Context, menu: Signal<Option<crate::state::ContextMenuSpec>>) {
    cx.add_global_listener(move |cx, event| {
        let mut take = None;
        event.map(|we: &WindowEvent, _| {
            if let WindowEvent::KeyDown(Code::Tab, _) | WindowEvent::KeyUp(Code::Tab, _) = we {
                let mods = cx.modifiers();
                let sub = menu.with_untracked(|m| m.as_ref().map(|m| m.sub.is_some()));
                if let (Some(sub), false, false) = (sub, crate::input::command(mods), mods.alt()) {
                    let down = matches!(we, WindowEvent::KeyDown(..));
                    take = Some(down.then(|| MenuKey { nav: if mods.shift() { MenuNav::Up } else { MenuNav::Down }, sub }));
                }
            }
        });
        if let Some(key) = take {
            // Taken, not consumed: a global listener's consume doesn't stop
            // the toolkit's own handling (as `hover.rs`).
            event.take(|_: WindowEvent, _| {});
            if let Some(k) = key {
                cx.emit_custom(Event::new(k).target(Entity::root()).propagate(Propagation::Subtree));
            }
        }
    });
}

/// The pointer really moved (not the toolkit's re-sent position).
fn pointer_moved(cx: &EventContext) -> bool {
    let m = cx.mouse();
    m.cursor_x != m.previous_cursor_x || m.cursor_y != m.previous_cursor_y
}

/// The next row ↑/↓ lights from `from`: enabled rows only (no separators,
/// grid cells or dimmed rows), wrapping round as menus do.
fn next_row(items: &[crate::state::MenuItem], from: Option<usize>, dir: i8) -> Option<usize> {
    let ok = |i: usize| {
        let it = &items[i];
        it.enabled && !it.grid && it.action != crate::state::MenuAction::Separator
    };
    let n = items.len();
    let mut i = from.filter(|i| *i < n);
    for _ in 0..n {
        i = Some(match (i, dir < 0) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        });
        if i.is_some_and(ok) {
            return i;
        }
    }
    None
}

impl ContextMenu {
    pub fn new(cx: &mut Context, m: crate::state::ContextMenuSpec, nested: bool) -> Handle<'_, Self> {
        let (w, h) = menu_size_of(&m.items);
        let (x, y) = (m.x, m.y);
        Self { items: m.items, hover: None, nested, keyed: false }
            .build(cx, |_| {})
            .position_type(PositionType::Absolute)
            .left(Pixels(x))
            .top(Pixels(y))
            .width(Pixels(w))
            .height(Pixels(h))
    }

    /// A submenu (tests).
    #[cfg(test)]
    pub(crate) fn nested(&self) -> bool {
        self.nested
    }

    /// The lit row's label (tests).
    #[cfg(test)]
    pub(crate) fn hot_label(&self) -> Option<String> {
        self.hover.map(|i| self.items[i].label.clone())
    }

    /// The row (or grid cell) under the mouse and its top (logical px from
    /// the menu's top).
    fn row_at(&self, cx: &EventContext) -> Option<(usize, f32)> {
        if !mouse_inside(cx) {
            return None;
        }
        let (x, y) = local_mouse(cx);
        let mut top = MENU_PAD;
        for (i, it) in self.items.iter().enumerate() {
            if it.grid {
                continue;
            }
            let h = row_h(it);
            if y >= top && y < top + h {
                return (it.action != crate::state::MenuAction::Separator).then_some((i, top));
            }
            top += h;
        }
        // The grid below the rows.
        self.items.iter().enumerate().filter(|(_, it)| it.grid).enumerate().find_map(|(k, (i, _))| {
            let c = Self::cell(k, top);
            (x >= c.0 && x < c.0 + GRID_CELL && y >= c.1 && y < c.1 + GRID_CELL).then_some((i, c.1))
        })
    }

    /// Cell `k`'s top-left (logical px from the menu's top-left), the grid
    /// starting at `top`.
    fn cell(k: usize, top: f32) -> (f32, f32) {
        let (col, row) = ((k % GRID_COLS) as f32, (k / GRID_COLS) as f32);
        (MENU_PAD + GRID_PAD + col * (GRID_CELL + GRID_GAP), top + GRID_PAD + row * (GRID_CELL + GRID_GAP))
    }
}

impl View for ContextMenu {
    fn element(&self) -> Option<&'static str> {
        Some("context-menu")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        use crate::state::MenuAction;
        event.map(|k: &MenuKey, _| {
            if k.sub != self.nested {
                return;
            }
            let dir = match k.nav {
                MenuNav::Up => -1,
                MenuNav::Down => 1,
                MenuNav::Run | MenuNav::Open => 0,
            };
            if dir != 0 {
                self.keyed = true;
                self.hover = next_row(&self.items, self.hover, dir);
                cx.needs_redraw();
                return;
            }
            let Some(i) = self.hover else { return };
            let it = &self.items[i];
            match it.action {
                MenuAction::Sub(sub) if !self.nested && it.enabled => {
                    let top = MENU_PAD + self.items[..i].iter().map(row_h).sum::<f32>();
                    let b = cx.bounds();
                    let s = cx.scale_factor();
                    cx.emit(AppEvent::OpenSub(sub, b.right() / s - MENU_PAD, b.y / s + top - MENU_PAD));
                }
                MenuAction::Sub(_) => {}
                a if it.enabled && k.nav == MenuNav::Run => cx.emit(AppEvent::Menu(a)),
                _ => {}
            }
        });
        event.map(|we, meta| match we {
            // The toolkit re-sends the pointer's position after every relayout
            // (MN-09, FX3): only a pointer that moved takes the highlight, so
            // the arrows' highlight stays while the mouse rests.
            WindowEvent::MouseMove(_, _) if !pointer_moved(cx) => {}
            // A highlight the keys put there stays until the pointer is over
            // a row (as desktop menus): a nudge in the padding, over a
            // separator or off the menu leaves it.
            WindowEvent::MouseMove(_, _) if self.keyed && self.row_at(cx).is_none() => {}
            WindowEvent::MouseMove(_, _) => {
                self.keyed = false;
                let r = self.row_at(cx);
                if r.map(|r| r.0) != self.hover {
                    let was_grid = self.hover.is_some_and(|h| self.items[h].grid);
                    self.hover = r.map(|r| r.0);
                    cx.needs_redraw();
                    // A colour cell previews its colour on the selection.
                    match self.hover.filter(|h| self.items[*h].grid) {
                        Some(h) => cx.emit(AppEvent::ColourPreview(Some(self.items[h].action))),
                        None if was_grid => cx.emit(AppEvent::ColourPreview(None)),
                        None => {}
                    }
                    // Hovering a submenu row opens it beside the row.
                    if let (Some((i, top)), false) = (r, self.nested) {
                        if let MenuAction::Sub(sub) = self.items[i].action {
                            let b = cx.bounds();
                            let s = cx.scale_factor();
                            cx.emit(AppEvent::OpenSub(sub, b.right() / s - MENU_PAD, b.y / s + top - MENU_PAD));
                        }
                    }
                }
            }
            WindowEvent::MouseLeave if self.keyed => {}
            WindowEvent::MouseLeave => {
                if self.hover.is_some_and(|h| self.items[h].grid) {
                    cx.emit(AppEvent::ColourPreview(None));
                }
                self.hover = None;
                cx.needs_redraw();
            }
            WindowEvent::MouseDown(_) => meta.consume(),
            WindowEvent::MouseUp(MouseButton::Left) => {
                if let Some((i, _)) = self.row_at(cx) {
                    let it = &self.items[i];
                    if it.enabled && !matches!(it.action, MenuAction::Sub(_)) {
                        cx.emit(AppEvent::Menu(it.action));
                    }
                }
                meta.consume();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let r = gfx::snap(b.into());
        let rr = gfx::rrect(r, RADIUS_BOX * s);
        gfx::drop_shadow(canvas, &rr, 0.0, 6.0 * s, 16.0 * s, 0.0, Rgba::black(0.6));
        draw_box(canvas, &rr, s);
        gfx::top_sheen(canvas, &rr, gfx::hairline(s), STROKE, KEY_SHEEN.with_alpha(0.6));
        let f = gfx::font(Face::Medium, MENU_TEXT_PX * s);
        let mut top = MENU_PAD;
        for (i, item) in self.items.iter().enumerate() {
            if item.grid {
                continue;
            }
            let h = row_h(item);
            let row = vg::Rect::from_xywh(r.left + MENU_PAD * s, r.top + top * s, r.width() - 2.0 * MENU_PAD * s, h * s);
            top += h;
            if item.action == crate::state::MenuAction::Separator {
                let y = row.center_y().round();
                canvas.draw_rect(vg::Rect::from_xywh(row.left + 8.0 * s, y, row.width() - 16.0 * s, gfx::hairline(s)), &gfx::fill(LINE));
                continue;
            }
            let hot = self.hover == Some(i) && item.enabled;
            if hot {
                canvas.draw_rrect(gfx::rrect(row, RADIUS_KEY * s), &gfx::vgrad(row, NEUTRAL_HI.lighten(0.05), NEUTRAL_HI.darken(0.15)));
            }
            let base = gfx::baseline_for_center(&f, row.center_y()).round();
            let ink = if hot {
                Rgba::hex(0x0A0A0A)
            } else if item.enabled {
                TEXT_HI
            } else {
                TEXT_LO
            };
            let mut x = row.left + MENU_TEXT_X * s;
            if item.checked {
                gfx::draw_text(canvas, "\u{2713}", x.round(), base, &f, ink);
            }
            if self.items.iter().any(|i| i.checked) {
                x += MENU_CHECK_W * s;
            }
            if let Some(c) = item.swatch {
                let sw = vg::Rect::from_xywh(x, row.center_y() - MENU_SWATCH * 0.5 * s, MENU_SWATCH * s, MENU_SWATCH * s);
                let srr = gfx::rrect(gfx::snap(sw), 3.0 * s);
                let (st, sb) = crate::theme::palette::swatch(c);
                canvas.draw_rrect(srr, &gfx::vgrad(sw, st, sb));
                gfx::ring(canvas, &srr, gfx::hairline(s), &gfx::fill(Rgba::black(0.4)));
                x += (MENU_SWATCH + 8.0) * s;
            }
            gfx::draw_text(canvas, &item.label, x.round(), base, &f, ink);
            let ink = if hot { Rgba::hex(0x0A0A0A).with_alpha(0.6) } else { TEXT_LO };
            if matches!(item.action, crate::state::MenuAction::Sub(_)) {
                // A small right-pointing triangle: the submenu opens on hover.
                let (tx, ty) = (row.right - MENU_TEXT_X * s - 3.0 * s, row.center_y());
                let mut pb = vg::PathBuilder::new();
                pb.move_to((tx - 3.0 * s, ty - 4.0 * s));
                pb.line_to((tx + 3.0 * s, ty));
                pb.line_to((tx - 3.0 * s, ty + 4.0 * s));
                pb.close();
                canvas.draw_path(&pb.detach(), &gfx::fill(ink));
            } else {
                let sw = gfx::text_width(&f, &item.shortcut);
                gfx::draw_text(canvas, &item.shortcut, (row.right - MENU_TEXT_X * s - sw).round(), base, &f, ink);
            }
        }
        // The colour grid: swatches in the menu's swatch material; the
        // current colour has a neutral 2 px ring, the hovered one a hairline.
        let grid: Vec<(usize, &crate::state::MenuItem)> = self.items.iter().enumerate().filter(|(_, it)| it.grid).collect();
        if !grid.is_empty() {
            if top > MENU_PAD {
                canvas.draw_rect(vg::Rect::from_xywh(r.left + (MENU_PAD + 8.0) * s, (r.top + top * s).round(), r.width() - 2.0 * (MENU_PAD + 8.0) * s, gfx::hairline(s)), &gfx::fill(LINE));
            }
            for (k, (i, it)) in grid.iter().enumerate() {
                let (gx, gy) = Self::cell(k, top);
                let cell = gfx::snap(vg::Rect::from_xywh(r.left + gx * s, r.top + gy * s, GRID_CELL * s, GRID_CELL * s));
                let c = it.swatch.unwrap_or(STROKE);
                let crr = gfx::rrect(cell, 3.0 * s);
                let (st, sb) = crate::theme::palette::swatch(c);
                canvas.draw_rrect(crr, &gfx::vgrad(cell, st, sb));
                gfx::ring(canvas, &crr, gfx::hairline(s), &gfx::fill(Rgba::black(0.4)));
                if it.checked || self.hover == Some(*i) {
                    let hl = gfx::hairline(s);
                    let w = if it.checked { 2.0 * hl } else { hl };
                    let outer = gfx::rrect(cell.with_outset((w + hl, w + hl)), 4.0 * s);
                    gfx::ring(canvas, &outer, w, &gfx::fill(if it.checked { NEUTRAL_HI } else { TEXT_MID }));
                }
            }
            top += grid_size(grid.len()).1;
        }

        // The reason a hovered row is disabled (F-24).
        if self.items.iter().any(|i| !i.enabled) {
            let area = vg::Rect::from_ltrb(r.left + MENU_PAD * s, r.top + top * s, r.right - MENU_PAD * s, r.bottom - MENU_PAD * s);
            canvas.draw_rect(vg::Rect::from_xywh(area.left + 8.0 * s, area.top.round(), area.width() - 16.0 * s, gfx::hairline(s)), &gfx::fill(LINE));
            let text = match self.hover.map(|h| &self.items[h]) {
                Some(it) if !it.enabled => it.reason.as_str(),
                _ => "Dimmed items say why on hover.",
            };
            let fr = gfx::font(Face::Medium, MENU_REASON_PX * s);
            gfx::draw_text_wrapped(canvas, text, area.left + MENU_TEXT_X * s, area.top + 6.0 * s, area.width() - 2.0 * MENU_TEXT_X * s, &fr, TEXT_MID, 2);
        }
    }
}

// ─────────────────────────────── Split handle ───────────────────────────────

/// Height of the handle band (logical px) and its grip.
pub const SPLIT_HANDLE_H: f32 = 8.0;
const GRIP_W: f32 = 32.0;
const GRIP_H: f32 = 4.0;
/// The piano roll never gets shorter than this while dragging (logical px).
const PIANO_MIN_H: f32 = 240.0;

/// The draggable band between the arrangement and the piano roll, as in
/// It sets how much of the arrangement is visible (in 4 px steps).
/// Lanes keep their height; when they don't all fit they scroll vertically.
/// Double-click restores the default split.
pub struct SplitHandle {
    s: Signals,
    /// Drag in progress: (window y at press, viewport height at press).
    drag: Option<(f32, f32)>,
    hover: bool,
}

impl SplitHandle {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        Self {
            s,
            drag: None,
            hover: false,
        }
        .build(cx, |_| {})
        .class("split-handle")
        .height(Pixels(SPLIT_HANDLE_H))
        .width(Stretch(1.0))
        .cursor(CursorIcon::NsResize)
    }

    /// The tallest lane viewport that still leaves the piano roll its
    /// minimum height (never taller than all 8 lanes).
    fn max_pane_h(&self, cx: &EventContext) -> f32 {
        let s = cx.scale_factor();
        let win_h = cx.cache.get_bounds(Entity::root()).h / s;
        let room = win_h - TOPBAR_HEIGHT - RULER_HEIGHT - SPLIT_HANDLE_H - PIANO_MIN_H - crate::chrome_bands(&self.s);
        let room = (room / SP_1).floor() * SP_1;
        let content = self.s.arrangement.with_untracked(|a| a.lanes_height());
        room.clamp(crate::state::PIANO_PANE_MIN, content.max(crate::state::PIANO_PANE_MIN))
    }
}

impl View for SplitHandle {
    fn element(&self) -> Option<&'static str> {
        Some("split-handle")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                // Window y: the handle itself moves while it's dragged.
                let y = cx.mouse().cursor_y / cx.scale_factor();
                self.drag = Some((y, self.s.piano_pane_h.get_untracked()));
                cx.capture();
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) => {
                if let Some((y0, h0)) = self.drag {
                    let y = cx.mouse().cursor_y / cx.scale_factor();
                    let h = ((h0 + y - y0) / SP_1).round() * SP_1;
                    let h = h.clamp(crate::state::PIANO_PANE_MIN, self.max_pane_h(cx));
                    if h != self.s.piano_pane_h.get_untracked() {
                        cx.emit(AppEvent::SetPianoPaneHeight(h));
                    }
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.drag.is_some() => {
                self.drag = None;
                cx.release();
                cx.needs_redraw();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                let h = crate::state::PIANO_PANE_DEFAULT.min(self.max_pane_h(cx));
                cx.emit(AppEvent::SetPianoPaneHeight(h));
                meta.consume();
            }
            WindowEvent::MouseEnter => {
                self.hover = true;
                cx.needs_redraw();
            }
            WindowEvent::MouseLeave => {
                self.hover = false;
                cx.needs_redraw();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let r = gfx::snap(b.into());
        let hl = gfx::hairline(s);
        // The band: the panel gradient under a hairline.
        canvas.draw_rect(r, &gfx::vgrad(r, BAND_TOP, BAND_BOTTOM));
        canvas.draw_rect(vg::Rect::from_xywh(r.left, r.top, r.width(), hl), &gfx::fill(LINE));
        // Grip: a small sunk groove that lights up when used.
        let g = gfx::snap(vg::Rect::from_xywh(
            r.center_x() - GRIP_W * 0.5 * s,
            r.center_y() - GRIP_H * 0.5 * s,
            GRIP_W * s,
            GRIP_H * s,
        ));
        let grr = gfx::rrect(g, g.height() * 0.5);
        let active = self.drag.is_some();
        if active || self.hover {
            let c = if active { NEUTRAL_HI } else { TEXT_MID };
            if active {
                canvas.draw_rrect(grr, &glow_paint(NEUTRAL_HI.with_alpha(0.5), 3.0 * s));
            }
            canvas.draw_rrect(grr, &gfx::vgrad(g, c.lighten(0.1), c.darken(0.2)));
        } else {
            canvas.draw_rrect(grr, &gfx::fill(BG_INSET));
            gfx::ring_vgrad(canvas, &grr, hl, Rgba::black(0.6), KEY_STROKE);
        }
    }
}

// ─────────────────────────────── Track rows ───────────────────────────────
//
// Polish 2 (E1): VISUAL-SPEC.md §4. Positions are logical px from the row's
// top-left; the header layout (views/header_layout.rs) places the parts for
// the header's width, side and strip position. The number, name block and
// column A keep a 72 px band at the top of a taller row; only the fader
// stretches (`row::fader_len`).

use super::header_layout::{row, HeaderLayout, COL_A_W, COL_B_W, NUMBER_W_2, NUMBER_W_PER_DIGIT, STRIP_W};

/// The channel number: Inter 800 italic 40, centred in its 28 px column on
/// a 40 px line box from y 16; tracking −.02em.
const NUMBER_PX: f32 = 40.0;
const NUMBER_TOP: f32 = 16.0;
const NUMBER_TRACKING: f32 = -0.02;
/// Name: Inter 600 14, its line box (normal line height) from y 13.5: its
/// capitals' middle on the M / S keys' (y 22; AL1, d-2026-12-09-1).
const NAME_PX: f32 = 14.0;
const NAME_TOP: f32 = row::KEYS_Y + KEY_SIZE * 0.5 - NAME_INK_MID;
/// From the name's line-box top to the middle of its capitals (BA16).
const NAME_INK_MID: f32 = 8.5;

/// The compact row's number (BA17, the owner: "the size of the row"):
/// Inter 800 italic, as the full row's, its capitals filling the row's
/// height less 4 px above and below, centred in the row and in the number
/// column (it never widens the column, so the names don't move: where the
/// column is the limit it is as wide as the column) and never bigger than
/// the full row's 40 px. #808080 (5.0:1 on the row), the same ink as the
/// full row's number (AR-93: the full row's was near-black #222222, so in a
/// view of mixed heights its number read as dimmed, as if it meant a state).
const SMALL_NUMBER_INK: Rgba = NUMBER_INK;
const SMALL_NUMBER_MARGIN: f32 = 4.0;

/// The compact number's font size (logical px) for a row `h` tall: `cap_em`
/// is the face's cap height per px of size, `widest_em` the widest number
/// the column holds per px of size, `num_w` the column.
pub fn compact_number_px(h: f32, cap_em: f32, widest_em: f32, num_w: f32) -> f32 {
    let by_h = (h - 2.0 * SMALL_NUMBER_MARGIN) / cap_em;
    let by_w = num_w / widest_em;
    by_h.min(by_w).min(NUMBER_PX)
}

/// (cap height, widest number of `digits` digits) per px of size, with the
/// number's tracking: measured once per digit count.
fn number_ems(digits: usize) -> (f32, f32) {
    thread_local! {
        static EMS: RefCell<Vec<(usize, (f32, f32))>> = const { RefCell::new(Vec::new()) };
    }
    EMS.with(|c| {
        if let Some(&(_, e)) = c.borrow().iter().find(|(d, _)| *d == digits) {
            return e;
        }
        let f = gfx::font(Face::HeavyItalic, 100.0);
        let (_, m) = f.metrics();
        let cap = if m.cap_height > 0.0 { m.cap_height } else { 72.7 };
        let tr = NUMBER_TRACKING * 100.0;
        let digit = (0..10).map(|d| gfx::tracked_width(&d.to_string(), &f, tr)).fold(0.0, f32::max);
        let e = (cap / 100.0, digit * digits as f32 / 100.0);
        c.borrow_mut().push((digits, e));
        e
    })
}

/// The name's line-box top in a row `h` px tall: 14.5 on the band of a full
/// row, else its capitals centred on the compact line (BA17; at 24 px that
/// is the row's middle, as BA16's name strip had it).
pub fn name_top(h: f32) -> f32 {
    if row::parts(h).full {
        NAME_TOP
    } else {
        row::LINE_MID - NAME_INK_MID
    }
}
/// The name's baseline (device px below the row's top) at scale `s`.
pub fn name_base(h: f32, s: f32) -> f32 {
    // The capitals' middle on the line's (AL1: measured from the face's
    // capital height, which is where Skia puts the ink).
    ((name_top(h) + NAME_INK_MID) * s + name_cap(s) * 0.5).round()
}

/// The name's capital height (device px) at scale `s`.
pub fn name_cap(s: f32) -> f32 {
    gfx::font(Face::SemiBold, NAME_PX * s).metrics().1.cap_height
}

/// The channel badge: 16 px inside a 1 px border (18 px), radius 4, the
/// channel or voice type, after the checker's mark when it has one (Inter 600 11, #A8A8A8) with 4 px padding and gap.
const BADGE_Y: f32 = 40.0;
const BADGE_H: f32 = 18.0;
const BADGE_PAD: f32 = 4.0;
const BADGE_PX: f32 = 11.0;
/// Badge text and preset name share this baseline.
const BADGE_BASELINE: f32 = 53.0;
/// The preset name: Inter 500 12, #808080, 8 px after the badge.
const PRESET_PX: f32 = 12.0;
const PRESET_GAP: f32 = 8.0;
/// The pan and dB values: Inter 600 10 on a 12 px line, tracking .02em,
/// #9A9A9A, centred in their column.
const VALUE_PX: f32 = 10.0;
const VALUE_TRACKING: f32 = 0.02;
const VALUE_INK: Rgba = Rgba::hex(0x9A9A9A);
/// dB scale labels: Inter 600 9 on a 10 px line, #808080; ticks #3A3A3A.
const SCALE_PX: f32 = 9.0;
const SCALE_INK: Rgba = Rgba::hex(0x808080);
const SCALE_TICK: Rgba = Rgba::hex(0x3A3A3A);
/// The pan fill from the centre.
const PAN_FILL: Rgba = Rgba::hex(0x8A8A8A);
/// The part of a row's bottom that its height's grab band covers (logical
/// px; `row_edge`), and the height change per Alt+wheel
/// notch (three 4 px steps).
pub const ROW_EDGE_GRAB: f32 = super::row_edge::GRAB;
pub const ROW_WHEEL_STEP: f32 = 12.0;
/// The header meter's fill: the pan grey (VISUAL-SPEC.md §13, G8; it was a
/// cool-to-hot gradient with a lime stop). Lime stays for toggles.
pub const METER_FILL: Rgba = PAN_FILL;
/// The clip mark above each header meter (G8): 4 × 2 px at y 1, clear of
/// the thumb at +6 dB (its top is y 4). Unlit: the well's dark; lit: bright
/// white with a soft glow, held until clicked.
pub const CLIP_Y: f32 = 1.0;
pub const CLIP_H: f32 = 2.0;
/// The press band for the clip mark (the fader's view starts at the row's
/// top; below it a press moves the fader).
pub const CLIP_HIT_H: f32 = 4.0;
pub const CLIP_OFF: Rgba = Rgba::hex(0x2A2A2A);
pub const CLIP_ON: Rgba = Rgba::hex(0xFFFFFF);
const CLIP_GLOW_R: f32 = 4.0;
/// The strip's lit look: `inset 0 0 10px` white and a `0 0 10px` spill in
/// the track colour (alphas: the palette's strip recipe).
const STRIP_GLOW_R: f32 = 10.0;

/// The strip's colours: the palette recipe (theme::palette::strip).
fn strip_colours(color: Rgba, light: f32) -> ([Rgba; 3], Rgba, Rgba) {
    crate::theme::palette::strip(color, light)
}

/// The rects (logical, row-relative) a row's value fields occupy: the pan
/// value and the dB value (double-click types a value, polish 2 §3).
pub fn pan_value_rect(l: &HeaderLayout) -> (f32, f32, f32, f32) {
    (l.col_a(), row::PAN_VALUE_Y, COL_A_W, row::VALUE_LINE)
}

pub fn db_value_rect(l: &HeaderLayout, h: f32) -> (f32, f32, f32, f32) {
    (l.col_b(), row::db_value_y(h), COL_B_W, row::VALUE_LINE)
}

/// The compact row's controls (BA17), row-relative: the M and S keys and
/// the pan and volume value boxes, on the line at the row's top.
pub fn mute_key_rect(l: &HeaderLayout) -> (f32, f32, f32, f32) {
    (l.col_a(), row::C_TOP, row::C_KEY, row::C_H)
}

pub fn solo_key_rect(l: &HeaderLayout) -> (f32, f32, f32, f32) {
    (l.col_a() + row::C_SOLO_X, row::C_TOP, row::C_KEY, row::C_H)
}

pub fn pan_box_rect(l: &HeaderLayout) -> (f32, f32, f32, f32) {
    (l.col_a() + row::C_PAN_X, row::C_TOP, row::C_PAN_W, row::C_H)
}

pub fn vol_box_rect(l: &HeaderLayout) -> (f32, f32, f32, f32) {
    (l.col_b(), row::C_TOP, row::C_VOL_W, row::C_H)
}

/// The name's room when the row carries the checker's warning mark (AR-90):
/// the name column less the mark's 12 px slot and the 4 px before it.
fn name_room(l: &HeaderLayout, warn: bool) -> f32 {
    if warn {
        l.name_w() - row::C_WARN_SLOT - row::C_WARN_GAP
    } else {
        l.name_w()
    }
}

/// The track's warning mark (AR-90, the owner 2026-12-06c-2: right after
/// the track name, on compact and full rows alike), row-relative: 4 px
/// after the name's drawn width `name_w` (its "…" where it was cut),
/// centred on the name's capitals.
pub fn warn_mark_rect(l: &HeaderLayout, h: f32, name_w: f32) -> (f32, f32, f32, f32) {
    let x = l.name_x() + name_w.min(name_room(l, true)) + row::C_WARN_GAP;
    (x, name_top(h) + NAME_INK_MID - WARN_H * 0.5, WARN_W, WARN_H)
}

/// The name's drawn width (logical px) on a row with the warning mark.
fn warn_name_w(l: &HeaderLayout, name: &str) -> f32 {
    gfx::fitted_width(name, name_room(l, true), &gfx::font(Face::SemiBold, NAME_PX))
}

/// Whether a point is on the warning mark's slot (12 px wide, 16 px tall
/// on the mark: easier to find than the 9 px mark).
pub fn on_warn_mark(l: &HeaderLayout, h: f32, name: &str, x: f32, y: f32) -> bool {
    let (mx, my, _, mh) = warn_mark_rect(l, h, warn_name_w(l, name));
    let mid = my + mh * 0.5;
    x >= mx - 2.0 && x < mx + row::C_WARN_SLOT - 2.0 && y >= mid - 8.0 && y < mid + 8.0
}

/// The compact row's level meter (BA19, BA20), row-relative: 4 px wide,
/// 4 px after the volume box, from the line's control top to 4 px above the
/// row's bottom (it grows with the row, as Live's track meters do).
pub fn compact_meter_rect(l: &HeaderLayout, h: f32) -> (f32, f32, f32, f32) {
    (l.col_b() + row::C_VOL_W + row::C_METER_GAP, row::C_TOP, row::C_METER_W, row::compact_meter_len(h))
}

/// A point exactly inside a box (no slop: the compact boxes are 4 px apart).
fn on_box(r: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn inside(r: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 - 2.0 && y < r.1 + r.3 + 2.0
}

/// The hover-help line for a point in a row (polish 2 §6.5). `channel`:
/// the console channel a locked track plays on (its fader says the export
/// plays it at 0 dB). The row's line is the last one sent on a move, so it
/// covers its child views too (the fader's clip mark at its top).
pub fn row_help(l: &HeaderLayout, h: f32, x: f32, y: f32, channel: Option<usize>) -> String {
    use crate::help_words as w;
    let track = "Track: click to select \u{B7} double-click the name to rename \u{B7} right-click for its menu";
    if y >= h + 1.0 - ROW_EDGE_GRAB {
        return super::row_edge::HELP.into();
    }
    if !row::parts(h).full {
        // A compact row (BA17): the same controls on one line.
        return if on_box(mute_key_rect(l), x, y) {
            w::MUTE.into()
        } else if on_box(solo_key_rect(l), x, y) {
            w::solo().into()
        } else if on_box(pan_box_rect(l), x, y) {
            w::pan_box()
        } else if on_box(vol_box_rect(l), x, y) {
            channel.map_or_else(w::volume_box, w::channel_volume)
        } else if inside(compact_meter_rect(l, h), x, y) {
            w::COMPACT_METER.into()
        } else {
            track.into()
        };
    }
    let keys = (row::KEYS_Y..row::KEYS_Y + KEY_SIZE).contains(&y);
    if x >= l.col_b() && x < l.col_b() + COL_B_W && y < CLIP_HIT_H {
        VolumeFader::CLIP_HELP.into()
    } else if inside(db_value_rect(l, h), x, y) || (x >= l.col_b() && x < l.col_b() + COL_B_W) {
        channel.map_or_else(VolumeFader::help, w::channel_volume)
    } else if inside(pan_value_rect(l), x, y) || (x >= l.col_a() - PanSlider::PAD && x < l.col_a() + COL_A_W + PanSlider::PAD && (row::PAN_WELL_Y - 6.0..row::PAN_WELL_Y + 10.0).contains(&y)) {
        PanSlider::help()
    } else if keys && x >= l.col_a() && x < l.col_a() + KEY_SIZE {
        w::MUTE.into()
    } else if keys && x >= l.col_a() + KEY_SIZE + row::KEY_GAP && x < l.col_a() + 2.0 * KEY_SIZE + row::KEY_GAP {
        w::solo().into()
    } else {
        track.into()
    }
}

/// One track row in the header column: colour strip (lights on each
/// note-on), channel number, name, profile badge and preset, and the
/// control block (M/S keys, pan, the vertical volume meter-fader: child
/// views, placed by the header layout).
pub struct TrackRow {
    s: Signals,
    lane: usize,
    hover: bool,
    /// The lit strip, pre-rendered: (colour, height, scale) and the image.
    lit: LitCache,
    /// The row's text, values and scale marks, pre-rendered.
    text: RefCell<Option<(RowTextKey, vg::Image)>>,
    /// The row set a pointer shape of its own (the badge's hand, a header
    /// drag's grab): it goes back to the arrow when the pointer leaves.
    cursor_set: bool,
    /// A press on the row (window logical y, on the badge): a click or the
    /// start of a header drag (T4).
    press: Option<(f32, bool)>,
    badge_hover: bool,
    /// The value the last press landed on (`Some(true)`: the pan's number,
    /// `Some(false)`: the dB number): Delete resets it (BA18, `reset_value`).
    value_key: Option<bool>,
    /// ⌥+wheel row height in whole steps (`row_edge::track_wheel`).
    wheel: crate::input::WheelSteps,
    /// The height's grab band over the line under this row and the one
    /// above it (RS1; found here since RS2, `row_edge`).
    edge: super::row_edge::EdgeGrab,
}

/// The lit strip: (colour, height, scale) and its image.
type LitCache = RefCell<Option<((u32, i32, u32), vg::Image)>>;

/// What a row's text layer shows.
#[derive(Clone, Debug, PartialEq)]
struct RowTextKey {
    selected: bool,
    name: String,
    /// The badge (Batch 4a §5.3): the lock glyph and the channel ("2A03 P1"),
    /// or the voice type without a lock ("PULSE"); `warn`: the track breaks
    /// the profile (a warning mark).
    badge: (&'static str, bool, bool),
    inst: Option<String>,
    pan: String,
    db: String,
    layout: (i32, bool, bool, i32),
    w: i32,
    h: i32,
    s: u32,
}

/// A row's number, name, badge, preset, values and dB scale on a
/// transparent layer (grayscale-antialiased text composites exactly as if
/// drawn in place).
fn render_row_text(lane: usize, k: &RowTextKey, l: &HeaderLayout, row_h: f32, s: f32) -> Option<vg::Image> {
    let mut surface = vg::surfaces::raster_n32_premul((k.w.max(1), k.h.max(1)))?;
    let canvas = surface.canvas();
    canvas.clear(vg::Color::TRANSPARENT);
    let r = vg::Rect::from_xywh(0.0, 0.0, k.w as f32, k.h as f32);
    let at = |x: f32, y: f32| (r.left + x * s, r.top + y * s);
    // A compact row (BA17): a small number, the badge on line 2 where it
    // fits, the values in their boxes.
    let parts = row::parts(row_h);

    // The channel number.
    if parts.full {
        let nf = gfx::font(Face::HeavyItalic, NUMBER_PX * s);
        let num = format!("{}", lane + 1);
        let ntr = NUMBER_TRACKING * NUMBER_PX * s;
        let nw = gfx::tracked_width(&num, &nf, ntr);
        let (nx, ny) = at(l.number_x() + l.num_w * 0.5, NUMBER_TOP);
        let nb = gfx::css_baseline(&nf, ny, NUMBER_PX * s).round();
        gfx::draw_text_tracked(canvas, &num, (nx - nw * 0.5).round(), nb, &nf, ntr, NUMBER_INK);
    }

    // Name (left-aligned in its column, "…" where it doesn't fit).
    let name_x = l.name_x();
    let f = gfx::font(Face::SemiBold, NAME_PX * s);
    let (x, _) = at(name_x, name_top(row_h));
    let base = r.top + name_base(row_h, s);
    // The checker's warning mark (AR-90, the owner 2026-12-06c-2): right
    // after the name, at every row height; the name stops before its slot.
    let warn = k.badge.2;
    let drawn = gfx::draw_text_clipped_w(canvas, &k.name, x.round(), base, name_room(l, warn) * s, &f, TEXT_HI);
    if warn {
        let (_, wy, _, _) = warn_mark_rect(l, row_h, 0.0);
        let (_, my) = at(0.0, wy);
        let mx = x.round() + drawn + row::C_WARN_GAP * s;
        draw_warn_mark(canvas, (mx.round(), my.round()), s);
    }
    if !parts.full {
        // The number the size of the row, centred in the row and its column;
        // every row of a project the same size (the column's widest number).
        let digits = ((l.num_w - NUMBER_W_2) / NUMBER_W_PER_DIGIT).max(-1.0) as i32 + 2;
        let (cap_em, widest_em) = number_ems(digits.max(1) as usize);
        let px = compact_number_px(row_h, cap_em, widest_em, l.num_w);
        let nf = gfx::font(Face::HeavyItalic, px * s);
        let num = format!("{}", lane + 1);
        let ntr = NUMBER_TRACKING * px * s;
        let nw = gfx::tracked_width(&num, &nf, ntr);
        let nx = r.left + (l.number_x() + l.num_w * 0.5) * s;
        let nb = (r.top + (row_h + cap_em * px) * 0.5 * s).round();
        gfx::draw_text_tracked(canvas, &num, (nx - nw * 0.5).round(), nb, &nf, ntr, SMALL_NUMBER_INK);
    }

    // The badge (Batch 4a §5.3) and the preset.
    if parts.badge {
        draw_badge(canvas, k, l, r, row::badge_up(row_h), s);
    }

    // The pan and dB values, centred in their columns (a compact row: in
    // their boxes, the dB without its unit, as Live's boxes show it).
    if parts.full {
        draw_values(canvas, k, l, r, row_h, s);
    } else {
        let vf = gfx::font(Face::SemiBold, VALUE_PX * s);
        let vtr = VALUE_TRACKING * VALUE_PX * s;
        for (text, rect) in [(k.pan.as_str(), pan_box_rect(l)), (k.db.trim_end_matches(" dB"), vol_box_rect(l))] {
            let w = gfx::tracked_width(text, &vf, vtr);
            let (x, y) = at(rect.0 + rect.2 * 0.5, rect.1 + (rect.3 - row::VALUE_LINE) * 0.5);
            let base = gfx::css_baseline(&vf, y, row::VALUE_LINE * s).round();
            gfx::draw_text_tracked(canvas, text, (x - w * 0.5).round(), base, &vf, vtr, VALUE_INK);
        }
    }

    Some(surface.image_snapshot())
}

/// A row's badge and preset name (`render_row_text`).
fn draw_badge(canvas: &Canvas, k: &RowTextKey, l: &HeaderLayout, r: vg::Rect, up: f32, s: f32) {
    let hl = gfx::hairline(s);
    let selected = k.selected;
    let name_right = l.name_x() + l.name_w();
    let badge = badge_rect(l, &k.badge, up, s);
    let badge = vg::Rect::from_xywh(r.left + badge.left, r.top + badge.top, badge.width(), badge.height());
    // The warning mark sits after the name (AR-90); the badge itself is
    // never amber (the owner, d-2026-12-08-20: no ring).
    gfx::ring(canvas, &gfx::rrect(badge, RADIUS_KEY * s), hl, &gfx::fill(STROKE));
    let bf = gfx::font(Face::SemiBold, BADGE_PX * s);
    let bb = (r.top + (BADGE_BASELINE - up) * s).round();
    let tx = badge.left + hl + BADGE_PAD * s;
    gfx::draw_text(canvas, k.badge.0, tx.round(), bb, &bf, BADGE_INK);
    if let Some(text) = &k.inst {
        let fi = gfx::font(Face::Medium, PRESET_PX * s);
        let ix = badge.right + PRESET_GAP * s;
        gfx::draw_text_clipped(canvas, text, ix.round(), bb, r.left + name_right * s - ix, &fi, if selected { TEXT_MID } else { TEXT_LO });
    }
}

/// A row's pan and dB values and the fader's dB scale (`render_row_text`).
fn draw_values(canvas: &Canvas, k: &RowTextKey, l: &HeaderLayout, r: vg::Rect, row_h: f32, s: f32) {
    let hl = gfx::hairline(s);
    let at = |x: f32, y: f32| (r.left + x * s, r.top + y * s);
    let vf = gfx::font(Face::SemiBold, VALUE_PX * s);
    let vtr = VALUE_TRACKING * VALUE_PX * s;
    let value = |text: &str, rect: (f32, f32, f32, f32)| {
        let w = gfx::tracked_width(text, &vf, vtr);
        let (x, y) = at(rect.0 + rect.2 * 0.5, rect.1);
        let base = gfx::css_baseline(&vf, y, row::VALUE_LINE * s).round();
        gfx::draw_text_tracked(canvas, text, (x - w * 0.5).round(), base, &vf, vtr, VALUE_INK);
    };
    value(&k.pan, pan_value_rect(l));
    value(&k.db, db_value_rect(l, row_h));

    // dB scale marks beside a tall fader (≥ 96 px rows): ticks end 2 px
    // left of the thumb, labels 2 px left of the ticks. Nothing under the thumb.
    if row_h >= crate::state::SCALE_MIN_ROW_H {
        let len = row::fader_len(row_h);
        let well_x = l.col_b() + (COL_B_W - row::FADER_WELL_W) * 0.5;
        let sf = gfx::font(Face::SemiBold, SCALE_PX * s);
        for (y, label, show) in crate::state::scale_marks(len) {
            let ty = r.top + (row::FADER_TOP + y) * s;
            canvas.draw_rect(vg::Rect::from_xywh(r.left + (well_x + row::TICK_X) * s, ty.round(), row::TICK_W * s, hl), &gfx::fill(SCALE_TICK));
            if show {
                let lw = gfx::text_width(&sf, label);
                let base = gfx::css_baseline(&sf, ty - row::LABEL_LINE * 0.5 * s, row::LABEL_LINE * s).round();
                gfx::draw_text(canvas, label, (r.left + (well_x + row::LABEL_RIGHT) * s - lw).round(), base, &sf, SCALE_INK);
            }
        }
    }
}

impl TrackRow {
    pub fn new(cx: &mut Context, s: Signals, lane: usize) -> Handle<'_, Self> {
        let seen = RefCell::new((false, String::new()));
        // Redraw on this lane's light or meter (PERF.md: only what changed).
        // The meter is the row's child, but redrawing the whole row keeps the
        // damage one contiguous column (rows touch) instead of eight small
        // rects that each cost the renderer a pass (polish pass, POLISH.md).
        let light = Cell::new((0u8, (u16::MAX, 0u16)));
        Self {
            s,
            lane,
            hover: false,
            lit: RefCell::new(None),
            text: RefCell::new(None),
            cursor_set: false,
            press: None,
            badge_hover: false,
            value_key: None,
            wheel: Default::default(),
            edge: Default::default(),
        }
            .build(cx, move |cx| {
                // A compact row (BA17): the keys go small onto its line, the
                // pan slider and the fader give way to two value boxes. A
                // memo, so only a height change re-applies it.
                let full = Memo::new(move |_| row::parts(s.arrangement.with(|a| a.lanes.get(lane).map_or(crate::state::ROW_H_DEFAULT, |l| l.height))).full);
                let shown = |on: bool| if on { Display::Flex } else { Display::None };
                let key = Memo::new(move |_| Pixels(if full.get() { KEY_SIZE } else { row::C_KEY }));
                let key_y = Memo::new(move |_| Pixels(if full.get() { row::KEYS_Y } else { row::C_TOP }));
                Key::new(cx, s, "M", KeyAction::Mute(lane))
                    .width(key)
                    .height(key)
                    .position_type(PositionType::Absolute)
                    .left(s.header.map(|l| Pixels(l.col_a())))
                    .top(key_y);
                Key::new(cx, s, "S", KeyAction::Solo(lane))
                    .width(key)
                    .height(key)
                    .position_type(PositionType::Absolute)
                    .left(Memo::new(move |_| {
                        let l = s.header.get();
                        Pixels(if full.get() { l.col_a() + KEY_SIZE + row::KEY_GAP } else { solo_key_rect(&l).0 })
                    }))
                    .top(key_y);
                ValueBox::new(cx, s, lane, BoxKind::Pan)
                    .display(full.map(move |f| shown(!*f)))
                    .position_type(PositionType::Absolute)
                    .left(s.header.map(|l| Pixels(pan_box_rect(l).0)))
                    .top(Pixels(row::C_TOP));
                ValueBox::new(cx, s, lane, BoxKind::Volume)
                    .display(full.map(move |f| shown(!*f)))
                    .position_type(PositionType::Absolute)
                    .left(s.header.map(|l| Pixels(vol_box_rect(l).0)))
                    .top(Pixels(row::C_TOP));
                PanSlider::new(cx, s, lane)
                    .display(full.map(move |f| shown(*f)))
                    .position_type(PositionType::Absolute)
                    .left(s.header.map(|l| Pixels(l.col_a() - PanSlider::PAD)))
                    .top(Pixels(row::PAN_WELL_Y + row::PAN_WELL_H * 0.5 - row::HTHUMB_H * 0.5));

                VolumeFader::new(cx, s, lane)
                    .display(full.map(move |f| shown(*f)))
                    .position_type(PositionType::Absolute)
                    .left(s.header.map(|l| Pixels(l.col_b())))
                    .top(Pixels(0.0));
            })
            .class("track-row")
            .id(format!("track-row-{lane}"))
            .bind(s.meters, move |mut h| {
                let l = (s.meters.with_untracked(|m| (m.light_of(lane) * 64.0).round() as u8), VolumeFader::state(&s, lane));
                if light.get() != l {
                    light.set(l);
                    h.needs_redraw();
                }
            })
            .bind(s.header, |mut h| h.needs_redraw())
            .bind(s.drag_preset, |mut h| h.needs_redraw())
            .bind(s.track_drag, |mut h| h.needs_redraw())
            .bind(s.target, |mut h| h.needs_redraw())
            .bind(s.checked, |mut h| h.needs_redraw())
            .bind(s.lit_track, |mut h| h.needs_redraw())
            .bind(s.arrangement, move |mut h| {
                let now = s.arrangement.with_untracked(|a| {
                    let Some(l) = a.lanes.get(lane) else { return (false, String::new()) };
                    (
                        a.first_selected().map(|c| c.lane) == Some(lane) || a.track_sel.contains(&lane),
                        format!(
                            "{}\u{1}{}\u{1}{:?}\u{1}{}\u{1}{}\u{1}{}\u{1}{:?}\u{1}{:?}\u{1}{:?}",
                            a.instruments.lane(lane).map(|i| i.label()).unwrap_or_default(),
                            l.name,
                            l.color,
                            l.height,
                            l.pan,
                            l.vol_db,
                            l.channel,
                            l.voice,
                            // Batch 5: the fader / pan automation marks.
                            ["track.gain", "track.pan"].map(|id| crate::automation::mark(a, crate::automation::AutoOwner::Track(l.id), id))
                        ),
                    )
                });
                if *seen.borrow() != now {
                    *seen.borrow_mut() = now;
                    h.needs_redraw();
                }
            })
    }

    /// The track in words: its full name, what plays it, its preset.
    fn who(&self) -> String {
        self.s.arrangement.with_untracked(|a| {
            let inst = a.instruments.lane(self.lane).map(|i| i.label()).unwrap_or_default();
            let Some(l) = a.lanes.get(self.lane) else { return String::new() };
            let kind = match l.channel {
                Some(c) => format!("plays on {}", crate::tracks::channel_name(c)),
                None => format!("{}, Studio only", crate::tracks::kind_name(l.voice)),
            };
            format!("{} \u{B7} {kind} \u{B7} {inst}", l.name)
        })
    }

    fn row_h(&self) -> f32 {
        self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).map_or(crate::state::ROW_H_DEFAULT, |l| l.height))
    }

    /// The track this row shows (tests find a row by it).
    #[cfg(test)]
    pub(crate) fn lane(&self) -> usize {
        self.lane
    }

    /// Whether the press point is on the badge (it opens the lock menu).
    fn on_badge(&self, cx: &EventContext) -> bool {
        if !row::parts(self.row_h()).badge {
            return false;
        }
        let (x, y) = local_mouse(cx);
        let l = self.s.header.get_untracked();
        let b = badge_rect(&l, &badge_of(&self.s, self.lane), row::badge_up(self.row_h()), 1.0);
        x >= b.left && x < b.right && y >= b.top && y < b.bottom
    }

    /// Whether row-local (`x`, `y`) is on the warning mark after the name.
    fn on_warn(&self, x: f32, y: f32) -> bool {
        let l = self.s.header.get_untracked();
        self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).is_some_and(|t| on_warn_mark(&l, self.row_h(), &t.name, x, y)))
    }

    /// Whether the pointer is on the ⚠ of a part with a row in the fix list
    /// (the NES side): a click there opens the list.
    fn fix_on_warn(&self, cx: &EventContext) -> bool {
        let (_, fixes, warn) = badge_of(&self.s, self.lane);
        let (x, y) = local_mouse(cx);
        fixes && warn && self.on_warn(x, y)
    }

    /// What the checker's warning mark on this track means (the mark's and
    /// the badge's hover line, AR-90): its findings in its words.
    fn warning(&self) -> String {
        let msgs: Vec<String> = self.s.checked.with_untracked(|c| c.track_marks(self.lane).map(|f| f.message.clone()).collect());
        crate::help_words::track_warning(&msgs)
    }
}

impl View for TrackRow {
    fn element(&self) -> Option<&'static str> {
        Some("track-row")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| {
            // §4.2: the band over the line under a row resizes it (RS1); not
            // while the header itself is pressed (a click, a header drag).
            if self.press.is_none() && self.edge.event(cx, &self.s, we, meta) {
                return;
            }
            match we {
                WindowEvent::MouseEnter => {
                    self.hover = true;
                    cx.needs_redraw();
                }
                WindowEvent::MouseLeave => {
                    self.hover = false;
                    // Only a shape the row set goes back: the view the pointer
                    // went to has its own (a band's ↕, RS1).
                    if self.cursor_set && self.press.is_none() {
                        self.cursor_set = false;
                        self.badge_hover = false;
                        cx.emit(WindowEvent::SetCursor(CursorIcon::Default));
                    }
                    // Into one of its own controls (M, S, pan, fader) the
                    // row still explains them, and on a band the view there
                    // already said what it does: keep the line.
                    let (mx, my) = (cx.mouse().cursor_x, cx.mouse().cursor_y);
                    if !cx.bounds().contains_point(mx, my) && super::row_edge::edge_under_pointer(cx, &self.s).is_none() {
                        cx.emit(AppEvent::HoverHelp(String::new()));
                    }
                    cx.needs_redraw();
                }
                WindowEvent::MouseMove(_, _) if self.press.is_some_and(|p| !p.1) => {
                    // Dragging the header: the track under the pointer is where it lands.
                    let y = cx.mouse().cursor_y / cx.scale_factor();
                    let (y0, _) = self.press.unwrap_or_default();
                    if self.s.track_drag.get_untracked().is_some() || (y - y0).abs() >= TRACK_DRAG_START {
                        if self.s.track_drag.get_untracked().is_none() {
                            cx.capture();
                        }
                        let b = cx.bounds();
                        let top = b.y / cx.scale_factor();
                        let to = self.s.arrangement.with_untracked(|a| a.lane_at_clamped(a.lane_top(self.lane) + (y - top)));
                        if self.s.track_drag.get_untracked() != Some((self.lane, to)) {
                            self.s.track_drag.set(Some((self.lane, to)));
                        }
                        cx.emit(WindowEvent::SetCursor(CursorIcon::Grabbing));
                        self.cursor_set = true;
                    }
                }
                WindowEvent::MouseMove(_, _) => {
                    if self.badge_hover != self.on_badge(cx) {
                        self.badge_hover = !self.badge_hover;
                        self.cursor_set = self.badge_hover;
                        cx.emit(WindowEvent::SetCursor(if self.badge_hover { CursorIcon::Hand } else { CursorIcon::Default }));
                    }
                    let (x, y) = local_mouse(cx);
                    let l = self.s.header.get_untracked();
                    let target = self.s.target.get_untracked();
                    let (channel, voice, console) = self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).map_or((None, chip::voice::VoiceKind::Pulse, None), |t| (t.channel, t.voice, a.console(t, target))));
                    let (_, fixes, warn) = badge_of(&self.s, self.lane);
                    let help = if self.badge_hover {
                        let badge = crate::help_words::badge(channel, voice);
                        if warn { format!("{} \u{B7} {badge}", self.warning()) } else { badge }
                    } else if warn && self.on_warn(x, y) {
                        // The ⚠ opens the fix list at the part's row (NES side).
                        if fixes { format!("{} \u{B7} {}", self.warning(), crate::nes_marks::WARN_HELP) } else { self.warning() }
                    } else {
                        row_help(&l, self.row_h(), x, y, console)
                    };
                    // Over the row's plain part the line also says which track
                    // it is (the full name, kind and preset the row truncates;
                    // no tooltip, VISION.md principle 3).
                    let help = match help.strip_prefix(TRACK_HELP_LEAD) {
                        Some(rest) => format!("{} \u{B7} {rest}", self.who()),
                        None => help,
                    };
                    cx.emit(AppEvent::HoverHelp(help));
                }
                // The badge (§5.2): its lock menu opens on release (a menu
                // opened on press takes the release on its first row).
                WindowEvent::MouseDown(MouseButton::Left) if self.on_badge(cx) => {
                    self.press = Some((cx.mouse().cursor_y / cx.scale_factor(), true));
                    cx.capture();
                    meta.consume();
                }
                // The ⚠ after the name of a part with a fix (the NES side)
                // opens the fix list at the part's first row (the owner,
                // d-2026-12-08-20; spec §4).
                WindowEvent::MouseDown(MouseButton::Left) if self.fix_on_warn(cx) => {
                    if let Some(k) = self.s.nes.with_untracked(|m| m.lane_row(self.lane)) {
                        cx.emit(AppEvent::SelectTrack(self.lane, crate::edit::TrackPick::Only));
                        cx.emit(AppEvent::FixOpenAt(k));
                    }
                    meta.consume();
                }
                // T1: a click selects the track (Shift / Ctrl / Cmd adds); a
                // drag moves it (T4, R88).
                WindowEvent::MouseDown(MouseButton::Left) => {
                    let m = *cx.modifiers();
                    // On a value's number: Delete resets it, not the track (BA18).
                    let (x, y) = local_mouse(cx);
                    let l = self.s.header.get_untracked();
                    let full = row::parts(self.row_h()).full;
                    self.value_key = if full && inside(db_value_rect(&l, self.row_h()), x, y) {
                        Some(false)
                    } else if full && inside(pan_value_rect(&l), x, y) {
                        Some(true)
                    } else {
                        None
                    };
                    cx.emit(AppEvent::EditorFocus(crate::shortcuts::Ctx::Arrangement));
                    cx.emit(AppEvent::SelectTrack(self.lane, crate::edit::TrackPick::from_mods(m.shift(), crate::input::command(&m))));
                    // A click on a track header shows its Device view (PB §3.1).
                    cx.emit(AppEvent::ShowDevice);
                    // Keys (Delete, Ctrl+D, Ctrl+R) now act on the track: take the
                    // keyboard focus from wherever it was (a text field keeps Delete).
                    cx.focus();
                    // Captured only once it turns into a drag: the row's M / S keys
                    // and sliders still get their own release.
                    self.press = Some((cx.mouse().cursor_y / cx.scale_factor(), false));
                    meta.consume();
                }
                WindowEvent::MouseUp(MouseButton::Left) if self.press.is_some() => {
                    let (_, badge) = self.press.take().unwrap_or_default();
                    if badge || self.s.track_drag.get_untracked().is_some() {
                        cx.release();
                    }
                    if let Some((from, to)) = self.s.track_drag.get_untracked() {
                        self.s.track_drag.set(None);
                        // Keys go on to act on the moved track (Delete right after
                        // the drop): keep the keyboard focus here.
                        cx.focus();
                        if from != to {
                            cx.emit(AppEvent::MoveTrack(from, to));
                        }
                    } else if badge && self.on_badge(cx) {
                        let sc = cx.scale_factor();
                        let b = cx.bounds();
                        let l = self.s.header.get_untracked();
                        let br = badge_rect(&l, &badge_of(&self.s, self.lane), row::badge_up(self.row_h()), 1.0);
                        cx.emit(AppEvent::SelectTrack(self.lane, crate::edit::TrackPick::Only));
                        cx.emit(AppEvent::ContextMenu(crate::edit::MenuSite::Badge(self.lane), b.x / sc + br.left, b.y / sc + br.bottom + 2.0));
                    }
                    meta.consume();
                }
                // A double-click on a value types it (§3); elsewhere it renames (T2).
                WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                    let (x, y) = local_mouse(cx);
                    let l = self.s.header.get_untracked();
                    // A compact row's boxes take their own double-click (BA17).
                    let controls = row::parts(self.row_h()).full;
                    let target = if controls && inside(db_value_rect(&l, self.row_h()), x, y) {
                        crate::edit::RenameTarget::Volume(self.lane)
                    } else if controls && inside(pan_value_rect(&l), x, y) {
                        crate::edit::RenameTarget::Pan(self.lane)
                    } else {
                        crate::edit::RenameTarget::Track(self.lane)
                    };
                    cx.emit(AppEvent::OpenRename(target));
                    meta.consume();
                }
                WindowEvent::KeyDown(code, key) if self.value_key.is_some() && reset_key(*code, key.as_ref(), cx.modifiers()) => {
                    reset_value(cx, self.lane, self.value_key == Some(true));
                    meta.consume();
                }
                // T3: its menu.
                WindowEvent::MouseDown(MouseButton::Right) => {
                    // On a value: its parameter's own menu, while overridden.
                    let (x, y) = local_mouse(cx);
                    let l = self.s.header.get_untracked();
                    let controls = row::parts(self.row_h()).full;
                    let value = [(db_value_rect(&l, self.row_h()), "track.gain"), (pan_value_rect(&l), "track.pan")].into_iter().find(|(r, _)| controls && inside(*r, x, y));
                    if value.is_some_and(|(_, id)| crate::reenable::press(cx, &self.s, crate::reenable::owner_of(&self.s, self.lane), id)) {
                        meta.consume();
                        return;
                    }
                    cx.emit(AppEvent::SelectTrack(self.lane, crate::edit::TrackPick::Only));
                    let s = cx.scale_factor();
                    cx.emit(AppEvent::ContextMenu(crate::edit::MenuSite::Track(self.lane), cx.mouse().cursor_x / s, cx.mouse().cursor_y / s));
                    meta.consume();
                }
                _ => {}
            }
            if let Some(d) = crate::input::Scroll::of(we, cx.scale_factor()) {
                // §4.2: Alt+wheel over a track changes its height (R35, P2-R).
                if super::row_edge::track_wheel(cx, &self.s, self.lane, d, &mut self.wheel) {
                    meta.consume();
                }
            }
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Rows);
        let b = cx.bounds();
        super::browser::register_lane_row(self.lane, b);
        let s = cx.scale_factor();
        let r = gfx::snap(b.into());
        let hl = gfx::hairline(s);
        let lay = self.s.header.get_untracked();
        let selected = self
            .s
            .arrangement
            .with_untracked(|a| a.first_selected().map(|c| c.lane) == Some(self.lane) || a.track_sel.contains(&self.lane))
            // MS10: a click in this track's lane lights its header too.
            || self.s.lit_track.get_untracked() == Some(self.lane);
        let Some((color, name, row_h, pan, vol)) = self.s.arrangement.with_untracked(|a| {
            let l = a.lanes.get(self.lane)?;
            Some((l.color, l.name.clone(), l.height, l.pan, l.vol_db))
        }) else {
            return;
        };
        let light = self.s.meters.with_untracked(|m| m.light_of(self.lane));

        // Row surface (selection lifts it) and the 1 px bottom hairline (the
        // header's divider is its own view beside the rows).
        let body = vg::Rect::from_ltrb(r.left, r.top, r.right, r.bottom - hl);
        canvas.draw_rect(body, &gfx::fill(if selected { BG_0.lighten(HEADER_SELECTED) } else { BG_0 }));
        let full = body;
        canvas.draw_rect(vg::Rect::from_ltrb(r.left, r.bottom - hl, r.right, r.bottom), &gfx::fill(LINE));

        // The colour strip: full height, square, light left edge → dark
        // right edge; lit by note-ons (inner glow and a soft spill toward
        // the header's inside).
        let sx = (r.left + lay.strip_x() * s).round();
        let strip = vg::Rect::from_ltrb(sx, full.top, (sx + STRIP_W * s).round(), full.bottom);
        let (fill, edge_l, edge_r) = strip_colours(color, 0.0);
        canvas.draw_rect(
            strip,
            &gfx::shaded(gfx::linear((strip.left, strip.top), (strip.right, strip.top), &fill, Some(&[0.0, 0.55, 1.0]))),
        );
        canvas.draw_rect(vg::Rect::from_xywh(strip.left, strip.top, hl, strip.height()), &gfx::fill(edge_l));
        canvas.draw_rect(vg::Rect::from_xywh(strip.right - hl, strip.top, hl, strip.height()), &gfx::fill(edge_r));
        if light > 0.01 {
            let key = (crate::state::rgb_hex(color), strip.height().round() as i32, (s * 100.0).round() as u32);
            let mut lit = self.lit.borrow_mut();
            if lit.as_ref().is_none_or(|(k, _)| *k != key) {
                *lit = render_lit_strip(color, strip.width(), strip.height(), s).map(|img| (key, img));
            }
            if let Some((_, img)) = lit.as_ref() {
                let mut p = vg::Paint::default();
                p.set_alpha_f(light.clamp(0.0, 1.0));
                let pad = lit_pad(s);
                canvas.save();
                // The spill shows only toward the header's inside.
                let clip = vg::Rect::from_ltrb(body.left.min(strip.left), body.top, body.right.max(strip.right), body.bottom);
                canvas.clip_rect(clip, None, None);
                if !lay.spill_right() {
                    canvas.clip_rect(vg::Rect::from_ltrb(clip.left, clip.top, strip.right, clip.bottom), None, None);
                } else {
                    canvas.clip_rect(vg::Rect::from_ltrb(strip.left, clip.top, clip.right, clip.bottom), None, None);
                }
                canvas.draw_image(img, (strip.left - pad, strip.top), Some(&p));
                canvas.restore();
            }
        }

        // The number, name, badge, preset, values and scale: one image per
        // content and scale (a row redraws every frame while its strip or
        // meter moves).
        let inst = self.s.arrangement.with_untracked(|a| a.instruments.lane(self.lane).map(|i| if i.is_kit() { format!("{}  (kit)", i.label()) } else { i.label() }));
        let badge = badge_of(&self.s, self.lane);
        let key = RowTextKey {
            selected,
            name,
            badge,
            inst,
            pan: crate::state::format_pan(pan),
            db: crate::state::format_db(vol),
            layout: (lay.w as i32, lay.right, lay.by_clips, lay.num_w as i32),
            w: r.width().round() as i32,
            h: r.height().round() as i32,
            s: (s * 100.0).round() as u32,
        };
        // A compact row's value boxes (BA17), under their values.
        let full = row::parts(row_h).full;
        if !full {
            let marks = self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).map(|l| ["track.pan", "track.gain"].map(|id| crate::automation::mark(a, crate::automation::AutoOwner::Track(l.id), id))));
            let [pan_mark, gain_mark] = marks.unwrap_or_default();
            let at = |b: (f32, f32, f32, f32)| vg::Rect::from_ltrb((r.left + b.0 * s).round(), (r.top + b.1 * s).round(), (r.left + (b.0 + b.2) * s).round(), (r.top + (b.1 + b.3) * s).round());
            draw_value_box(canvas, at(pan_box_rect(&lay)), BoxFill::FromCentre(pan as f32 / crate::state::PAN_MAX as f32), pan_mark, s);
            draw_value_box(canvas, at(vol_box_rect(&lay)), BoxFill::FromLeft(crate::state::db_to_pos(vol)), gain_mark, s);
            // The level meter (BA20): the full row's (post-fader, never past
            // the fader's position), upright beside the volume box.
            let well = at(compact_meter_rect(&lay, row_h));
            let fill = VolumeFader::state_parts(&self.s, self.lane).0 as f32 / 4.0;
            draw_compact_meter(canvas, well, fill, color, s);
        }
        {
            let mut text = self.text.borrow_mut();
            if text.as_ref().is_none_or(|(k, _)| *k != key) {
                *text = render_row_text(self.lane, &key, &lay, row_h, s).map(|img| (key, img));
            }
            if let Some((_, img)) = text.as_ref() {
                canvas.draw_image(img, (r.left, r.top), None);
            }
        }
        // The pan slider, where its (hit-only) view sits: drawn here so a
        // row repaint is one view, not two.
        if full {
            draw_pan(canvas, (r.left + lay.col_a() * s).round(), (r.top + row::PAN_WELL_Y * s).round(), pan, s);
            // Batch 5: automated pan: the dot at the well's right end.
            if let Some(over) = self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).and_then(|l| crate::automation::mark(a, crate::automation::AutoOwner::Track(l.id), "track.pan"))) {
                crate::automation::draw_mark(canvas, ((r.left + (lay.col_a() + COL_A_W + 6.0) * s).round(), (r.top + (row::PAN_WELL_Y + row::PAN_WELL_H * 0.5) * s).round()), s, over);
            }
        }
        // A header being dragged (T4): a 2 px line where it would land.
        if let Some((from, to)) = self.s.track_drag.get_untracked() {
            if to == self.lane && from != to {
                let y = if to > from { body.bottom - 2.0 * s } else { body.top };
                canvas.draw_rect(vg::Rect::from_xywh(r.left, y.round(), r.width(), (2.0 * s).round()), &gfx::fill(NEUTRAL_HI));
            }
            if from == self.lane {
                canvas.draw_rect(body, &gfx::fill(Rgba::white(0.04)));
            }
        }

        // Dragging a preset from the browser: dim the lanes it can't play
        // on, outline the one it would land on (neutral, not lime).
        if let Some((fits, target)) = super::browser::drag_state(&self.s, self.lane) {
            if !fits {
                canvas.draw_rect(body, &gfx::fill(Rgba::black(0.62)));
            } else if target {
                canvas.draw_rect(body, &gfx::fill(Rgba::white(0.05)));
                gfx::ring(canvas, &gfx::rrect(body, 0.0), 2.0 * s, &gfx::fill(NEUTRAL_HI.with_alpha(0.8)));
            }
        }
        // The line under the row, its band hovered or dragged (RS1).
        super::row_edge::draw_line(&self.s, self.lane, canvas, r, s);
    }
}

/// The lit strip image's padding on each side (room for the spill).
pub fn lit_pad(s: f32) -> f32 {
    (2.0 * STRIP_GLOW_R * s).ceil()
}

/// The fully lit strip (fill, edges, inner glow) plus its spill on both
/// sides, as an image whose strip starts `lit_pad` px from its left.
pub fn render_lit_strip(color: Rgba, w: f32, h: f32, s: f32) -> Option<vg::Image> {
    use crate::theme::palette::{STRIP_GLOW_A, STRIP_SPILL_A};
    let pad = lit_pad(s);
    let mut surface = vg::surfaces::raster_n32_premul(((w + 2.0 * pad).ceil() as i32, h.ceil().max(1.0) as i32))?;
    let c = surface.canvas();
    c.clear(vg::Color::TRANSPARENT);
    c.translate((pad, 0.0));
    let strip = vg::Rect::from_xywh(0.0, 0.0, w, h);
    let hl = gfx::hairline(s);
    let mut spill = gfx::fill(color.with_alpha(STRIP_SPILL_A));
    spill.set_mask_filter(vg::MaskFilter::blur(vg::BlurStyle::Normal, STRIP_GLOW_R * 0.5 * s, false));
    c.draw_rect(strip, &spill);
    let (fill, edge_l, edge_r) = strip_colours(color, 1.0);
    c.draw_rect(strip, &gfx::shaded(gfx::linear((0.0, 0.0), (w, 0.0), &fill, Some(&[0.0, 0.55, 1.0]))));
    c.draw_rect(vg::Rect::from_xywh(0.0, 0.0, hl, h), &gfx::fill(edge_l));
    c.draw_rect(vg::Rect::from_xywh(w - hl, 0.0, hl, h), &gfx::fill(edge_r));
    let inner = gfx::rrect(strip.with_inset((hl, 0.0)), 0.0);
    gfx::css_inset_shadow(c, &inner, 0.0, 0.0, STRIP_GLOW_R * s, 0.0, Rgba::white(STRIP_GLOW_A));
    Some(surface.image_snapshot())
}

/// How far a header press moves before it is a drag (logical px).
const TRACK_DRAG_START: f32 = 6.0;

/// The badge's box in row coordinates (device px): x = the name column,
/// y = `BADGE_Y` (`up` px higher on a compact row's line 2, BA17); its width
/// follows its content.
fn badge_rect(l: &HeaderLayout, b: &(&'static str, bool, bool), up: f32, s: f32) -> vg::Rect {
    // The badge texts are a few fixed strings: measure each once per scale
    // (building a font and measuring on every row draw and mouse move was
    // this batch's main per-frame cost, B4A-D23).
    thread_local! {
        static WIDTHS: std::cell::RefCell<Vec<(&'static str, u32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let text_w = WIDTHS.with(|c| {
        let mut c = c.borrow_mut();
        let key = s.to_bits();
        match c.iter().find(|(t, k, _)| *t == b.0 && *k == key) {
            Some(&(_, _, w)) => w,
            None => {
                let w = gfx::text_width(&gfx::font(Face::SemiBold, BADGE_PX * s), b.0);
                c.push((b.0, key, w));
                w
            }
        }
    });
    let w = text_w + (2.0 + 2.0 * BADGE_PAD) * s;
    vg::Rect::from_xywh((l.name_x() * s).round(), ((BADGE_Y - up) * s).round(), w.round(), BADGE_H * s)
}

/// Whether the checker's marks show: everywhere but on the Studio side
/// ("the Studio side shows no marks at all": you're writing freely; spec
/// §2, SN4 job 2).
pub(crate) fn marks_shown(s: &Signals) -> bool {
    s.side.get_untracked() != crate::parts::Side::Studio
}

/// What a part's badge shows (Studio | NES spec §7.1): its voice ("Pulse 1")
/// or, with no voice, "Studio only"; never a lock. Then
/// whether the part has a row in the fix list (the NES side: its ⚠ opens
/// the list; the badge is never ringed, d-2026-12-08-20) and the warning
/// mark when the checker marks the track (its header, notes, devices or
/// strip), its channel is one the target lacks, or it has a fix. The Studio
/// side shows neither.
pub(crate) fn badge_of(s: &Signals, lane: usize) -> (&'static str, bool, bool) {
    if !marks_shown(s) {
        return s.arrangement.with_untracked(|a| match a.lanes.get(lane) {
            Some(l) => (l.channel.map_or(crate::tracks::STUDIO_ONLY_BADGE, crate::tracks::channel_badge), false, false),
            None => ("", false, false),
        });
    }
    let target = s.target.get_untracked();
    let marked = s.checked.with_untracked(|c| c.track_marked(lane));
    let fixes = s.nes.with_untracked(|m| m.lane_row(lane).is_some());
    s.arrangement.with_untracked(|a| match a.lanes.get(lane) {
        Some(l) => match l.channel {
            Some(c) => (crate::tracks::channel_badge(c), fixes, fixes || marked || !target.has_channel(c)),
            None => (crate::tracks::STUDIO_ONLY_BADGE, fixes, fixes || marked),
        },
        None => ("", false, false),
    })
}

/// Track `lane`'s badge (x, y, w, h), logical px in its header row (tests
/// click it).
pub fn badge_box(s: &Signals, lane: usize) -> (f32, f32, f32, f32) {
    let h = s.arrangement.with_untracked(|a| a.lanes.get(lane).map_or(crate::state::ROW_H_DEFAULT, |l| l.height));
    let b = badge_rect(&s.header.get_untracked(), &badge_of(s, lane), row::badge_up(h), 1.0);
    (b.left, b.top, b.width(), b.height())
}

/// Track `lane`'s warning mark (x, y, w, h), logical px in its header row
/// (the state file and tests click it); `None` when it doesn't show.
pub fn warn_box(s: &Signals, lane: usize) -> Option<(f32, f32, f32, f32)> {
    if !badge_of(s, lane).2 {
        return None;
    }
    let l = s.header.get_untracked();
    s.arrangement.with_untracked(|a| a.lanes.get(lane).map(|t| warn_mark_rect(&l, t.height, warn_name_w(&l, &t.name))))
}

/// The amber warning mark (the status bar's, polish 2 §6.4: not lime).
pub(crate) const WARN_W: f32 = 9.0;
pub(crate) const WARN_H: f32 = 8.0;
pub(crate) const WARN_INK: Rgba = Rgba::hex(0xF0A23A);

pub(crate) fn draw_warn_mark(canvas: &Canvas, o: (f32, f32), s: f32) {
    let p = gfx::svg_path("M4.5 0.5L8.5 7.5H0.5Z", o, s);
    canvas.draw_path(&p, &gfx::fill(WARN_INK));
    canvas.draw_rect(vg::Rect::from_xywh(o.0 + 4.0 * s, o.1 + 2.5 * s, s, 2.5 * s), &gfx::fill(Rgba::hex(0x0A0A0A)));
    canvas.draw_rect(vg::Rect::from_xywh(o.0 + 4.0 * s, o.1 + 5.8 * s, s, s), &gfx::fill(Rgba::hex(0x0A0A0A)));
}

/// The compact row's level meter (the owner, Run 16 §3.5): the value
/// boxes' dark well and ring, so at rest it reads as an empty meter and
/// never as a scroll bar; the level (`fill`, logical px) rises from the
/// bottom in the track's colour, over the ring's sides.
fn draw_compact_meter(canvas: &Canvas, well: vg::Rect, fill: f32, color: Rgba, s: f32) {
    canvas.draw_rect(well, &gfx::fill(BOX_WELL));
    gfx::ring(canvas, &gfx::rrect(well, 0.0), gfx::hairline(s), &gfx::fill(STROKE));
    if let Some(f) = compact_meter_fill(well, fill, s) {
        canvas.draw_rect(f, &gfx::fill(color));
    }
}

/// The lit part of a compact meter's `well` (device px) for a level of
/// `fill` logical px: from the bottom, never past the well; none at rest.
fn compact_meter_fill(well: vg::Rect, fill: f32, s: f32) -> Option<vg::Rect> {
    let fh = (fill * s).round().min(well.height());
    (fh > 0.0).then(|| vg::Rect::from_ltrb(well.left, well.bottom - fh, well.right, well.bottom))
}

/// The slider well: `#050505` with `inset 0 1px 0 #000` and `0 1px 0 #262626` below.
fn slider_track(canvas: &Canvas, t: vg::Rect, s: f32) {
    let hl = gfx::hairline(s);
    canvas.draw_rect(vg::Rect::from_xywh(t.left, t.bottom, t.width(), hl), &gfx::fill(Rgba::hex(0x262626)));
    canvas.draw_rect(t, &gfx::fill(Rgba::hex(0x050505)));
    canvas.draw_rect(vg::Rect::from_xywh(t.left, t.top, t.width(), hl), &gfx::fill(Rgba::black(1.0)));
}

/// A thumb: square, `#4A4A4A` border, `#5A5A5A → #2E2E2E`, a `#A0A0A0`
/// inner top line (8 × 12 on the pan, 12 × 8 on the fader).
fn slider_thumb(canvas: &Canvas, th: vg::Rect, s: f32, lift: f32) {
    let hl = gfx::hairline(s);
    canvas.draw_rect(th, &gfx::vgrad(th, Rgba::hex(0x5A5A5A).lighten(lift), Rgba::hex(0x2E2E2E).lighten(lift)));
    gfx::ring(canvas, &gfx::rrect(th, 0.0), hl, &gfx::fill(Rgba::hex(0x4A4A4A)));
    canvas.draw_rect(vg::Rect::from_xywh(th.left + hl, th.top + hl, th.width() - 2.0 * hl, hl), &gfx::fill(Rgba::hex(0xA0A0A0)));
}

/// The vertical volume meter-fader (polish 2 §3, column B): a 4 px well
/// from y 8, `row height − 32` long, the post-fader meter filling from the
/// bottom on the fader's dB scale (cool to hot, hot at 0 dB, never past the
/// thumb), and the 12 × 8 thumb at `(dB + 48) / 54` of the length. The view
/// is column B from the row's top to the dB value, so the thumb can be
/// grabbed at both ends.
pub struct VolumeFader {
    s: Signals,
    lane: usize,
    /// A drag: (press y, the value then).
    drag: Option<(f32, f32)>,
    hover: bool,
    wheel: crate::input::WheelSteps,
}

/// The "lane" of the Main track's fader (Batch 4a §7).
pub const MAIN: usize = usize::MAX;

impl VolumeFader {
    pub fn help() -> String {
        crate::help_words::volume()
    }
    pub const CLIP_HELP: &'static str = crate::help_words::CLIP_MARK;

    /// The pointer is on the top of the column beside the too-loud light's
    /// notch, which is the band of the row above (`row_edge::clip_mark_hit`).
    fn under_band(&self, cx: &EventContext) -> bool {
        let (x, y) = local_mouse(cx);
        let w = cx.bounds().w / cx.scale_factor();
        self.lane != MAIN && y < CLIP_HIT_H && !self.s.arrangement.with_untracked(|a| super::row_edge::clip_mark_hit(a, self.lane, x, w, y))
    }
    pub const MAIN_CLIP_HELP: &'static str = crate::help_words::MAIN_CLIP_MARK;
    pub fn main_help() -> String {
        crate::help_words::main_volume()
    }
    /// dB per wheel notch.
    pub(crate) const WHEEL_DB: f32 = 1.0;

    pub fn new(cx: &mut Context, s: Signals, lane: usize) -> Handle<'_, Self> {
        let shown = Cell::new((u16::MAX, 0u16));
        // `CARTWAVE_FROZEN_METERS=1` (dev): the meters don't follow the level
        // (the performance attribution in DESIGNPASS.md §6).
        let frozen = crate::dev::frozen_meters();
        Self { s, lane, drag: None, hover: false, wheel: Default::default() }
            .build(cx, |_| {})
            .class("fader")
            .width(Pixels(COL_B_W))
            // A memo: only a height change re-applies it (a scroll or zoom updates
            // the arrangement every frame; re-applying would relayout and redraw
            // eight faders as eight separate damage rects).
            .height(Memo::new(move |_| s.arrangement.with(|a| row::db_value_y(a.lanes.get(lane).map_or(crate::state::ROW_H_DEFAULT, |l| l.height)))).map(|h| Pixels(*h)))
            .bind(s.master_db, move |mut h| {
                if lane == MAIN {
                    h.needs_redraw();
                }
            })
            .bind(s.master_peak, move |mut h| {
                if lane == MAIN {
                    h.needs_redraw();
                }
            })
            .bind(s.meters, move |mut h| {
                let v = Self::state(&s, lane);
                if !frozen && shown.get() != v {
                    shown.set(v);
                    h.needs_redraw();
                }
            })
    }

    /// Whether the clip mark is lit (G8): the track's held peak, or Main's
    /// PEAK, over 0 dBFS.
    pub(crate) fn clipped(s: &Signals, lane: usize) -> bool {
        if lane == MAIN {
            return s.master_peak.get_untracked() > 1.0;
        }
        // Computed once per tick for every track (`Meters::clip`), not looked
        // up by id here: this runs in two bindings per track per frame.
        s.meters.with_untracked(|m| m.clip_at(lane))
    }

    /// (fill px ×4, thumb y ×4 with the clip mark in the top bit): what the
    /// view shows.
    pub(crate) fn state(s: &Signals, lane: usize) -> (u16, u16) {
        let (f, t) = Self::state_parts(s, lane);
        (f, t | if Self::clipped(s, lane) { 0x8000 } else { 0 })
    }

    fn state_parts(s: &Signals, lane: usize) -> (u16, u16) {
        if lane == MAIN {
            let db = s.master_db.get_untracked();
            let len = row::fader_len(crate::state::ROW_H_DEFAULT);
            let fill = crate::state::meter_fill(s.meters.with_untracked(|m| m.main), db, len);
            return ((fill * 4.0).round() as u16, (crate::state::fader_y(db, len) * 4.0).round() as u16);
        }
        let (db, h) = s.arrangement.with_untracked(|a| a.lanes.get(lane).map_or((0.0, crate::state::ROW_H_DEFAULT), |l| (l.vol_db, l.height)));
        // A compact row's meter is shorter than a fader (BA20).
        let len = if row::parts(h).full { row::fader_len(h) } else { row::compact_meter_len(h) };
        let muted = s.arrangement.with_untracked(|a| a.lanes.get(lane).is_some_and(|l| s.mute.with_untracked(|m| m.contains(l.id))));
        let level = if muted { 0.0 } else { s.meters.with_untracked(|m| m.level_of(lane)) };
        let fill = crate::state::meter_fill(level, db, len);
        ((fill * 4.0).round() as u16, (crate::state::fader_y(db, len) * 4.0).round() as u16)
    }

    fn db(&self) -> f32 {
        if self.lane == MAIN {
            return self.s.master_db.get_untracked();
        }
        self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).map_or(0.0, |l| l.vol_db))
    }

    /// The value change event: a track's volume, or the Main gain.
    fn set_event(&self, db: f32) -> AppEvent {
        if self.lane == MAIN {
            AppEvent::SetMasterDb(db)
        } else {
            AppEvent::SetLaneVolume(self.lane, db)
        }
    }

    fn len(&self) -> f32 {
        self.s.arrangement.with_untracked(|a| row::fader_len(a.lanes.get(self.lane).map_or(crate::state::ROW_H_DEFAULT, |l| l.height)))
    }

    /// The press point sets the value (the slider gesture the build had).
    fn set_from_y(&self, cx: &mut EventContext) {
        let y = local_mouse(cx).1 - row::FADER_TOP;
        let pos = 1.0 - y / self.len();
        cx.emit(self.set_event(crate::state::pos_to_db(pos)));
        cx.emit(AppEvent::SayValue(self.lane, false));
    }
}

impl View for VolumeFader {
    fn element(&self) -> Option<&'static str> {
        Some("fader")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        let lock = self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).and_then(|l| a.console(l, self.s.target.get_untracked())));
        event.map(|we, meta| match we {
            // Beside its notch, the top of the column is the band of the row
            // above (RS1): the row takes the press and says what it does.
            WindowEvent::MouseDown(MouseButton::Left) if self.under_band(cx) => {}
            WindowEvent::MouseMove(..) if self.drag.is_none() && self.under_band(cx) => {}
            WindowEvent::MouseEnter if self.under_band(cx) => {
                self.hover = true;
                cx.needs_redraw();
            }
            // The clip mark (G8): a press on it resets the held peak (locked
            // tracks too: it is a display, not a control).
            WindowEvent::MouseDown(MouseButton::Left) if local_mouse(cx).1 < CLIP_HIT_H => {
                cx.emit(if self.lane == MAIN { AppEvent::ResetPeak } else { AppEvent::ResetTrackPeak(self.lane) });
                meta.consume();
            }
            WindowEvent::MouseMove(..) if self.drag.is_none() && local_mouse(cx).1 < CLIP_HIT_H => {
                cx.emit(AppEvent::HoverHelp(if self.lane == MAIN { Self::MAIN_CLIP_HELP } else { Self::CLIP_HELP }.into()));
            }
            WindowEvent::MouseMove(..) if self.drag.is_none() && self.hover => {
                let help = match lock {
                    Some(c) => crate::tracks::channel_help(c),
                    None if self.lane == MAIN => Self::main_help(),
                    None => Self::help(),
                };
                cx.emit(AppEvent::HoverHelp(help));
            }
            // Its parameter's own menu, while overridden (manual 26.4).
            WindowEvent::MouseDown(MouseButton::Right) if crate::reenable::press(cx, &self.s, crate::reenable::owner_of(&self.s, self.lane), crate::reenable::volume_id(self.lane)) => meta.consume(),
            WindowEvent::MouseDown(MouseButton::Left) => {
                self.drag = Some((local_mouse(cx).1, self.db()));
                cx.emit(AppEvent::GestureBegin);
                cx.capture();
                // Delete now resets it (BA18).
                cx.focus();
                self.set_from_y(cx);
                meta.consume();
            }
            WindowEvent::KeyDown(code, key) if reset_key(*code, key.as_ref(), cx.modifiers()) => {
                reset_value(cx, self.lane, false);
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) if self.drag.is_some() => self.set_from_y(cx),
            WindowEvent::MouseUp(MouseButton::Left) if self.drag.is_some() => {
                self.drag = None;
                cx.release();
                cx.emit(AppEvent::GestureEnd);
                meta.consume();
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) if !cx.modifiers().alt() => {
                let steps = self.wheel.steps(crate::input::lines(we).1);
                if steps != 0 {
                    let db = self.db();
                    let base = if db == f32::NEG_INFINITY { crate::state::VOL_DB_FLOOR } else { db };
                    cx.emit(self.set_event((base + steps as f32 * Self::WHEEL_DB).min(crate::state::VOL_DB_MAX)));
                    cx.emit(AppEvent::SayValue(self.lane, false));
                    cx.emit(AppEvent::Commit);
                }
                meta.consume();
            }
            WindowEvent::MouseEnter => {
                self.hover = true;
                // Straight onto the too-loud light (the enter comes after the
                // move that found it): the light's line, not the fader's.
                let clip = local_mouse(cx).1 < CLIP_HIT_H;
                cx.emit(AppEvent::HoverHelp(match lock {
                    _ if clip && self.lane == MAIN => Self::MAIN_CLIP_HELP.into(),
                    _ if clip => Self::CLIP_HELP.into(),
                    Some(c) => crate::help_words::channel_volume(c),
                    None if self.lane == MAIN => Self::main_help(),
                    None => Self::help(),
                }));
                cx.needs_redraw();
            }
            WindowEvent::MouseLeave => {
                self.hover = false;
                cx.needs_redraw();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Rows);
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        let (fill4, thumb4) = Self::state_parts(&self.s, self.lane);
        let clipped = Self::clipped(&self.s, self.lane);
        let len = self.len();
        let left = (r.left + (COL_B_W - row::FADER_WELL_W) * 0.5 * s).round();
        let top = (r.top + row::FADER_TOP * s).round();
        let well = vg::Rect::from_xywh(left, top, (row::FADER_WELL_W * s).round(), (len * s).round());
        slider_track(canvas, well, s);
        let fill = fill4 as f32 / 4.0;
        if fill > 0.0 {
            // The pan grey (G8), from the bottom.
            let fh = (fill * s).round();
            canvas.draw_rect(vg::Rect::from_xywh(well.left, well.bottom - fh, well.width(), fh), &gfx::fill(METER_FILL));
        }
        // The clip mark (G8): above the well, white and glowing when lit.
        let mark = vg::Rect::from_xywh(well.left, (r.top + CLIP_Y * s).round(), well.width(), (CLIP_H * s).round());
        if clipped {
            canvas.draw_rect(mark, &glow_paint(CLIP_ON.with_alpha(0.6), CLIP_GLOW_R * s));
            canvas.draw_rect(mark, &gfx::fill(CLIP_ON));
        } else {
            canvas.draw_rect(mark, &gfx::fill(CLIP_OFF));
        }
        let cy = top + thumb4 as f32 / 4.0 * s;
        let th = vg::Rect::from_xywh(
            (left + (row::FADER_WELL_W - row::VTHUMB_W) * 0.5 * s).round(),
            (cy - row::VTHUMB_H * 0.5 * s).round(),
            row::VTHUMB_W * s,
            row::VTHUMB_H * s,
        );
        let lift = if self.hover || self.drag.is_some() { 0.08 } else { 0.0 };
        // Every track's fader works (phase A spec §2; K-08 marks it on a console track).
        slider_thumb(canvas, th, s, lift);
        // Batch 5: automated fader: the dot beside the clip mark.
        if let Some(over) = self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).and_then(|l| crate::automation::mark(a, crate::automation::AutoOwner::Track(l.id), "track.gain"))) {
            crate::automation::draw_mark(canvas, ((well.right + 5.0 * s).round(), (r.top + (CLIP_Y + CLIP_H * 0.5) * s).round()), s, over);
        }
    }
}

/// The pan slider (column A, polish 2 §3): a 56 × 4 well with a centre
/// tick, a fill from the centre and an 8 × 12 thumb. Editable and saved;
/// heard on studio tracks (Batch 4b). The row draws it; this view
/// takes the gestures (press and drag, the wheel) and is the well plus half
/// a thumb on each side.
pub struct PanSlider {
    s: Signals,
    lane: usize,
    drag: bool,
    wheel: crate::input::WheelSteps,
}

impl PanSlider {
    pub fn help() -> String {
        crate::help_words::pan()
    }
    pub const PAD: f32 = 4.0;

    pub fn new(cx: &mut Context, s: Signals, lane: usize) -> Handle<'_, Self> {
        Self { s, lane, drag: false, wheel: Default::default() }
            .build(cx, |_| {})
            .class("pan")
            .width(Pixels(COL_A_W + 2.0 * Self::PAD))
            .height(Pixels(row::HTHUMB_H))
    }

    fn set_from_x(&self, cx: &mut EventContext) {
        let x = local_mouse(cx).0 - Self::PAD - COL_A_W * 0.5;
        let v = (x / (COL_A_W * 0.5) * crate::state::PAN_MAX as f32).round();
        cx.emit(AppEvent::SetLanePan(self.lane, v.clamp(-50.0, 50.0) as i8));
        cx.emit(AppEvent::SayValue(self.lane, true));
    }
}

impl View for PanSlider {
    fn element(&self) -> Option<&'static str> {
        Some("pan")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            // Its parameter's own menu, while overridden (manual 26.4).
            WindowEvent::MouseDown(MouseButton::Right) if crate::reenable::press(cx, &self.s, crate::reenable::owner_of(&self.s, self.lane), "track.pan") => meta.consume(),
            WindowEvent::MouseDown(MouseButton::Left) => {
                self.drag = true;
                cx.emit(AppEvent::GestureBegin);
                cx.capture();
                cx.focus();
                self.set_from_x(cx);
                meta.consume();
            }
            WindowEvent::KeyDown(code, key) if reset_key(*code, key.as_ref(), cx.modifiers()) => {
                reset_value(cx, self.lane, true);
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) if self.drag => self.set_from_x(cx),
            WindowEvent::MouseUp(MouseButton::Left) if self.drag => {
                self.drag = false;
                cx.release();
                cx.emit(AppEvent::GestureEnd);
                meta.consume();
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) if !cx.modifiers().alt() => {
                let steps = self.wheel.steps(crate::input::lines(we).1);
                if steps != 0 {
                    let pan = self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).map_or(0, |l| l.pan)) as i32;
                    cx.emit(AppEvent::SetLanePan(self.lane, (pan + steps).clamp(-50, 50) as i8));
                    cx.emit(AppEvent::SayValue(self.lane, true));
                    cx.emit(AppEvent::Commit);
                }
                meta.consume();
            }
            WindowEvent::MouseEnter => cx.emit(AppEvent::HoverHelp(Self::help())),
            _ => {}
        });
    }

    fn draw(&self, _cx: &mut DrawContext, _canvas: &Canvas) {
        // Drawn by the row (one view repaints, not two).
    }
}

/// The pan slider with its well's top-left at (x, y) (device px).
fn draw_pan(canvas: &Canvas, x: f32, y: f32, pan: i8, s: f32) {
    let hl = gfx::hairline(s);
    let well = vg::Rect::from_xywh(x, y, (COL_A_W * s).round(), (row::PAN_WELL_H * s).round());
    slider_track(canvas, well, s);
    let half = COL_A_W * 0.5;
    let cx = x + (half * s).round();
    // The centre tick: 1 × 8 at 27.5 px (the mockup's half pixel, snapped).
    canvas.draw_rect(vg::Rect::from_xywh(cx, (y - 2.0 * s).round(), hl, 8.0 * s), &gfx::fill(Rgba::hex(0x4A4A4A)));
    let off = (pan as f32 / crate::state::PAN_MAX as f32 * half).round();
    if off != 0.0 {
        let (a, b) = if off < 0.0 { (cx + off * s, cx) } else { (cx, cx + off * s) };
        canvas.draw_rect(vg::Rect::from_ltrb(a.round(), well.top, b.round(), well.bottom), &gfx::fill(PAN_FILL));
    }
    let th = vg::Rect::from_xywh((cx + (off - row::HTHUMB_W * 0.5) * s).round(), (y + (row::PAN_WELL_H - row::HTHUMB_H) * 0.5 * s).round(), row::HTHUMB_W * s, row::HTHUMB_H * s);
    slider_thumb(canvas, th, s, 0.0);
}

/// Delete or Backspace with no modifier: the key that puts a pressed value
/// back to its default (BA18).
pub(crate) fn reset_key(code: Code, key: Option<&vizia::prelude::Key>, m: &Modifiers) -> bool {
    use vizia::prelude::Key as K;
    let plain = !crate::input::command(m) && !m.shift() && !m.alt();
    plain && (matches!(code, Code::Delete | Code::Backspace) || matches!(key, Some(K::Delete | K::Backspace)))
}

/// Puts a track's pan (C) or volume (0 dB), or Main's volume, back to its
/// default, as one undo step (BA18). Where Live has it: a value is reset
/// by pressing it, then Delete ("Return to Default", manual 42.6). The
/// differences from Live: Live also resets its pan control on a
/// double-click (manual 18.1) and starts typing a value with a digit key on
/// the pressed control (42.6); here a double-click on the number opens the
/// value field instead (the help line's promise, Run 14 §1.1), and
/// Backspace resets too (Live's Mac Delete key is that key).
pub(crate) fn reset_value(cx: &mut EventContext, lane: usize, pan: bool) {
    if lane == MAIN {
        cx.emit(AppEvent::SetMasterDb(0.0));
    } else if pan {
        cx.emit(AppEvent::SetLanePan(lane, 0));
        cx.emit(AppEvent::SayValue(lane, true));
    } else {
        cx.emit(AppEvent::SetLaneVolume(lane, 0.0));
        cx.emit(AppEvent::SayValue(lane, false));
    }
    cx.emit(AppEvent::Commit);
}

/// The compact row's value boxes (BA17): the well's black, a 1 px
/// hairline, the value's fill (#2E2E2E, so the #9A9A9A value on it keeps
/// 4.8:1) and, while automated, its mark in the top-right corner.
const BOX_WELL: Rgba = Rgba::hex(0x050505);
const BOX_FILL: Rgba = Rgba::hex(0x2E2E2E);
const BOX_HOVER: Rgba = Rgba::hex(0x4A4A4A);
/// The pan box's position mark (BA18): a 2 px bar under the number, inside
/// the 1 px ring, from the centre to the value, so it never crosses the
/// text (a full-height fill's edges cut "12L", "4R" in a 28 px box).
const PAN_MARK_H: f32 = 2.0;

/// The pan mark's top and bottom in a value box (logical px from its top).
pub(crate) fn pan_mark_rows() -> (f32, f32) {
    (row::C_H - 1.0 - PAN_MARK_H, row::C_H - 1.0)
}

/// What a value box's fill shows: the volume from the left (its fader
/// position, 0..1), the pan from the centre (−1..1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BoxFill {
    FromLeft(f32),
    FromCentre(f32),
}

impl BoxFill {
    /// The fill's span inside a box `w` wide (from, to; logical px, whole).
    pub fn span(self, w: f32) -> (f32, f32) {
        match self {
            BoxFill::FromLeft(p) => (0.0, (p.clamp(0.0, 1.0) * w).round()),
            BoxFill::FromCentre(p) => {
                let half = w * 0.5;
                let to = half + (p.clamp(-1.0, 1.0) * half).round();
                (half.min(to), half.max(to))
            }
        }
    }
}

/// A value box in device px (`TrackRow::draw`; its value is in the row's
/// text layer, drawn over it).
fn draw_value_box(canvas: &Canvas, b: vg::Rect, fill: BoxFill, mark: Option<bool>, s: f32) {
    let hl = gfx::hairline(s);
    let rr = gfx::rrect(b, RADIUS_KEY * s);
    canvas.draw_rrect(rr, &gfx::fill(BOX_WELL));
    let (a, z) = fill.span(b.width() / s);
    if let (BoxFill::FromCentre(_), true) = (fill, z > a) {
        let (t, u) = pan_mark_rows();
        canvas.draw_rect(vg::Rect::from_ltrb((b.left + a * s).round(), (b.top + t * s).round(), (b.left + z * s).round(), (b.top + u * s).round()), &gfx::fill(PAN_FILL));
    } else if z > a {
        canvas.save();
        canvas.clip_rrect(rr, None, Some(true));
        canvas.draw_rect(vg::Rect::from_ltrb((b.left + a * s).round(), b.top, (b.left + z * s).round(), b.bottom), &gfx::fill(BOX_FILL));
        canvas.restore();
    }
    gfx::ring(canvas, &rr, hl, &gfx::fill(STROKE));
    if let Some(over) = mark {
        crate::automation::draw_mark(canvas, ((b.right - 4.0 * s).round(), (b.top + 4.0 * s).round()), s, over);
    }
}

/// Which value a box holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxKind {
    Pan,
    Volume,
}

/// A compact row's pan or volume (BA17): the value in a box, as Live's and
/// Pro Tools' number boxes on a short track. The same control as the full
/// row's slider or fader: a drag changes it (the pan left and right, the
/// volume up and down: a press alone changes nothing), the wheel steps it
/// (1 dB, 1 pan step), a double-click types it, a right-click on an
/// overridden value opens its menu. The row draws the box; this view takes
/// the gestures and lights its edge under the pointer.
pub struct ValueBox {
    s: Signals,
    lane: usize,
    kind: BoxKind,
    /// A drag: (press x or y, the value's position then).
    drag: Option<(f32, f32)>,
    hover: bool,
    wheel: crate::input::WheelSteps,
}

impl ValueBox {
    /// Logical px for the whole range: the pan's 100 steps (1 px each) and
    /// the fader's 54 dB (0.5 dB per px).
    pub const PAN_SPAN: f32 = 100.0;
    pub const VOL_SPAN: f32 = 108.0;

    pub fn new(cx: &mut Context, s: Signals, lane: usize, kind: BoxKind) -> Handle<'_, Self> {
        let w = if kind == BoxKind::Pan { row::C_PAN_W } else { row::C_VOL_W };
        Self { s, lane, kind, drag: None, hover: false, wheel: Default::default() }
            .build(cx, |_| {})
            .class("value-box")
            .width(Pixels(w))
            .height(Pixels(row::C_H))
    }

    fn help(&self) -> String {
        match self.kind {
            BoxKind::Pan => crate::help_words::pan_box(),
            BoxKind::Volume => {
                let target = self.s.target.get_untracked();
                match self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).and_then(|l| a.console(l, target))) {
                    Some(c) => crate::help_words::channel_volume(c),
                    None => crate::help_words::volume_box(),
                }
            }
        }
    }

    /// Which value of which track (tests find a row's boxes by it).
    #[cfg(test)]
    pub(crate) fn what(&self) -> (BoxKind, usize) {
        (self.kind, self.lane)
    }

    /// The value's position: the pan −50..50, the volume's fader position 0..1.
    fn pos(&self) -> f32 {
        self.s.arrangement.with_untracked(|a| {
            a.lanes.get(self.lane).map_or(0.0, |l| match self.kind {
                BoxKind::Pan => l.pan as f32,
                BoxKind::Volume => crate::state::db_to_pos(l.vol_db),
            })
        })
    }

    /// A drag `d` logical px from the press (right or up is more).
    fn drag_to(&self, cx: &mut EventContext, from: f32, d: f32) {
        match self.kind {
            BoxKind::Pan => {
                let v = (from + d * f32::from(crate::state::PAN_MAX) * 2.0 / Self::PAN_SPAN).round();
                cx.emit(AppEvent::SetLanePan(self.lane, v.clamp(-50.0, 50.0) as i8));
                cx.emit(AppEvent::SayValue(self.lane, true));
            }
            BoxKind::Volume => {
                cx.emit(AppEvent::SetLaneVolume(self.lane, crate::state::pos_to_db(from + d / Self::VOL_SPAN)));
                cx.emit(AppEvent::SayValue(self.lane, false));
            }
        }
    }

    /// The drag's axis, in window logical px: x for the pan, −y for the volume.
    fn along(&self, cx: &EventContext) -> f32 {
        let sc = cx.scale_factor();
        match self.kind {
            BoxKind::Pan => cx.mouse().cursor_x / sc,
            BoxKind::Volume => -cx.mouse().cursor_y / sc,
        }
    }
}

impl View for ValueBox {
    fn element(&self) -> Option<&'static str> {
        Some("value-box")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        let id = match self.kind {
            BoxKind::Pan => "track.pan",
            BoxKind::Volume => crate::reenable::volume_id(self.lane),
        };
        event.map(|we, meta| match we {
            // Its parameter's own menu, while overridden (manual 26.4).
            WindowEvent::MouseDown(MouseButton::Right) if crate::reenable::press(cx, &self.s, crate::reenable::owner_of(&self.s, self.lane), id) => meta.consume(),
            WindowEvent::MouseDown(MouseButton::Left) => {
                self.drag = Some((self.along(cx), self.pos()));
                cx.emit(AppEvent::GestureBegin);
                cx.capture();
                cx.focus();
                cx.needs_redraw();
                meta.consume();
            }
            WindowEvent::KeyDown(code, key) if reset_key(*code, key.as_ref(), cx.modifiers()) => {
                reset_value(cx, self.lane, self.kind == BoxKind::Pan);
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) if self.drag.is_some() => {
                let (at, from) = self.drag.unwrap_or_default();
                let d = self.along(cx) - at;
                self.drag_to(cx, from, d);
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.drag.is_some() => {
                self.drag = None;
                cx.release();
                cx.emit(AppEvent::GestureEnd);
                cx.needs_redraw();
                meta.consume();
            }
            // The full row's gesture: double-click types the value.
            WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                cx.emit(AppEvent::OpenRename(match self.kind {
                    BoxKind::Pan => crate::edit::RenameTarget::Pan(self.lane),
                    BoxKind::Volume => crate::edit::RenameTarget::Volume(self.lane),
                }));
                meta.consume();
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) if !cx.modifiers().alt() => {
                let steps = self.wheel.steps(crate::input::lines(we).1);
                if steps != 0 {
                    let (lane, pan, db) = (self.lane, self.kind == BoxKind::Pan, self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).map_or(0.0, |l| l.vol_db)));
                    if pan {
                        cx.emit(AppEvent::SetLanePan(lane, (self.pos() as i32 + steps).clamp(-50, 50) as i8));
                    } else {
                        let base = if db == f32::NEG_INFINITY { crate::state::VOL_DB_FLOOR } else { db };
                        cx.emit(AppEvent::SetLaneVolume(lane, (base + steps as f32 * VolumeFader::WHEEL_DB).min(crate::state::VOL_DB_MAX)));
                    }
                    cx.emit(AppEvent::SayValue(lane, pan));
                    cx.emit(AppEvent::Commit);
                }
                meta.consume();
            }
            WindowEvent::MouseEnter => {
                self.hover = true;
                cx.emit(AppEvent::HoverHelp(self.help()));
                cx.needs_redraw();
            }
            WindowEvent::MouseLeave => {
                self.hover = false;
                cx.needs_redraw();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        // The row draws the box and its value; this lights its edge.
        if self.hover || self.drag.is_some() {
            let s = cx.scale_factor();
            let b = gfx::snap(cx.bounds().into());
            gfx::ring(canvas, &gfx::rrect(b, RADIUS_KEY * s), gfx::hairline(s), &gfx::fill(BOX_HOVER));
        }
    }
}

#[cfg(test)]
mod compact_row_tests {
    use super::*;

    /// The name keeps its band position on a full row; on a compact row its
    /// capitals centre on the line (BA17), at 24 px the row's middle (BA16).
    #[test]
    fn the_name_sits_in_the_band_or_on_the_line() {
        assert_eq!(name_top(crate::state::ROW_H_DEFAULT), NAME_TOP);
        assert_eq!(name_top(crate::state::ROW_H_MAX), NAME_TOP);
        for h in [24.0, 40.0, 48.0, 68.0] {
            assert_eq!(name_top(h) + NAME_INK_MID, row::LINE_MID, "{h}: on the line, whatever the height");
        }
        let h = crate::state::ROW_H_MIN;
        assert_eq!(name_top(h) + NAME_INK_MID, h * 0.5, "the smallest row: centred");
        assert!(name_top(h) >= 0.0);
    }

    /// BA17: a compact row's hover line names the control under the pointer,
    /// in plain words, and never one it doesn't show.
    #[test]
    fn compact_rows_explain_their_controls() {
        use crate::help_words as w;
        let l = HeaderLayout::default();
        let mid = |r: (f32, f32, f32, f32)| (r.0 + r.2 * 0.5, r.1 + r.3 * 0.5);
        // The full row is as it was.
        assert_eq!(row_help(&l, 72.0, l.col_b() + 20.0, 20.0, None), VolumeFader::help());
        assert_eq!(row_help(&l, 72.0, l.col_a() + 20.0, row::PAN_WELL_Y, None), PanSlider::help());
        assert_eq!(row_help(&l, 72.0, l.col_a() + 4.0, row::KEYS_Y + 4.0, None), w::MUTE);
        for h in [24.0, 40.0, 48.0, 68.0] {
            let at = |r| {
                let (x, y) = mid(r);
                row_help(&l, h, x, y, None)
            };
            assert_eq!(at(mute_key_rect(&l)), w::MUTE, "{h}");
            assert_eq!(at(solo_key_rect(&l)), w::solo(), "{h}");
            assert_eq!(at(pan_box_rect(&l)), w::pan_box(), "{h}");
            assert_eq!(at(vol_box_rect(&l)), w::volume_box(), "{h}");
            let (x, y) = mid(vol_box_rect(&l));
            assert_eq!(row_help(&l, h, x, y, Some(0)), w::channel_volume(0), "a console track's volume says what the export does");
            // Below the line, where the full row's pan and fader were: the track.
            if h >= 40.0 {
                assert!(row_help(&l, h, l.col_b() + 20.0, 30.0, None).starts_with("Track:"), "{h}");
            }
            assert!(row_help(&l, h, l.name_x() + 4.0, 12.0, None).starts_with("Track:"));
            assert!(!row_help(&l, h, l.name_x() + 4.0, 12.0, None).contains("taller"), "BA16's pointer to a taller row is gone");
            assert!(row_help(&l, h, x, h - 1.0, None).starts_with("Track height"), "the bottom edge still resizes");
        }
        for t in [w::pan_box(), w::volume_box()] {
            assert!(t.contains("drag") && t.contains("scroll") && t.contains("double-click to type"), "{t}");
        }
    }

    /// BA17: the compact line fits every header layout: its controls never
    /// overlap one another or the name, in the four orders and at both ends
    /// of the header's width, with a two-digit number column.
    #[test]
    fn the_compact_line_never_overlaps() {
        for (right, by_clips) in [(false, false), (false, true), (true, false), (true, true)] {
            for w in [crate::file::HEADER_W_MIN, crate::file::HEADER_W_MAX] {
                let l = HeaderLayout { w, right, by_clips, ..Default::default() }.with_tracks(64);
                let boxes = [mute_key_rect(&l), solo_key_rect(&l), pan_box_rect(&l), vol_box_rect(&l)];
                for k in 1..4 {
                    assert_eq!(boxes[k].0 - (boxes[k - 1].0 + boxes[k - 1].2), 4.0, "{right} {by_clips} {w}: 4 px apart");
                }
                let (n0, n1) = (l.name_x(), l.name_x() + l.name_w());
                let (c0, c1) = (boxes[0].0, boxes[3].0 + boxes[3].2);
                assert!(c0 >= n1 + 12.0 || c1 + 12.0 <= n0, "{right} {by_clips} {w}: clear of the name");
                assert!(c0 >= 0.0 && c1 <= l.row_w(), "inside the row");
                for b in boxes {
                    assert!(b.1 >= 4.0 && b.1 + b.3 + 4.0 <= crate::state::ROW_H_MIN, "inside the smallest row");
                }
            }
        }
    }

    /// The owner (BA17): a compact row's number is the size of the row: its
    /// capitals fill the row less 4 px above and below, as far as its column
    /// allows (the names never move), never over the full row's 40 px, and
    /// readable at 24 px.
    #[test]
    fn the_compact_number_is_the_size_of_the_row() {
        for (num_w, digits) in [(28.0, 1usize), (48.0, 2), (68.0, 3)] {
            let (cap_em, widest_em) = number_ems(digits);
            assert!(cap_em > 0.6 && cap_em < 0.8 && widest_em > 0.4 * digits as f32, "{cap_em} {widest_em}");
            let mut last = 0.0;
            for h in (24..72).step_by(4).map(|h| h as f32) {
                let px = compact_number_px(h, cap_em, widest_em, num_w);
                let cap = cap_em * px;
                assert!(px >= last, "it grows with the row: {h}");
                last = px;
                assert!(cap <= h - 8.0 + 0.01, "4 px above and below: {h} {cap}");
                assert!(widest_em * px <= num_w + 0.01, "inside its column: {num_w} {h}");
                assert!(px <= NUMBER_PX);
                if h == 24.0 {
                    assert!(cap >= 15.9 || widest_em * px >= num_w - 0.01, "{num_w}: fills the 24 px row: cap {cap}");
                    assert!(cap >= 11.0, "readable at 24 px: cap {cap}");
                }
            }
        }
        let (cap_em, widest_em) = number_ems(1);
        assert!(compact_number_px(24.0, cap_em, widest_em, 28.0) > NAME_PX, "bigger than the name");
    }

    /// BA18 (Run 14 §1.2): the pan box's mark sits under the number, so it
    /// never crosses "12L", "25R" or "4R": its top is at or below the
    /// text's baseline (digits and L / R have no descenders), its bottom
    /// inside the ring.
    #[test]
    fn the_pan_mark_never_crosses_the_number() {
        let vf = gfx::font(Face::SemiBold, VALUE_PX);
        let base = gfx::css_baseline(&vf, (row::C_H - row::VALUE_LINE) * 0.5, row::VALUE_LINE).round();
        let (top, bottom) = pan_mark_rows();
        assert!(top >= base, "under the text: mark {top}, baseline {base}");
        assert!(bottom <= row::C_H - 1.0 && bottom > top, "inside the ring: {top}..{bottom}");
    }

    /// The boxes' fill: the volume from the left by its fader position, the
    /// pan from the centre; empty at −inf and at C.
    #[test]
    fn value_boxes_fill_by_their_value() {
        let w = row::C_VOL_W;
        assert_eq!(BoxFill::FromLeft(crate::state::db_to_pos(f32::NEG_INFINITY)).span(w), (0.0, 0.0));
        assert_eq!(BoxFill::FromLeft(crate::state::db_to_pos(crate::state::VOL_DB_MAX)).span(w), (0.0, w));
        assert_eq!(BoxFill::FromLeft(crate::state::db_to_pos(0.0)).span(w), (0.0, 36.0), "0 dB: 48/54 of 40");
        let w = row::C_PAN_W;
        assert_eq!(BoxFill::FromCentre(0.0).span(w), (14.0, 14.0));
        assert_eq!(BoxFill::FromCentre(-1.0).span(w), (0.0, 14.0));
        assert_eq!(BoxFill::FromCentre(0.5).span(w), (14.0, 21.0));
        // The value on the fill keeps 4.5:1 (#9A9A9A on #2E2E2E), as on the well.
        let lum = |c: u8| {
            let v = c as f32 / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        let ratio = |a: u8, b: u8| (lum(a.max(b)) + 0.05) / (lum(a.min(b)) + 0.05);
        assert!(ratio(0x9A, 0x2E) >= 4.5 && ratio(0x9A, 0x05) >= 4.5 && ratio(0x80, 0x0A) >= 4.5, "values and the small number");
        assert_eq!((VALUE_INK, BOX_FILL, BOX_WELL, SMALL_NUMBER_INK), (Rgba::hex(0x9A9A9A), Rgba::hex(0x2E2E2E), Rgba::hex(0x050505), Rgba::hex(0x808080)));
    }

    /// A row's text layer as RGBA pixels (`render_row_text`, scale 1).
    fn row_pixels(l: &HeaderLayout, h: f32, warn: bool, name: &str) -> (Vec<u8>, usize) {
        let w = l.row_w() as i32;
        let k = RowTextKey {
            selected: false,
            name: name.into(),
            badge: ("PULSE", false, warn),
            inst: None,
            pan: "C".into(),
            db: "0.0 dB".into(),
            layout: (l.w as i32, l.right, l.by_clips, l.num_w as i32),
            w,
            h: h as i32,
            s: 100,
        };
        let img = render_row_text(15, &k, l, h, 1.0).expect("rendered");
        let info = vg::ImageInfo::new((w, h as i32), vg::ColorType::RGBA8888, vg::AlphaType::Premul, None);
        let mut px = vec![0u8; (w * h as i32 * 4) as usize];
        assert!(img.read_pixels(&info, &mut px, (w * 4) as usize, (0, 0), vg::image::CachingHint::Allow));
        (px, w as usize)
    }

    /// The amber of the warning mark (#F0A23A), counted in a box.
    fn amber_in(px: &[u8], w: usize, r: (f32, f32, f32, f32)) -> usize {
        px.chunks(4)
            .enumerate()
            .filter(|(i, p)| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3 && p[3] > 0 && p[0] > 200 && (130..190).contains(&p[1]) && p[2] < 100
            })
            .count()
    }

    /// AR-90: at every row height, a marked track shows the amber mark on
    /// its name's line (the basics check reads that line), and only there.
    #[test]
    fn a_marked_track_shows_its_mark_on_the_name_line() {
        let l = HeaderLayout::default().with_tracks(22);
        for h in [24.0, 40.0, 48.0, 56.0, 72.0, 96.0] {
            let (marked, w) = row_pixels(&l, h, true, "Pulse 3");
            let caps = name_top(h) + NAME_INK_MID;
            let line = (0.0, caps - 12.0, l.row_w(), 24.0);
            let all = (0.0, 0.0, l.row_w(), h);
            let on_line = amber_in(&marked, w, line);
            assert!(on_line >= 10, "{h} px: {on_line} amber px on the name's line");
            assert_eq!(amber_in(&marked, w, all), on_line, "{h} px: amber elsewhere on the row (the badge's ring or mark)");
        }
    }

    /// AR-90 (BA20, the owner 2026-12-06c-2): the checker's warning mark
    /// sits right after the track name, on compact and full rows alike: 4 px
    /// after the name (its "…" where cut), centred on the name's capitals,
    /// inside the name column; the badge carries no amber (no ring, no mark:
    /// one sign a track). Its hover line says what the checker found.
    #[test]
    fn the_warning_mark_sits_right_after_the_name() {
        let face = gfx::font(Face::SemiBold, NAME_PX);
        for (right, by_clips) in [(false, false), (false, true), (true, false), (true, true)] {
            let l = HeaderLayout { right, by_clips, ..Default::default() }.with_tracks(22);
            let (n0, n1) = (l.name_x(), l.name_x() + l.name_w());
            for name in ["Pulse 3", "Pulse 16", "A very long track name that never fits the column"] {
                let nw = gfx::fitted_width(name, name_room(&l, true), &face);
                for h in [24.0, 28.0, 36.0, 44.0, 48.0, 56.0, 68.0, 72.0, 96.0] {
                    let m = warn_mark_rect(&l, h, nw);
                    assert_eq!(m.0 - (n0 + nw), row::C_WARN_GAP, "{h} {name}: 4 px after the name");
                    assert!(m.0 + m.2 <= n1, "{right} {by_clips} {h} {name}: inside the name column: {m:?}");
                    let caps = name_top(h) + NAME_INK_MID;
                    assert_eq!(m.1 + m.3 * 0.5, caps, "{h}: centred on the name's capitals");
                    let (plain, w) = row_pixels(&l, h, false, name);
                    let (marked, _) = row_pixels(&l, h, true, name);
                    let line = (0.0, caps - 12.0, l.row_w(), 24.0);
                    assert_eq!(amber_in(&plain, w, line), 0, "{h}: no mark without a warning");
                    let slot = (m.0 - 1.0, m.1 - 1.0, m.2 + 2.0, m.3 + 2.0);
                    let found = amber_in(&marked, w, slot);
                    assert!(found >= 10, "{right} {by_clips} {h} {name}: the mark: {found} amber px");
                    assert_eq!(amber_in(&marked, w, line), found, "{h} {name}: only there on the name's line");
                    // Nothing of the name in the 4 px before the mark.
                    let gap = (m.0 - row::C_WARN_GAP + 1.0, m.1, row::C_WARN_GAP - 1.0, m.3);
                    let ink = marked.chunks(4).enumerate().filter(|(i, p)| {
                        let (x, y) = ((i % w) as f32, (i / w) as f32);
                        x >= gap.0 && x < gap.0 + gap.2 && y >= gap.1 && y < gap.1 + gap.3 && p[3] > 40
                    });
                    assert_eq!(ink.count(), 0, "{right} {by_clips} {h} {name}: air between the name and the mark");
                    assert!(on_warn_mark(&l, h, name, m.0 + 4.0, m.1 + 4.0) && !on_warn_mark(&l, h, name, m.0 - 8.0, m.1 + 4.0));
                    if row::parts(h).badge {
                        // The badge carries no amber at all: the ⚠ after the
                        // name is the track's one sign.
                        let b = badge_rect(&l, &("PULSE", false, true), row::badge_up(h), 1.0);
                        let all = (b.left, b.top, b.width(), b.height());
                        assert_eq!(amber_in(&marked, w, all), 0, "{h}: the badge has no amber ring or mark");
                        assert_eq!(b.width(), badge_rect(&l, &("PULSE", false, false), row::badge_up(h), 1.0).width(), "{h}: the badge keeps its width");
                    }
                }
            }
        }
        let t = crate::help_words::track_warning(&["\"Pulse 16\" has no channel.".into(), "two".into()]);
        assert!(t.starts_with('\u{26A0}') && t.contains("\"Pulse 16\" has no channel.") && t.contains("(+1)") && t.contains("status bar"), "{t}");
        assert!(crate::help_words::track_warning(&[]).contains("NES"));
    }

    /// BA19 item 8: a compact row's level meter, 4 px after the volume box,
    /// 4 px from the row's top and bottom, inside the row and clear of the
    /// name in every order; on the 4 px grid; its hover line says what it is.
    #[test]
    fn compact_rows_have_a_level_meter() {
        for (right, by_clips) in [(false, false), (false, true), (true, false), (true, true)] {
            for w in [crate::file::HEADER_W_MIN, crate::file::HEADER_W_MAX] {
                let l = HeaderLayout { w, right, by_clips, ..Default::default() }.with_tracks(64);
                for h in [24.0, 40.0, 68.0] {
                    let m = compact_meter_rect(&l, h);
                    let v = vol_box_rect(&l);
                    assert_eq!(m.0 - (v.0 + v.2), 4.0, "4 px after the volume box");
                    assert_eq!((m.1, m.2, m.1 + m.3), (4.0, 4.0, h - 4.0), "{h}");
                    assert!(m.0 >= 0.0 && m.0 + m.2 <= l.row_w(), "{right} {by_clips} {w}: inside the row");
                    let (n0, n1) = (l.name_x(), l.name_x() + l.name_w());
                    assert!(m.0 >= n1 + 4.0 || m.0 + m.2 + 4.0 <= n0, "{right} {by_clips} {w}: clear of the name");
                    let (x, y) = (m.0 + 2.0, m.1 + m.3 * 0.5);
                    assert_eq!(row_help(&l, h, x, y, None), crate::help_words::COMPACT_METER);
                }
            }
        }
        // The full row's meter rule on the shorter well: post-fader, never
        // past the fader's position.
        let len = row::compact_meter_len(24.0);
        assert_eq!(len, 16.0);
        assert!(crate::state::meter_fill(0.5, 0.0, len) > 0.0);
        assert!(crate::state::meter_fill(1.0, -24.0, len) <= len - crate::state::fader_y(-24.0, len));
        assert_eq!(crate::state::meter_fill(0.0, 0.0, len), 0.0);
    }

    /// The owner's call (Run 16 §3.5): the compact meter fills from the
    /// bottom in the track's colour inside a dark well (the value boxes'
    /// `BOX_WELL` and `STROKE` ring), and at rest shows the empty well.
    #[test]
    fn the_compact_meter_fills_in_the_track_colour_inside_a_dark_well() {
        let colour = Rgba::hex(0x4FA8E0);
        let is = |p: &[u8], c: u32| p[0] as u32 == c >> 16 & 0xFF && p[1] as u32 == c >> 8 & 0xFF && p[2] as u32 == c & 0xFF;
        for s in [1.0f32, 1.5, 2.0] {
            let (w, h) = ((12.0 * s).round() as i32, (24.0 * s).round() as i32);
            let well = vg::Rect::from_ltrb((4.0 * s).round(), (4.0 * s).round(), (8.0 * s).round(), (20.0 * s).round());
            let (cx, wh) = ((well.center_x()) as usize, well.height() as usize);
            for fill in [0.0f32, 1.0, 4.0, 8.0, 16.0, 40.0] {
                let mut surface = vg::surfaces::raster_n32_premul((w, h)).expect("surface");
                surface.canvas().draw_rect(vg::Rect::from_wh(w as f32, h as f32), &gfx::fill(BG_0));
                draw_compact_meter(surface.canvas(), well, fill, colour, s);
                let info = vg::ImageInfo::new((w, h), vg::ColorType::RGBA8888, vg::AlphaType::Premul, None);
                let mut px = vec![0u8; (w * h * 4) as usize];
                assert!(surface.image_snapshot().read_pixels(&info, &mut px, (w * 4) as usize, (0, 0), vg::image::CachingHint::Allow));
                let at = |x: usize, y: usize| &px[(y * w as usize + x) * 4..][..4];
                // The column through the well's centre, top to bottom.
                let lit = (well.top as usize..well.bottom as usize).filter(|&y| is(at(cx, y), 0x4FA8E0)).count();
                let want = ((fill * s).round() as usize).min(wh);
                assert_eq!(lit, want, "{s} {fill}: the lit height");
                // Lit from the bottom up, contiguous.
                assert!((0..lit).all(|i| is(at(cx, well.bottom as usize - 1 - i), 0x4FA8E0)), "{s} {fill}: from the bottom");
                if lit < wh {
                    // The rest is the dark well inside its ring.
                    let top_inside = well.top as usize + gfx::hairline(s) as usize;
                    assert!(is(at(cx, top_inside), 0x050505), "{s} {fill}: a dark well");
                    assert!(is(at(cx, well.top as usize), 0x323232), "{s} {fill}: its ring");
                }
                // Nothing outside the well.
                assert!(is(at(well.left as usize - 1, well.bottom as usize - 1), 0x0A0A0A) && is(at(well.right as usize, well.bottom as usize - 1), 0x0A0A0A));
            }
        }
        // The fill rect itself: none at rest, never past the well.
        let well = vg::Rect::from_ltrb(0.0, 0.0, 4.0, 16.0);
        assert!(compact_meter_fill(well, 0.0, 1.0).is_none());
        assert!(compact_meter_fill(well, 0.2, 1.0).is_none());
        assert_eq!(compact_meter_fill(well, 4.0, 1.0), Some(vg::Rect::from_ltrb(0.0, 12.0, 4.0, 16.0)));
        assert_eq!(compact_meter_fill(well, 99.0, 1.0), Some(well));
    }

    /// AR-93 (BA19 item 7, the owner 2026-12-06c-2): the track number has
    /// one grey ink at every height (the full row's was near-black, so next
    /// to compact rows it read as dimmed, a state it doesn't have), readable
    /// on the row (4.5:1).
    #[test]
    fn the_track_number_has_one_ink() {
        assert_eq!(NUMBER_INK, SMALL_NUMBER_INK);
        let l = HeaderLayout::default();
        // The number's brightest pixel at each of AR-93's heights.
        let brightest = |h: f32| {
            let (px, w) = row_pixels(&l, h, false, "");
            let col = (l.number_x(), 0.0, l.num_w, h);
            px.chunks(4)
                .enumerate()
                .filter(|(i, _)| {
                    let (x, y) = ((i % w) as f32, (i / w) as f32);
                    x >= col.0 && x < col.0 + col.2 && y < col.3
                })
                .map(|(_, p)| p[0])
                .max()
                .unwrap_or(0)
        };
        let inks: Vec<u8> = [24.0, 40.0, 56.0, 72.0, 96.0].map(brightest).to_vec();
        assert!(inks.iter().all(|&i| i == inks[0]), "the same ink at every height: {inks:?}");
        assert!(inks[0] >= 0x7E, "readable: {inks:?}");
    }
}

#[cfg(test)]
mod menu_key_tests {
    use super::next_row;
    use crate::shortcuts::Action as A;
    use crate::state::MenuItem;

    /// MN-09 (BA21): ↓/↑ light the enabled rows in turn, past separators
    /// and dimmed rows, and wrap round.
    #[test]
    fn the_arrows_skip_separators_and_dimmed_rows() {
        let items = vec![MenuItem::cmd(A::Copy), MenuItem::sep(), MenuItem::cmd(A::Paste).off_if(true, "empty"), MenuItem::cmd(A::Delete)];
        assert_eq!(next_row(&items, None, 1), Some(0));
        assert_eq!(next_row(&items, Some(0), 1), Some(3));
        assert_eq!(next_row(&items, Some(3), 1), Some(0), "wraps");
        assert_eq!(next_row(&items, None, -1), Some(3));
        assert_eq!(next_row(&items, Some(3), -1), Some(0));
        assert_eq!(next_row(&[MenuItem::sep()], None, 1), None);
    }
}
