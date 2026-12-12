//! The Main track (BATCH4A_PROMPT.md §7): pinned at the bottom of the track
//! list, above the status bar; it never scrolls, the tracks scroll above it.
//! The reference puts the Main track at "the bottom end of the Arrangement
//! View" (Live 12 manual, ch. 18 Mixing, §18.4 Return Tracks and the Main
//! track); that it stays put while the tracks scroll is ours (the manual
//! doesn't say).
//!
//! The header: a black strip (the `main_strip` recipe; black is reserved for
//! Main), no number and no M/S, the name "Main", an OUT badge with the output
//! device, PEAK (the sample peak since the last reset, held; a click resets
//! it) and the master fader (the tracks' dB meter-fader, −inf … +6 dB). It
//! follows the header layouts (side, strip order, width): every position
//! comes from `HeaderLayout`. The lane: darker (`#0D0D0D`), the grid and
//! the playhead only. In Automation Mode Main's automation lanes (its gain,
//! the song's tempo) are below the row, as a track's (manual 26.5.2, 26.9.1).
//!
//! DC4: a click on the header (not on PEAK or the fader) shows Main's
//! device chain in the device panel (Live 23.1: a selected track's devices;
//! Main's are audio effects only) and lifts the header as a selected
//! track's; a new selection shows the track again (`views::chain`). An
//! audio effect dragged from the browser onto the header or the lane goes
//! on Main (the row lights; anything else dims it).

use std::cell::RefCell;

use vizia::prelude::*;
use vizia::vg;

use super::chrome::{VolumeFader, MAIN};
use super::gfx::{self, Face};
use super::lane_grid::{self, Line, MainLines};
use crate::theme::palette;
use crate::theme::tokens::*;
use crate::{AppEvent, Signals};

/// The Main row: 72 px plus its 1 px divider on top (the lanes are 73 px
/// shorter).
pub const MAIN_ROW_H: f32 = 72.0;
pub const MAIN_DIVIDER: Rgba = Rgba::hex(0x2E2E2E);
pub const MAIN_LANE: Rgba = Rgba::hex(0x0D0D0D);
/// The Main row's total height (divider + row).
pub const MAIN_TOTAL_H: f32 = MAIN_ROW_H + 1.0;
/// From one of Main's automation lanes to the next: a row and its hairline.
pub const MAIN_LANE_PITCH: f32 = MAIN_ROW_H + crate::state::ROW_HAIRLINE;

/// Everything pinned at the bottom: the row, and in Automation Mode Main's
/// lanes below it.
pub fn total_h(a: &crate::state::Arrangement) -> f32 {
    MAIN_TOTAL_H + MAIN_LANE_PITCH * a.main_lane_count() as f32
}

const NAME_PX: f32 = 14.0;
/// "Main" on the tracks' name line: its capitals' middle at y 22 (AL1).
pub const NAME_MID: f32 = super::header_layout::row::KEYS_Y + crate::theme::tokens::KEY_SIZE * 0.5;
const BADGE_Y: f32 = 40.0;
const BADGE_H: f32 = 18.0;
const BADGE_PAD: f32 = 4.0;
const BADGE_PX: f32 = 11.0;
const BADGE_BASELINE: f32 = 53.0;
const DEVICE_INK: Rgba = Rgba::hex(0x808080);
const LABEL_PX: f32 = 10.0;
const LABEL_INK: Rgba = Rgba::hex(0x808080);
/// The `main-track` board (Batch 4b §3.2, G5): PEAK is a two-line block
/// centred in column A, both lines Inter 600 10/12, 4 px apart, the block
/// centred in the 72 px row (tops 22 and 38); the value in `#9A9A9A`.
const VALUE_PX: f32 = 10.0;
const VALUE_INK: Rgba = Rgba::hex(0x9A9A9A);
const PEAK_LABEL_Y: f32 = 22.0;
const PEAK_VALUE_Y: f32 = 38.0;
const PEAK_LINE: f32 = 12.0;
/// The OUT badge's speaker glyph (the board's 10 × 10 SVG, drawn as paths)
/// and its gap to the text.
const SPEAKER_W: f32 = 10.0;
const BADGE_ICON_GAP: f32 = 4.0;
/// The lane: bar lines only, `#222222` (the board's lane has no beat lines).
const MAIN_GRID: Rgba = Rgba::hex(0x222222);
/// The shadow the Main row casts on the tracks above it: the board's
/// `box-shadow: 0 -6px 8px -4px rgba(0,0,0,.6)`, drawn in a 12 px band above
/// the row (its reach).
const SHADOW_H: f32 = 12.0;
const SHADOW_DY: f32 = -6.0;
const SHADOW_BLUR: f32 = 8.0;
const SHADOW_SPREAD: f32 = -4.0;
const SHADOW_A: f32 = 0.6;

/// The peak as text: dBFS with one decimal and "dB" ("−1.2 dB", the boards'
/// PEAK readouts), "+3.2 dB" over full scale, "−inf" at silence.
/// Below this a held peak reads "−inf": a decaying filter tail leaves values like 1e-40
/// (−792 dB) after the music stops (B4B-D29). −120 dB is under 24-bit's floor.
pub const PEAK_FLOOR: f32 = 1e-6;

pub fn peak_text(peak: f32) -> String {
    if peak < PEAK_FLOOR {
        "\u{2212}inf".into()
    } else {
        let db = ((20.0 * peak.log10()) * 10.0).round() / 10.0;
        let t = if db > 0.0 { format!("+{db:.1} dB") } else { format!("{db:.1} dB") };
        t.replace('-', "\u{2212}")
    }
}

/// The speaker glyph at `o` (its 10 × 10 box): the board's
/// `M1 3.5H3L6 1V9L3 6.5H1Z` filled and the arc `M7.5 3.2a2.5 2.5 0 0 1 0 3.6`
/// stroked at 1 px.
pub fn draw_speaker(canvas: &Canvas, o: (f32, f32), s: f32, ink: Rgba) {
    canvas.draw_path(&gfx::svg_path("M1 3.5H3L6 1V9L3 6.5H1Z", o, s), &gfx::fill(ink));
    canvas.draw_path(&gfx::svg_path("M7.5 3.2a2.5 2.5 0 0 1 0 3.6", o, s), &gfx::stroke(ink, s));
}

pub struct MainHeader {
    s: Signals,
    text: RefCell<Option<(String, vg::Image)>>,
}

impl MainHeader {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        Self { s, text: RefCell::new(None) }
            .build(cx, move |cx| {
                VolumeFader::new(cx, s, MAIN)
                    .position_type(PositionType::Absolute)
                    .left(s.header.map(|l| Pixels(l.col_b())))
                    .top(Pixels(1.0));
            })
            .class("main-header")
            .height(Pixels(MAIN_TOTAL_H))
            .bind(s.master_peak, |mut h| h.needs_redraw())
            .bind(s.master_db, |mut h| h.needs_redraw())
            .bind(s.out_device, |mut h| h.needs_redraw())
            .bind(s.header, |mut h| h.needs_redraw())
            .bind(super::chain::main_signal(), |mut h| h.needs_redraw())
            .bind(s.drag_preset, |mut h| h.needs_redraw())
    }

    /// The PEAK block's box (logical, row-relative): a click resets it.
    fn peak_rect(&self) -> (f32, f32, f32, f32) {
        let l = self.s.header.get_untracked();
        (l.col_a(), 1.0 + PEAK_LABEL_Y - 2.0, 56.0, PEAK_VALUE_Y + PEAK_LINE - PEAK_LABEL_Y + 4.0)
    }
}

/// It goes (the mixer view): its place is no drop target any more (DCF2).
impl Drop for MainHeader {
    fn drop(&mut self) {
        super::browser::forget_main_row(0);
    }
}

impl View for MainHeader {
    fn element(&self) -> Option<&'static str> {
        Some("main-header")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            // Over its fader the fader explains itself (Main volume).
            WindowEvent::MouseMove(..) if cx.hovered() == cx.current() => {
                let (x, y) = local(cx);
                let r = self.peak_rect();
                let on = x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3;
                cx.emit(AppEvent::HoverHelp(
                    if on { crate::help_words::MAIN_PEAK } else { crate::help_words::MAIN }.into(),
                ));
            }
            WindowEvent::MouseDown(MouseButton::Left) => {
                let (x, y) = local(cx);
                let r = self.peak_rect();
                if x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3 {
                    cx.emit(AppEvent::ResetPeak);
                } else {
                    // DC4: Main's device chain in the device panel.
                    super::chain::show_main(&self.s);
                    cx.emit(AppEvent::ShowDevice);
                }
                meta.consume();
            }
            // Into its fader: the fader's line stays.
            WindowEvent::MouseLeave if !cx.bounds().contains_point(cx.mouse().cursor_x, cx.mouse().cursor_y) => cx.emit(AppEvent::HoverHelp(String::new())),
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Rows);
        let b = cx.bounds();
        let s = cx.scale_factor();
        let r = gfx::snap(b.into());
        let lay = self.s.header.get_untracked();
        // The whole header (divider, body, the black strip, name, badge,
        // PEAK and the dB value) is one image per content, layout and scale
        // (Batch 4b §3.1, the way track rows cache theirs): while playing,
        // the meter beside it redraws and this is one blit.
        let device = self.s.out_device.get_untracked();
        let peak = peak_text(self.s.master_peak.get_untracked());
        let db = crate::state::format_db(self.s.master_db.get_untracked());
        let key = format!("{db}|{device}\u{1}{peak}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}\u{1}{}", lay.w, lay.right, lay.by_clips, lay.num_w, r.width(), r.height(), (s * 100.0).round());
        let mut text = self.text.borrow_mut();
        if text.as_ref().is_none_or(|(k, _)| *k != key) {
            *text = render_header(&lay, &device, &peak, &db, r.width(), r.height(), s).map(|img| (key, img));
        }
        if let Some((_, img)) = text.as_ref() {
            canvas.draw_image(img, (r.left, r.top), None);
        }
        // DC4: selected (its chain in the device panel), a drop target.
        let body = vg::Rect::from_ltrb(r.left, r.top + gfx::hairline(s), r.right, r.bottom);
        if super::chain::main_shown() {
            canvas.draw_rect(body, &gfx::fill(Rgba::white(HEADER_SELECTED)));
        }
        super::browser::register_main_row(0, b);
        draw_drop(&self.s, canvas, body, s);
    }
}

/// While the browser drags something: Main lit when an audio effect would
/// land on it, dimmed for anything it can't take (as a track row, DC4).
fn draw_drop(s: &Signals, canvas: &Canvas, body: vg::Rect, k: f32) {
    if let Some((fits, target)) = super::browser::main_drag_state(s) {
        if !fits {
            canvas.draw_rect(body, &gfx::fill(Rgba::black(0.62)));
        } else if target {
            canvas.draw_rect(body, &gfx::fill(Rgba::white(0.05)));
            gfx::ring(canvas, &gfx::rrect(body, 0.0), 2.0 * k, &gfx::fill(NEUTRAL_HI.with_alpha(0.8)));
        }
    }
}

/// The Main header as an image `w` × `h` device px: the divider on top,
/// the body, the black strip (`main_strip`: black → #1C1C1C → #363636
/// across, a #4A4A4A highlight on its outer edge, a 6% inner glow), then the
/// text (`render_text`).
fn render_header(l: &super::header_layout::HeaderLayout, device: &str, peak: &str, db: &str, w: f32, h: f32, s: f32) -> Option<vg::Image> {
    let (wi, hi) = (w.round().max(1.0) as i32, h.round().max(1.0) as i32);
    let mut surface = vg::surfaces::raster_n32_premul((wi, hi))?;
    let canvas = surface.canvas();
    canvas.clear(vg::Color::TRANSPARENT);
    let r = vg::Rect::from_xywh(0.0, 0.0, wi as f32, hi as f32);
    let hl = gfx::hairline(s);
    canvas.draw_rect(vg::Rect::from_xywh(r.left, r.top, r.width(), hl), &gfx::fill(MAIN_DIVIDER));
    let body = vg::Rect::from_ltrb(r.left, r.top + hl, r.right, r.bottom);
    canvas.draw_rect(body, &gfx::fill(BG_0));
    let sx = (r.left + l.strip_x() * s).round();
    let strip = vg::Rect::from_ltrb(sx, body.top, (sx + 16.0 * s).round(), body.bottom);
    let m = palette::main_strip();
    let (a, z) = if l.spill_right() { ((strip.left, strip.top), (strip.right, strip.top)) } else { ((strip.right, strip.top), (strip.left, strip.top)) };
    canvas.draw_rect(strip, &gfx::shaded(gfx::linear(a, z, &m.fill, Some(&[0.0, 0.5, 1.0]))));
    let edge_x = if l.spill_right() { strip.left } else { strip.right - hl };
    canvas.draw_rect(vg::Rect::from_xywh(edge_x, strip.top, hl, strip.height()), &gfx::fill(m.edge));
    gfx::ring(canvas, &gfx::rrect(strip.with_inset((hl, hl)), 0.0), hl, &gfx::fill(Rgba::white(m.glow)));
    if let Some(t) = render_text(l, device, peak, db, w, h, s) {
        canvas.draw_image(&t, (0.0, 0.0), None);
    }
    Some(surface.image_snapshot())
}

/// "Main"'s baseline (device px below the header's top line) and its
/// capital height (AL1).
pub fn name_base(s: f32) -> f32 {
    (NAME_MID * s + name_cap(s) * 0.5).round()
}

pub fn name_cap(s: f32) -> f32 {
    gfx::font(Face::SemiBold, NAME_PX * s).metrics().1.cap_height
}

fn render_text(l: &super::header_layout::HeaderLayout, device: &str, peak: &str, db: &str, w: f32, h: f32, s: f32) -> Option<vg::Image> {
    let mut surface = vg::surfaces::raster_n32_premul((w.round().max(1.0) as i32, h.round().max(1.0) as i32))?;
    let canvas = surface.canvas();
    canvas.clear(vg::Color::TRANSPARENT);
    let hl = gfx::hairline(s);
    let top = hl;
    // "Main" where a track's name is.
    let f = gfx::font(Face::SemiBold, NAME_PX * s);
    let base = top + name_base(s);
    gfx::draw_text_clipped(canvas, "Main", (l.name_x() * s).round(), base, l.name_w() * s, &f, TEXT_HI);
    // The OUT badge (a speaker glyph, then "OUT": the board) and the device
    // name after it.
    let bf = gfx::font(Face::SemiBold, BADGE_PX * s);
    let bw = gfx::text_width(&bf, "OUT") + (2.0 + 2.0 * BADGE_PAD + SPEAKER_W + BADGE_ICON_GAP) * s;
    let badge = vg::Rect::from_xywh((l.name_x() * s).round(), (top + BADGE_Y * s).round(), bw.round(), BADGE_H * s);
    gfx::ring(canvas, &gfx::rrect(badge, RADIUS_KEY * s), hl, &gfx::fill(STROKE));
    let bb = (top + BADGE_BASELINE * s).round();
    let ix = (badge.left + hl + BADGE_PAD * s).round();
    draw_speaker(canvas, (ix, (badge.top + (BADGE_H - SPEAKER_W) * 0.5 * s).round()), s, BADGE_INK);
    gfx::draw_text(canvas, "OUT", (ix + (SPEAKER_W + BADGE_ICON_GAP) * s).round(), bb, &bf, BADGE_INK);
    let df = gfx::font(Face::Medium, 12.0 * s);
    let dx = badge.right + 8.0 * s;
    gfx::draw_text_clipped(canvas, device, dx.round(), bb, (l.name_x() + l.name_w()) * s - dx, &df, DEVICE_INK);
    // PEAK in column A: the label, then the value.
    let lf = gfx::font(Face::SemiBold, LABEL_PX * s);
    let tr = 0.1 * LABEL_PX * s;
    let lw = gfx::tracked_width("PEAK", &lf, tr);
    let cx = (l.col_a() + 28.0) * s;
    let lb = gfx::css_baseline(&lf, top + PEAK_LABEL_Y * s, PEAK_LINE * s).round();
    // The tracking's trailing space isn't ink (CSS centres the box with it).
    gfx::draw_text_tracked(canvas, "PEAK", (cx - (lw + tr) * 0.5).round(), lb, &lf, tr, LABEL_INK);
    let vf = gfx::font(Face::SemiBold, VALUE_PX * s);
    let vw = gfx::text_width(&vf, peak);
    let vb = gfx::css_baseline(&vf, top + PEAK_VALUE_Y * s, PEAK_LINE * s).round();
    gfx::draw_text(canvas, peak, (cx - vw * 0.5).round(), vb, &vf, VALUE_INK);
    // The master fader's dB value, where a track's is (polish 2 §3 type).
    let r = super::chrome::db_value_rect(l, MAIN_ROW_H);
    let df = gfx::font(Face::SemiBold, 10.0 * s);
    let dtr = 0.02 * 10.0 * s;
    let dw = gfx::tracked_width(db, &df, dtr);
    let db_base = gfx::css_baseline(&df, top + r.1 * s, r.3 * s).round();
    gfx::draw_text_tracked(canvas, db, ((r.0 + r.2 * 0.5) * s - dw * 0.5).round(), db_base, &df, dtr, Rgba::hex(0x9A9A9A));
    Some(surface.image_snapshot())
}

fn local(cx: &EventContext) -> (f32, f32) {
    let b = cx.bounds();
    let s = cx.scale_factor();
    ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s)
}

/// What the Main lane's cached image shows: (scroll ticks, px per bar, w,
/// h, scale), the floats as bits, the lines it shows and the grid's ticks.
type LaneKey = (u64, u64, i32, i32, u32, MainLines, (crate::state::Step, bool, u64));

/// The Main track's lane: `#0D0D0D`, the grid and the playhead only.
pub struct MainLane {
    s: Signals,
    /// The fill, divider and grid as one image, re-rendered only when the
    /// view, size or scale changes: while playing only the playhead moves
    /// (B4A-D26). Key: (scroll ticks, px per bar, w, h, scale) as bits.
    layer: RefCell<Option<(LaneKey, vg::Image)>>,
    /// Batch 5: the Main gain's envelope, edited over this row in
    /// Automation Mode.
    ed: super::autolanes::Editor,
}

impl MainLane {
    /// Main's lanes (view-local logical px), in Automation Mode.
    fn lanes(&self) -> Vec<super::autolanes::LaneGeo> {
        self.s.arrangement.with_untracked(super::autolanes::main_lanes)
    }

    fn local(cx: &EventContext) -> (f32, f32) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s)
    }
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        // (scroll, px per bar, playhead column ×4): what the lane shows.
        let last = std::rc::Rc::new(std::cell::Cell::new((f64::NAN, f64::NAN, f64::NAN)));
        let last2 = last.clone();
        Self { s, layer: RefCell::new(None), ed: Default::default() }
            .build(cx, |_| {})
            .class("main-lane")
            .height(Memo::new(move |_| Pixels(s.arrangement.with(total_h))))
            .bind(s.arrangement, move |mut h| {
                let v = s.arrangement.with_untracked(|a| (a.view.scroll_ticks, a.view.px_per_bar(), last.get().2));
                if v.0 != last.get().0 || v.1 != last.get().1 {
                    last.set(v);
                    h.needs_redraw();
                }
            })
            // Batch 5: Main's envelopes (Automation Mode, their edits, the
            // lanes shown, the tempo's range) and the grid in effect (T33).
            .bind(
                Memo::new(move |_| {
                    let shown = s.arrangement.with(|a| (a.grid(), a.automation.content_hash(), a.auto_lanes(usize::MAX), a.automation.tempo_range));
                    // The dashed line of a lane without automation.
                    let controls = (!shown.2.is_empty()).then(|| (s.master_db.get(), s.transport.with(|t| t.bpm)));
                    (shown, controls)
                }),
                |mut h| h.needs_redraw(),
            )
            // The playhead: redraw only when its pixel column moves (not on
            // every transport update while playing).
            .bind(s.drag_preset, |mut h| h.needs_redraw())
            .bind(s.transport, move |mut h| {
                let (p, v) = (s.transport.with_untracked(|t| t.playhead_ticks), s.arrangement.with_untracked(|a| a.view));
                let col = (v.tick_to_x(p) * 4.0).round();
                if col != last2.get().2 {
                    last2.set((last2.get().0, last2.get().1, col));
                    h.needs_redraw();
                }
            })
    }
}

/// It goes (the mixer view): its place is no drop target any more (DCF2).
impl Drop for MainLane {
    fn drop(&mut self) {
        super::browser::forget_main_row(1);
    }
}

impl View for MainLane {
    fn element(&self) -> Option<&'static str> {
        Some("main-lane")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        let s = self.s;
        event.map(|we, meta| match we {
            WindowEvent::MouseMove(..) => {
                let lanes = self.lanes();
                let (x, y) = Self::local(cx);
                if self.ed.busy() {
                    self.ed.drag(cx, &s, &lanes, x, y);
                    cx.needs_redraw();
                    return;
                }
                let draw = s.piano.with_untracked(|p| p.draw);
                if s.arrangement.with_untracked(|a| self.ed.hover(a, &lanes, x, y) | self.ed.hover_handles(a, &lanes, draw, x, y)) {
                    cx.needs_redraw();
                }
                let help = match lanes.iter().find(|g| g.contains(y)) {
                    Some(g) => match self.ed.handles.hot {
                        Some(h) => super::lane_warp::help(h),
                        None => super::autolanes::help(g, draw, s.arrangement.with_untracked(|a| a.grid_opts.snap)),
                    },
                    None => "Main: the automation of its gain and of the song's tempo shows below this row in Automation Mode (A)".into(),
                };
                cx.emit(AppEvent::HoverHelp(help));
            }
            WindowEvent::MouseLeave => {
                if s.arrangement.with_untracked(|a| self.ed.leave(a)) {
                    cx.needs_redraw();
                }
            }
            WindowEvent::MouseDown(MouseButton::Left) => {
                let lanes = self.lanes();
                let (x, y) = Self::local(cx);
                if !lanes.is_empty() && self.ed.press(cx, &s, &lanes, x, y) {
                    cx.capture();
                    cx.needs_redraw();
                    meta.consume();
                }
            }
            WindowEvent::MouseDown(MouseButton::Right) => {
                let (x, y) = Self::local(cx);
                let lanes = self.lanes();
                // (The clips' time selection never covers Main.)
                if let Some(site) = s.arrangement.with_untracked(|a| crate::lane_shapes::menu_site(a, &lanes, self.ed.sel.as_ref(), None, (a.view.x_to_tick(x as f64), y), crate::edit::Under::Main)) {
                    let k = cx.scale_factor();
                    cx.emit(AppEvent::ContextMenu(site, cx.mouse().cursor_x / k, cx.mouse().cursor_y / k));
                    meta.consume();
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.ed.busy() => {
                cx.release();
                self.ed.release(cx, &s);
                cx.needs_redraw();
                meta.consume();
            }
            // AR-13: the wheel scrolls (and Ctrl / Cmd zooms) as over the lanes.
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) => {
                let (x, _) = Self::local(cx);
                if let Some(d) = crate::input::Scroll::of(we, cx.scale_factor()) {
                    super::arrangement::wheel(cx, &s, x as f64, d, true);
                }
                meta.consume();
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left) => {
                let lanes = self.lanes();
                let (x, y) = Self::local(cx);
                if !lanes.is_empty() && self.ed.double_click(cx, &s, &lanes, x, y) {
                    cx.needs_redraw();
                    meta.consume();
                }
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let r = gfx::snap(b.into());
        let hl = gfx::hairline(s);
        let body = vg::Rect::from_ltrb(r.left, r.top + hl, r.right, r.bottom);
        let (view, playhead) = (self.s.arrangement.with_untracked(|a| a.view), self.s.transport.with_untracked(|t| t.playhead_ticks));
        // The row; its lanes are below it.
        let row_h = if self.s.arrangement.with_untracked(|a| a.main_lane_count()) == 0 { r.height() } else { (MAIN_TOTAL_H * s).round() };
        let (w, h) = (r.width().round() as i32, row_h.round() as i32);
        let (lines, grid) = self.s.arrangement.with_untracked(|a| (lane_grid::main_lines(a.auto_mode, a.grid_opts.snap), (a.grid(), a.grid_is_bars(), crate::snap::meter_key(&a.meter))));
        let key = (view.scroll_ticks.to_bits(), view.px_per_bar().to_bits(), w, h, s.to_bits(), lines, grid);
        {
            let mut layer = self.layer.borrow_mut();
            if layer.as_ref().is_none_or(|(k, _)| *k != key) {
                *layer = vg::surfaces::raster_n32_premul((w.max(1), h.max(1))).map(|mut surface| {
                    // The same drawing as before, at the image's origin (r is
                    // whole pixels, so every line lands where it did).
                    let c = surface.canvas();
                    let lr = vg::Rect::from_xywh(0.0, 0.0, w as f32, h as f32);
                    c.draw_rect(vg::Rect::from_xywh(lr.left, lr.top, lr.width(), hl), &gfx::fill(MAIN_DIVIDER));
                    let lb = vg::Rect::from_ltrb(lr.left, lr.top + hl, lr.right, lr.bottom);
                    c.draw_rect(lb, &gfx::fill(MAIN_LANE));
                    // Bar lines only (the board's lane: no beat lines); in
                    // Automation Mode the lanes' lines (`lane_grid`).
                    if lines != MainLines::None {
                        self.s.arrangement.with_untracked(|a| {
                            lane_grid::each_line_in(&view, &a.grid_in(), lr.left, lr.width(), s, |x, line| {
                                let col = match line {
                                    Line::Bar => MAIN_GRID,
                                    _ if lines == MainLines::Bars => return,
                                    line => line.color(),
                                };
                                c.draw_rect(vg::Rect::from_xywh(x, lb.top, hl, lb.height()), &gfx::fill(col));
                            })
                        });
                    }
                    (key, surface.image_snapshot())
                });
            }
            if let Some((_, img)) = layer.as_ref() {
                canvas.draw_image(img, (r.left, r.top), None);
            }
        }
        // Batch 5: Main's lanes below the row (Automation Mode).
        let lanes = self.lanes();
        if !lanes.is_empty() {
            let bpm = self.s.transport.with_untracked(|t| t.bpm);
            self.s.arrangement.with_untracked(|a| super::autolanes::draw(canvas, a, (self.s.master_db.get_untracked(), bpm), &lanes, r, r.top, s, &self.ed));
        }
        let x_of = |t: f64| r.left + view.tick_to_x(t) as f32 * s;
        let px = x_of(playhead).round();
        if px >= r.left && px < r.right {
            canvas.draw_rect(vg::Rect::from_xywh(px, body.top, hl, body.height()), &gfx::fill(NEUTRAL_HI.with_alpha(0.85)));
        }
        // DC4: the row (not its lanes) takes an audio effect from the browser.
        super::browser::register_main_row(1, BoundingBox { x: b.x, y: b.y, w: b.w, h: row_h });
        draw_drop(&self.s, canvas, vg::Rect::from_ltrb(r.left, r.top + hl, r.right, r.top + row_h), s);
    }
}

/// The soft shadow the Main row casts upward onto the tracks (drawn just
/// above it, over the rows; it takes no input).
pub struct MainShadow;

impl MainShadow {
    pub fn new(cx: &mut Context) -> Handle<'_, Self> {
        Self.build(cx, |_| {}).height(Pixels(SHADOW_H)).hoverable(false)
    }

    /// Just above the Main row (and its lanes), at its column's bottom.
    pub fn pinned(cx: &mut Context, s: Signals) {
        Self::new(cx).position_type(PositionType::Absolute).bottom(Memo::new(move |_| Pixels(s.arrangement.with(total_h)))).width(Stretch(1.0));
    }
}

impl View for MainShadow {
    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        // The board's box-shadow of the row just below this band, clipped
        // to the band (the row covers the rest).
        let s = cx.scale_factor();
        let r: vg::Rect = gfx::snap(cx.bounds().into());
        let row = vg::Rect::from_xywh(r.left, r.bottom, r.width(), MAIN_TOTAL_H * s);
        canvas.save();
        canvas.clip_rect(r, None, None);
        gfx::drop_shadow(canvas, &gfx::rrect(row, 0.0), 0.0, SHADOW_DY * s, SHADOW_BLUR * s, SHADOW_SPREAD * s, Rgba::black(SHADOW_A));
        canvas.restore();
    }
}

#[cfg(test)]
mod peak_tests {
    #[test]
    fn a_tiny_peak_reads_minus_inf() {
        assert_eq!(super::peak_text(1e-40), "\u{2212}inf");
        assert_eq!(super::peak_text(0.0), "\u{2212}inf");
        assert_eq!(super::peak_text(1.0), "0.0 dB");
        assert_eq!(super::peak_text(0.5), "\u{2212}6.0 dB");
    }
}
