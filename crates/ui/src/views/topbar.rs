//! The Option D top bar (docs/design/VISUAL-SPEC.md §2; the approved mockup
//! is docs/design/mockup-D.dc.html): view keys, transport keys, the display
//! well with its read-out cells (METER after BPM: batch 5 spec §2.4), the TAP
//! key, and the CPU / MEM read-out.
//! The spectrum well is `chrome::SpectrumBox`.
//!
//! Everything is drawn procedurally. Icon shapes are the mockup's SVG path
//! data, placed on the same pixel grid as the browser lays them out.

use std::cell::RefCell;

use vizia::prelude::*;
use vizia::vg;

use super::gfx::{self, Face, KeyLook};
use crate::state::{MeterMap, Sig, Transport, PPQ};
use crate::theme::tokens::*;
use crate::{AppEvent, Signals};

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

/// A CSS `drop-shadow(0 0 r color)` / `text-shadow` look: the same shape
/// blurred (CSS blur radius r → Gaussian sigma r/2).
pub fn glow(color: Rgba, css_radius: f32) -> vg::Paint {
    let mut p = gfx::fill(color);
    p.set_mask_filter(vg::MaskFilter::blur(vg::BlurStyle::Normal, css_radius * 0.5, false));
    p
}

/// The lime glow of switched-on icons (the indicators: `.65`).
const ICON_GLOW_A: f32 = 0.65;
/// The selected view icon's glow (the mockup's Arrangement key: `.55`).
const VIEW_GLOW_A: f32 = 0.55;
/// Icon glow radius (CSS px).
const ICON_GLOW_R: f32 = 3.0;

// ───────────────────────────────── Icons ─────────────────────────────────

/// The mockup's icons: (SVG viewBox w, h) and how each is painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Arrangement,
    Mixer,
    Play,
    Stop,
    Record,
    Loop,
    /// Batch 5: an envelope (Automation Arm), and an envelope with a
    /// return arrow (Re-Enable Automation).
    AutoArm,
    ReEnable,
    /// An envelope beside a padlock (`lockkey`).
    LockEnvelopes,
    /// SN7: the upload arrow over a tray (the export key; spec §6.1).
    Export,
}

impl Icon {
    pub fn size(self) -> (f32, f32) {
        match self {
            Icon::Arrangement => (18.0, 14.0),
            Icon::Mixer => (18.0, 16.0),
            Icon::Play => (12.0, 14.0),
            Icon::Stop => (12.0, 12.0),
            Icon::Record => (14.0, 14.0),
            Icon::Loop => (18.0, 14.0),
            Icon::AutoArm => (18.0, 14.0),
            Icon::ReEnable => (18.0, 14.0),
            Icon::LockEnvelopes => (18.0, 14.0),
            Icon::Export => (18.0, 18.0),
        }
    }

    /// Draws the icon with its top-left at `o` (device px), in `ink`, with
    /// an optional glow (alpha of the lime drop shadow).
    pub fn draw(self, canvas: &Canvas, o: (f32, f32), s: f32, ink: Rgba, glow_a: Option<f32>) {
        self.draw_glowing(canvas, o, s, ink, glow_a.map(|a| ACCENT.with_alpha(a)));
    }

    /// `draw` with the glow's own colour (Batch 5: the automation keys never
    /// glow lime).
    pub fn draw_glowing(self, canvas: &Canvas, o: (f32, f32), s: f32, ink: Rgba, glow_c: Option<Rgba>) {
        let glow_a = glow_c.map(|c| c.a);
        let glow_rgb = glow_c.unwrap_or(ACCENT);
        let p = |d: &str| gfx::svg_path(d, o, s);
        let fill = |path: &vg::Path| {
            if let Some(a) = glow_a {
                canvas.draw_path(path, &glow(glow_rgb.with_alpha(a), ICON_GLOW_R * s));
            }
            canvas.draw_path(path, &gfx::fill(ink));
        };
        let stroke = |path: &vg::Path, w: f32, color: Rgba| {
            let mut st = gfx::stroke(color, w * s);
            st.set_stroke_cap(vg::PaintCap::Round);
            st.set_stroke_join(vg::PaintJoin::Round);
            if let Some(a) = glow_a {
                let mut g = glow(glow_rgb.with_alpha(a), ICON_GLOW_R * s);
                g.set_style(vg::PaintStyle::Stroke);
                g.set_stroke_width(w * s);
                canvas.draw_path(path, &g);
            }
            canvas.draw_path(path, &st);
        };
        match self {
            Icon::Arrangement => {
                let mut pb = vg::PathBuilder::new();
                for (x, y, w, h) in [(1.0, 1.5, 9.0, 3.0), (5.0, 5.5, 12.0, 3.0), (2.0, 9.5, 7.0, 3.0)] {
                    let r = vg::Rect::from_xywh(o.0 + x * s, o.1 + y * s, w * s, h * s);
                    pb.add_rrect(vg::RRect::new_rect_xy(r, 0.5 * s, 0.5 * s), None, None);
                }
                fill(&pb.detach());
            }
            Icon::Mixer => {
                stroke(&p("M3 1V15M9 1V15M15 1V15"), 1.5, ink);
                let mut pb = vg::PathBuilder::new();
                for (x, y) in [(1.0, 9.0), (7.0, 4.0), (13.0, 7.0)] {
                    let r = vg::Rect::from_xywh(o.0 + x * s, o.1 + y * s, 4.0 * s, 3.0 * s);
                    pb.add_rrect(vg::RRect::new_rect_xy(r, 0.5 * s, 0.5 * s), None, None);
                }
                fill(&pb.detach());
            }
            Icon::Play => fill(&p("M1 1L11 7L1 13Z")),
            Icon::Stop => {
                let r = vg::Rect::from_xywh(o.0 + s, o.1 + s, 10.0 * s, 10.0 * s);
                let mut pb = vg::PathBuilder::new();
                pb.add_rrect(vg::RRect::new_rect_xy(r, 1.5 * s, 1.5 * s), None, None);
                fill(&pb.detach());
            }
            Icon::Record => {
                let mut pb = vg::PathBuilder::new();
                pb.add_circle((o.0 + 7.0 * s, o.1 + 7.0 * s), 5.5 * s, None);
                stroke(&pb.detach(), 2.0, ink);
            }
            Icon::Loop => {
                stroke(&p("M4 4H13a3 3 0 0 1 3 3v0a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3"), 1.8, ink);
                stroke(&p("M5 1.5L3 4L5 6.5"), 1.8, ink);
            }
            Icon::AutoArm => {
                stroke(&p("M1.5 11L6 4.5L11 8.5L16.5 2.5"), 1.6, ink);
                let mut pb = vg::PathBuilder::new();
                for (x, y) in [(6.0, 4.5), (11.0, 8.5)] {
                    pb.add_circle((o.0 + x * s, o.1 + y * s), 1.9 * s, None);
                }
                fill(&pb.detach());
            }
            Icon::ReEnable => {
                stroke(&p("M1.5 11L6 6L10 9"), 1.6, ink);
                stroke(&p("M13 12.5a4 4 0 1 0-1-7.2"), 1.6, ink);
                stroke(&p("M10.2 3.6L12 5.4L14.2 4"), 1.6, ink);
            }
            // The mockup's paths (studio-nes/kit.js), stroke 1.6, round.
            Icon::Export => stroke(&p("M9 2v9M5.5 5.5L9 2l3.5 3.5M3 11v4h12v-4"), 1.6, ink),
            Icon::LockEnvelopes => super::lockkey::draw(canvas, o, s, ink, glow_c.map(|c| glow(c, ICON_GLOW_R * s))),
        }
    }
}

// ───────────────────────────────── Keys ─────────────────────────────────

/// The top bar's keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TopKey {
    Arrangement,
    Mixer,
    Play,
    Stop,
    Record,
    Loop,
    Tap,
    /// Batch 5: Automation Arm (a toggle) and Re-Enable Automation (a
    /// momentary button, lit while a control is overridden).
    AutoArm,
    ReEnable,
    /// Lock Envelopes (a toggle; manual 26.9.2).
    LockEnvelopes,
    /// SN7: opens the export dialog (Ctrl/Cmd+Shift+R).
    Export,
}

impl TopKey {
    pub fn size(self) -> f32 {
        if self == TopKey::Tap {
            KEY_TAP
        } else {
            KEY_BIG
        }
    }

    /// Drawn but not usable yet (VISION.md principle 3: the reason shows on hover).
    pub fn disabled(self) -> bool {
        matches!(self, TopKey::Record)
    }

    fn icon(self) -> Option<Icon> {
        Some(match self {
            TopKey::Arrangement => Icon::Arrangement,
            TopKey::Mixer => Icon::Mixer,
            TopKey::Play => Icon::Play,
            TopKey::Stop => Icon::Stop,
            TopKey::Record => Icon::Record,
            TopKey::Loop => Icon::Loop,
            TopKey::AutoArm => Icon::AutoArm,
            TopKey::ReEnable => Icon::ReEnable,
            TopKey::LockEnvelopes => Icon::LockEnvelopes,
            TopKey::Export => Icon::Export,
            TopKey::Tap => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            TopKey::Arrangement => "key-arrangement",
            TopKey::Mixer => "key-mixer",
            TopKey::Play => "key-play",
            TopKey::Stop => "key-stop",
            TopKey::Record => "key-record",
            TopKey::Loop => "key-loop",
            TopKey::Tap => "key-tap",
            TopKey::AutoArm => "key-auto-arm",
            TopKey::ReEnable => "key-re-enable",
            TopKey::LockEnvelopes => "key-lock-envelopes",
            TopKey::Export => "key-export",
        }
    }
}

/// TAP's label: Inter 700 11, tracking .08em, `#C8C8C8`.
const TAP_INK: Rgba = Rgba::hex(0xC8C8C8);
const TAP_PX: f32 = 11.0;
const TAP_TRACKING: f32 = 0.08;

/// A key in the key material (VISION-SPEC §1): icon-only view and transport
/// keys (40 px, radius 8) and the TAP key (56 px). Transport icons stay
/// neutral: the display shows the state.
pub struct TopKeyView {
    s: Signals,
    key: TopKey,
    pressed: bool,
    hover: bool,
}

impl TopKeyView {
    pub fn new(cx: &mut Context, s: Signals, key: TopKey) -> Handle<'_, Self> {
        let size = key.size();
        let h = Self { s, key, pressed: false, hover: false }.build(cx, |_| {});
        // Only the Lock Envelopes key follows the settings.
        let h = if key == TopKey::LockEnvelopes {
            h.bind(Memo::new(move |_| s.settings.with(super::lockkey::lit)), |mut h| h.needs_redraw())
        } else {
            h
        };
        h
            .class("top-key")
            .id(key.id())
            .width(Pixels(size))
            .height(Pixels(size))
            .cursor(if key.disabled() { CursorIcon::Default } else { CursorIcon::Hand })
            .bind(s.view_mixer, |mut h| h.needs_redraw())
            .bind(s.auto_arm, |mut h| h.needs_redraw())
            .bind(Memo::new(move |_| s.arrangement.with(|a| !a.automation.overridden.is_empty())), |mut h| h.needs_redraw())
    }
}

impl View for TopKeyView {
    fn element(&self) -> Option<&'static str> {
        Some("top-key")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) => {
                meta.consume();
                if self.key.disabled() {
                    return;
                }
                self.pressed = true;
                cx.capture();
                cx.needs_redraw();
                // TAP counts on the press, as a tapped key should.
                if self.key == TopKey::Tap {
                    cx.emit(AppEvent::Tap);
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.pressed => {
                self.pressed = false;
                cx.release();
                if mouse_inside(cx) {
                    let playing = self.s.transport.with_untracked(|t| t.playing);
                    match self.key {
                        // Play starts playback; while playing it does nothing (ours).
                        TopKey::Play if !playing => cx.emit(AppEvent::TogglePlay),
                        TopKey::Stop => cx.emit(AppEvent::Stop),
                        TopKey::Loop => cx.emit(AppEvent::ToggleLoop),
                        TopKey::Arrangement => cx.emit(AppEvent::ShowMixer(false)),
                        TopKey::Mixer => cx.emit(AppEvent::ShowMixer(true)),
                        TopKey::AutoArm => cx.emit(AppEvent::Run(crate::shortcuts::Action::AutomationArm)),
                        TopKey::ReEnable => cx.emit(AppEvent::Run(crate::shortcuts::Action::ReEnableAutomation)),
                        TopKey::LockEnvelopes => cx.emit(AppEvent::Run(super::lockkey::ACTION)),
                        TopKey::Export => cx.emit(AppEvent::ExportWav),
                        _ => {}
                    }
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
        let live = !self.key.disabled();
        let look = KeyLook {
            lift: if live && self.hover && !self.pressed { 0.05 } else { 0.0 },
            pressed: self.pressed,
        };
        gfx::key_material(canvas, r, RADIUS_KEY_BIG * s, s, look);
        let dy = if self.pressed { s } else { 0.0 };
        match self.key.icon() {
            Some(icon) => {
                let (w, h) = icon.size();
                let o = (
                    (r.left + (r.width() - w * s) * 0.5).round(),
                    (r.top + (r.height() - h * s) * 0.5).round() + dy,
                );
                let (ink, glow_a) = match self.key {
                    // The view keys: the shown view is lit (a toggle on-state).
                    TopKey::Arrangement | TopKey::Mixer if (self.key == TopKey::Mixer) == self.s.view_mixer.get_untracked() => (ACCENT, Some(VIEW_GLOW_A)),
                    TopKey::Arrangement | TopKey::Mixer => (if look.lift > 0.0 { ICON_IDLE.lighten(0.3) } else { ICON_IDLE }, None),
                    TopKey::Record => (RECORD_GLYPH, None),
                    _ => (if look.lift > 0.0 { ICON_IDLE.lighten(0.3) } else { ICON_IDLE }, None),
                };
                // Batch 5: the automation keys light in their own colours
                // (warm white armed; orange while a control is overridden).
                let lit = match self.key {
                    TopKey::AutoArm if self.s.auto_arm.get_untracked() => Some(AUTO_LINE),
                    TopKey::LockEnvelopes if self.s.settings.with_untracked(super::lockkey::lit) => Some(AUTO_LINE),
                    TopKey::ReEnable if self.s.arrangement.with_untracked(|a| !a.automation.overridden.is_empty()) => Some(AUTO_REENABLE),
                    _ => None,
                };
                match lit {
                    Some(c) => icon.draw_glowing(canvas, o, s, c, Some(c.with_alpha(ICON_GLOW_A))),
                    None => icon.draw(canvas, o, s, ink, glow_a),
                }
            }
            None => {
                let f = gfx::font(Face::Bold, TAP_PX * s);
                let tr = TAP_TRACKING * TAP_PX * s;
                let w = gfx::tracked_width("TAP", &f, tr);
                let x = r.left + (r.width() - w) * 0.5;
                let base = gfx::css_baseline(&f, r.center_y() - TAP_PX * s * 0.65, TAP_PX * 1.3 * s).round() + dy;
                let ink = if look.lift > 0.0 { TAP_INK.lighten(0.3) } else { TAP_INK };
                gfx::draw_text_tracked(canvas, "TAP", x, base, &f, tr, ink);
            }
        }
    }
}

// ─────────────────────────────── The display ───────────────────────────────

/// Cell widths, left to right (logical px), and the divider between cells:
/// 1 px with 8 px of margin on each side. The last is METER, after BPM
/// (batch 5 spec §2.4). The owner (d-2026-12-10-53): every value has the
/// same room to its dividers, BPM too (it touched them at 64 px), inside the
/// 624 px display. Each value cell is its longest value plus that room
/// (`LONGEST`, `topbar_meter_cell_tests`): TIME "0:00.00", POSITION, START
/// and LENGTH a bar under 100 ("99.4.4"; longer ones shrink, as before),
/// BPM "300.00" and METER the widest allowed meter, "99/16", so the bar never
/// shifts when the meter changes.
pub const CELL_W: [f32; 7] = [72.0, 82.0, 68.0, 68.0, 68.0, 76.0, 64.0];
/// The longest value each value cell is sized for (see `CELL_W`).
pub const LONGEST: [&str; 6] = ["0:00.00", "99.4.4", "99.4.4", "99.4.4", "300.00", "99/16"];
/// The cells, by index.
const BPM_CELL: usize = 5;
const METER_CELL: usize = 6;
const DIVIDER_MARGIN: f32 = 8.0;
const DIVIDER_H: f32 = 32.0;
/// Every value sits on one baseline and every label on another (logical px
/// below the display's top edge). Chosen so each cell's ink (value cap top
/// to label baseline) centres on the display's middle within ±0.5 px for
/// both faces (VISUAL-SPEC.md §2.2, DESIGNPASS.md §display alignment).
pub const VALUE_BASELINE: f32 = 27.0;
pub const LABEL_BASELINE: f32 = 43.0;
/// Inter 600 20 (TIME, BPM, METER); JetBrains Mono 600 18 (POSITION, START, LENGTH).
const VALUE_PX: f32 = 20.0;
const MONO_PX: f32 = 18.0;
/// Labels: Inter 600 10, tracking .1em, #808080 (the 10 px exception, UX.md).
const LABEL_PX: f32 = 10.0;
const LABEL_TRACKING: f32 = 0.1;
/// Indicators: a 2×2 grid, gaps 8×8; Inter 700 11 text.
const IND_GAP: f32 = 8.0;
const IND_TEXT_PX: f32 = 11.0;
/// Text glow of lit indicator text (`0 0 6px .75`).
const IND_TEXT_GLOW_A: f32 = 0.75;
const IND_TEXT_GLOW_R: f32 = 6.0;
/// BPM drag: change per logical px (Shift: 10× finer).
pub(super) const BPM_PER_PX: f32 = 0.25;
/// BPM press: moves under this (logical px) are a click, which opens the
/// field to type a tempo in (F8, Live 3.1: click the field, type, Enter).
pub(super) const BPM_CLICK_SLOP: f32 = 3.0;

/// The tempo a press on the BPM asks for after the pointer moved from `y0`
/// to `y`: none while it is still a click (within the slop, never once a
/// drag has begun: `dragging`), else `bpm0` plus the drag (`fine`: Shift).
pub(super) fn bpm_scrub(y0: f32, y: f32, bpm0: f32, fine: bool, dragging: bool) -> Option<f32> {
    if !dragging && (y - y0).abs() < BPM_CLICK_SLOP {
        return None;
    }
    let bpm = bpm0 + (y0 - y) * BPM_PER_PX * if fine { 0.1 } else { 1.0 };
    Some((bpm * 100.0).round() / 100.0)
}

/// METER drag: one step of the number under the press per this many logical
/// px (the numerator by one, the denominator to the next note value).
pub(super) const METER_PX_PER_STEP: f32 = 8.0;

/// Which number of the METER cell a press is on: the cell's left half is the
/// numerator, its right half the denominator (Live's Control Bar has the two
/// as separate fields, 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeterPart {
    Num,
    Den,
}

/// `sig` with the number `part` moved `steps` (up: more beats, a shorter
/// beat note), held inside 1-99 over 1, 2, 4, 8, 16 (Live 6.5).
pub fn meter_step(sig: Sig, part: MeterPart, steps: i32) -> Sig {
    use crate::state::meter::{DENOMINATORS, MAX_NUMERATOR};
    let (mut num, mut den) = (sig.num(), sig.den());
    match part {
        MeterPart::Num => num = (num as i32 + steps).clamp(1, MAX_NUMERATOR as i32) as u8,
        MeterPart::Den => {
            let i = DENOMINATORS.iter().position(|&d| d == den).unwrap_or(2) as i32;
            den = DENOMINATORS[(i + steps).clamp(0, DENOMINATORS.len() as i32 - 1) as usize];
        }
    }
    Sig::new(num, den).unwrap_or(sig)
}

/// The signature a press on the METER asks for after the pointer moved from
/// `y0` to `y`: none while it is still a click (as the BPM's slop), else
/// `sig0` with `part` moved one step per `METER_PX_PER_STEP` dragged up.
pub fn meter_scrub(y0: f32, y: f32, sig0: Sig, part: MeterPart, dragging: bool) -> Option<Sig> {
    if !dragging && (y - y0).abs() < BPM_CLICK_SLOP {
        return None;
    }
    Some(meter_step(sig0, part, ((y0 - y) / METER_PX_PER_STEP).trunc() as i32))
}

/// The METER cell's hover without a song at hand (`DisplayWell::help_at`);
/// the cell itself says which signature and where (`meter_help`).
pub const METER_HELP: &str = "METER: the time signature at the playhead · drag up or down, or scroll: the left number is the beats in a bar, the right one the beat's note · click to type one (3/4, 6/8) · the markers under the ruler show every change";

/// The METER cell's hover (batch 5 spec §2.4): the signature in force at the
/// playhead and where it starts, then how to change it.
pub fn meter_help(meter: &MeterMap, ticks: f64) -> String {
    let t = ticks.max(0.0) as i64;
    let sig = meter.sig_at(t);
    let since = match meter.changes().iter().rev().find(|c| c.tick as i64 <= t) {
        Some(c) => format!("from bar {}", meter.bar_at(c.tick as i64).number),
        None => "the song's".into(),
    };
    format!(
        "METER: the time signature at the playhead ({}, {since}) · drag up or down, or scroll: the left number is the beats in a bar, the right one the beat's note · click to type one (3/4, 6/8) · the markers under the ruler show every change",
        sig.text()
    )
}

/// What the display shows (one value per cell, plus the indicator states).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct DisplayText {
    pub playing: bool,
    pub looping: bool,
    /// Lit while the audio output runs.
    pub format_on: bool,
    pub rate: String,
    pub bits: String,
    pub time: String,
    pub position: String,
    pub start: String,
    pub length: String,
    pub bpm: String,
    /// The time signature in force at the playhead ("3/4").
    pub meter: String,
}

/// bar.beat.sixteenth of a position, 1-based, unpadded ("17.2.3"), from the
/// meter map (batch 5 spec §2.4): bars count on through changes, the beat is
/// the denominator's note, and the third field counts sixteenths inside that
/// beat (1-2 in /8, always 1 in /16, 1-8 in /2).
pub fn position_text(meter: &MeterMap, ticks: f64) -> String {
    let p = meter.place(ticks.max(0.0) as i64);
    format!("{}.{}.{}", p.bar, p.beat, p.ticks / SIXTEENTH + 1)
}

/// bars.beats.sixteenths of the span `start..end`, 0-based ("2.0.0"), from
/// the meter map (batch 5 spec §2.4; owner, d-2026-12-10-49 and -60):
/// - whole bars as the ruler shows them, a short bar as one (a 4/4 bar and a
///   3/4 bar read 2.0.0, not 1.3.0);
/// - the leftover before the first whole bar and after the last counts in
///   the beats of the bar it is in. In one meter the two make one more bar
///   when they fill one, as they always did; across a change they never do,
///   the beats just add up (two 4/4 beats and one 3/4 beat read 0.3.0).
///   Beats and sixteenths are the end's signature's (the first bar's when the
///   span ends on a bar line).
///
/// In 4/4, or any one meter, this is the plain division it always was. It
/// runs every frame, so it only looks up the two ends' bars.
pub fn length_text(meter: &MeterMap, start: u32, end: u32) -> String {
    let (start, end) = (start as i64, end.max(start) as i64);
    let (first, last) = (meter.bar_at(start), meter.bar_at(end));
    if first.number == last.number {
        return beats_text(0, end - start, first.sig);
    }
    // Whole bars run from the first bar line at or after `start` to the last
    // one at or before `end`.
    let (whole_from, head) = if first.start == start { (first.number, 0) } else { (first.number + 1, first.end() - start) };
    let (bars, tail) = (last.number - whole_from, end - last.start);
    if head == 0 || tail == 0 || first.sig == last.sig {
        // One meter: one sum, carried into a bar when it fills one.
        return beats_text(bars, head + tail, if tail > 0 { last.sig } else { first.sig });
    }
    // Across a change: each side's beats in its own bar, added up; sixteenths
    // left over add up and carry into the end's beat, never into a bar.
    let (hb, tb) = (first.sig.beat_ticks() as i64, last.sig.beat_ticks() as i64);
    let (mut beats, mut sub) = (head / hb + tail / tb, head % hb + tail % tb);
    if sub >= tb {
        beats += 1;
        sub -= tb;
    }
    format!("{bars}.{beats}.{}", sub / SIXTEENTH as i64)
}

/// `bars` plus `rest` ticks in `sig`, carried into a bar when `rest` fills one.
fn beats_text(mut bars: i64, mut rest: i64, sig: Sig) -> String {
    if rest >= sig.bar_ticks() as i64 {
        bars += 1;
        rest -= sig.bar_ticks() as i64;
    }
    let beat = sig.beat_ticks() as i64;
    format!("{bars}.{}.{}", rest / beat, rest % beat / SIXTEENTH as i64)
}

/// A bar's meter as its length reads: its signature, or for a short bar the
/// length in the largest note that fits it whole ("7/8" for a 4/4 bar cut
/// after seven eighths, "2/4" for one cut after two beats).
pub fn bar_meter(bar: &crate::state::meter::Bar) -> String {
    if !bar.is_short() {
        return bar.sig.text();
    }
    let den = crate::state::meter::DENOMINATORS
        .into_iter()
        .filter(|&d| d >= bar.sig.den())
        .find(|&d| bar.len.is_multiple_of(4 * PPQ / d as u32))
        .unwrap_or(16);
    format!("{}/{den}", ((bar.len as f64 / (4 * PPQ / den as u32) as f64).round() as u32).max(1))
}

/// The LENGTH cell's hover (owner, d-2026-12-10-49): in a song with meter
/// changes, the whole bars the selection counts and their meters ("1 bar
/// (7/8)", "1 bar (4/4) + 2 bars (3/4)"), then what the cell shows. A 4/4
/// song, or no selection, keeps the plain words.
pub fn length_help(meter: &MeterMap, range: Option<(u32, u32)>) -> String {
    let plain = crate::help_words::DISPLAY_LENGTH;
    let Some((start, end)) = range else { return plain.into() };
    if meter.is_four_four() {
        return plain.into();
    }
    let (start, end) = (start as i64, end.max(start) as i64);
    let first = meter.bar_at(start);
    let mut at = if first.start == start { start } else { first.end() };
    let last_line = meter.bar_at(end).start;
    // Runs of whole bars by meter, a span at a time (cheap for any length).
    let mut runs: Vec<(i64, String)> = vec![];
    while at < last_line {
        let b = meter.bar_at(at);
        let (n, step) = if b.is_short() {
            (1, b.len as i64)
        } else {
            let next = meter.changes().iter().map(|c| c.tick as i64).find(|&t| t > at).unwrap_or(i64::MAX);
            let len = b.sig.bar_ticks() as i64;
            let n = ((next.min(last_line) - at) / len).max(1);
            (n, n * len)
        };
        let m = bar_meter(&b);
        match runs.last_mut() {
            Some((k, prev)) if *prev == m => *k += n,
            _ => runs.push((n, m)),
        }
        at += step;
    }
    if runs.is_empty() {
        return plain.into();
    }
    let shown = 4;
    let mut words: Vec<String> = runs.iter().take(shown).map(|(n, m)| format!("{n} bar{} ({m})", if *n == 1 { "" } else { "s" })).collect();
    if runs.len() > shown {
        words.push("\u{2026}".into());
    }
    format!("LENGTH: {} · {}", words.join(" + "), plain.trim_start_matches("LENGTH: "))
}

/// A sixteenth note in ticks: the clock's third field.
const SIXTEENTH: u32 = PPQ / 4;

/// The sample-rate indicator: "48k", "44.1k".
pub fn rate_text(hz: u32) -> String {
    if hz.is_multiple_of(1000) {
        format!("{}k", hz / 1000)
    } else {
        format!("{:.1}k", hz as f32 / 1000.0)
    }
}

impl DisplayText {
    pub fn of(s: &Signals) -> Self {
        let (ticks, bpm, playing) = s.transport.with_untracked(|t| (t.playhead_ticks, t.bpm, t.playing));
        let (secs, bpm) = s.arrangement.with_untracked(|a| crate::tempo::shown(a, bpm, ticks));
        let range = s.time_sel.get_untracked().map(|t| (t.start, t.end)).or_else(|| s.arrangement.with_untracked(|a| a.selection_span()));
        let (rate, bits) = s.project_format.get_untracked();
        Self {
            playing,
            looping: s.loop_on.get_untracked(),
            format_on: s.audio_load.get_untracked().1 != 0,
            rate: rate_text(rate),
            bits: format!("{bits}-bit"),
            time: crate::views::chrome::clock_string(secs),
            position: s.arrangement.with_untracked(|a| position_text(&a.meter, ticks)),
            start: range.map_or("\u{2013}".into(), |(a, _)| s.arrangement.with_untracked(|m| position_text(&m.meter, a as f64))),
            length: range.map_or("\u{2013}".into(), |(a, b)| s.arrangement.with_untracked(|m| length_text(&m.meter, a, b))),
            bpm: format!("{bpm:.2}"),
            meter: s.arrangement.with_untracked(|a| a.meter.sig_at(ticks.max(0.0) as i64).text()),
        }
    }
}

/// The overhang shadow over the display (VISUAL-SPEC §2.2), rendered once
/// per size and scale.
struct Overhang {
    key: (i32, i32, u32),
    img: vg::Image,
}

/// A press on the BPM or the METER cell, until its release.
#[derive(Clone, Copy, Debug)]
enum Scrub {
    /// y at the press, the BPM then, dragged yet.
    Bpm(f32, f32, bool),
    /// y at the press, the number pressed, the signature then and the tick
    /// it is in force at (the playhead at the press), dragged yet.
    Meter(f32, MeterPart, Sig, u32, bool),
}

/// The display well: indicators, TIME, POSITION, START, LENGTH, BPM and
/// METER, under an overhanging shadow. Read-only except BPM and METER: drag
/// or wheel them; a click on the BPM types a tempo.
pub struct DisplayWell {
    s: Signals,
    scrub: Option<Scrub>,
    wheel: crate::input::WheelSteps,
    /// The editable cell under the pointer (`BPM_CELL`, `METER_CELL`).
    hover: Option<usize>,
    overhang: RefCell<Option<Overhang>>,
    /// The indicators cell, pre-rendered per state and scale.
    indicators: RefCell<Option<(IndKey, vg::Image)>>,
    /// The well, dividers and labels, pre-rendered per size and scale.
    static_layer: gfx::ImageCache,
}

/// The display's static layer: the well, the cell dividers and the labels.
fn render_display_static(w: i32, h: i32, s: f32) -> Option<vg::Image> {
    let hl = gfx::hairline(s);
    let mut surface = vg::surfaces::raster_n32_premul((w, h + hl as i32))?;
    let canvas = surface.canvas();
    canvas.clear(vg::Color::TRANSPARENT);
    let r = vg::Rect::from_xywh(0.0, 0.0, w as f32, h as f32);
    gfx::well(canvas, r, RADIUS_KEY_BIG * s, s);
    let lefts = DisplayWell::cell_lefts();
    for l in &lefts[1..] {
        let x = ((l - DIVIDER_MARGIN - 1.0) * s).round();
        let y = (r.center_y() - DIVIDER_H * 0.5 * s).round();
        canvas.draw_rect(vg::Rect::from_xywh(x, y, hl, DIVIDER_H * s), &gfx::fill(CELL_DIVIDER));
    }
    let lf = gfx::font(Face::SemiBold, LABEL_PX * s);
    let ltr = LABEL_TRACKING * LABEL_PX * s;
    let lb = DisplayWell::label_base(0.0, s);
    for (k, label) in ["TIME", "POSITION", "START", "LENGTH", "BPM", "METER"].into_iter().enumerate() {
        let cx_ = (lefts[k + 1] + CELL_W[k + 1] * 0.5) * s;
        let lw = gfx::tracked_width(label, &lf, ltr);
        gfx::draw_text_tracked(canvas, label, (cx_ - lw * 0.5).round(), lb, &lf, ltr, TEXT_LO);
    }
    Some(surface.image_snapshot())
}

/// What the indicators cell shows: playing, looping, format lit, rate,
/// bits, scale (×100).
type IndKey = (bool, bool, bool, String, String, u32);

/// Room around the indicators cell for its glows (logical px).
const IND_PAD: f32 = 8.0;

/// The indicators cell (its 72 px plus `IND_PAD` on each side, the well's
/// height): the play and loop icons over the rate and bit depth, lime and
/// glowing while active, `#4A4A4A` while not.
fn render_indicators(t: &DisplayText, h: f32, s: f32) -> Option<vg::Image> {
    let pad = (IND_PAD * s).round();
    let mut surface = vg::surfaces::raster_n32_premul(((CELL_W[0] * s + 2.0 * pad).ceil() as i32, h.ceil() as i32))?;
    let canvas = surface.canvas();
    canvas.clear(vg::Color::TRANSPARENT);
    let x0 = pad;
    let tf = gfx::font(Face::Bold, IND_TEXT_PX * s);
    let (rw, bw) = (gfx::text_width(&tf, &t.rate), gfx::text_width(&tf, &t.bits));
    let (pw, lw) = (Icon::Play.size().0, Icon::Loop.size().0);
    let c1 = (rw / s).max(pw);
    let c2 = (bw / s).max(lw);
    let gx = x0 + (CELL_W[0] - c1 - IND_GAP - c2) * 0.5 * s;
    let col = [gx, gx + (c1 + IND_GAP) * s];
    let cw = [c1, c2];
    let iy = DisplayWell::icon_top(0.0, s);
    for (k, (icon, on)) in [(Icon::Play, t.playing), (Icon::Loop, t.looping)].into_iter().enumerate() {
        let w = icon.size().0;
        let o = ((col[k] + (cw[k] - w) * 0.5 * s).round(), iy);
        icon.draw(canvas, o, s, if on { ACCENT } else { INDICATOR_OFF }, on.then_some(ICON_GLOW_A));
    }
    let lb = DisplayWell::label_base(0.0, s);
    for (k, (text, w)) in [(&t.rate, rw), (&t.bits, bw)].into_iter().enumerate() {
        let x = (col[k] + (cw[k] * s - w) * 0.5).round();
        if t.format_on {
            canvas.draw_str(text, (x, lb), &tf, &glow(ACCENT.with_alpha(IND_TEXT_GLOW_A), IND_TEXT_GLOW_R * s));
        }
        gfx::draw_text(canvas, text, x, lb, &tf, if t.format_on { ACCENT } else { INDICATOR_OFF });
    }
    Some(surface.image_snapshot())
}

impl DisplayWell {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        let shown = RefCell::new(DisplayText::of(&s));
        let redraw = move |mut h: Handle<'_, Self>| {
            let t = DisplayText::of(&s);
            if *shown.borrow() != t {
                *shown.borrow_mut() = t;
                h.needs_redraw();
            }
        };
        Self { s, scrub: None, wheel: Default::default(), hover: None, overhang: RefCell::new(None), indicators: RefCell::new(None), static_layer: RefCell::new(None) }
            .build(cx, |_| {})
            .class("display")
            .id("display")
            .width(Pixels(DISPLAY_W))
            .height(Pixels(WELL_H))
            // Sampled once per presented frame (the pump's tick), not on
            // every model change: a clip drag changes the arrangement on each
            // mouse move, and START / LENGTH follow it (polish pass §2.5).
            .bind(s.frame, redraw)
    }

    /// The value line's baseline (device px) in a display whose snapped
    /// top is `top` (device px): TIME, POSITION, START, LENGTH, BPM, METER.
    pub fn value_base(top: f32, s: f32) -> f32 {
        (top + VALUE_BASELINE * s).round()
    }

    /// The label line's baseline (device px): the cells' labels and the
    /// indicators' rate and bit depth.
    pub fn label_base(top: f32, s: f32) -> f32 {
        top + (LABEL_BASELINE * s).round()
    }

    /// The indicator icons' top (device px; both icons are 14 px tall): on
    /// the value line, their middle at its middle (half the value's capital
    /// height above its baseline; AL1, d-2026-12-09-1).
    pub fn icon_top(top: f32, s: f32) -> f32 {
        let mid = Self::value_base(top, s) - Self::value_cap(s) * 0.5;
        (mid - Icon::Play.size().1 * 0.5 * s).round()
    }

    /// The value face's capital height (device px), the line's middle being
    /// half of it above the baseline.
    pub fn value_cap(s: f32) -> f32 {
        gfx::font(Face::SemiBold, VALUE_PX * s).metrics().1.cap_height
    }

    /// The cells' left edges (logical px from the display's left), centred
    /// as a group and snapped to whole px.
    pub fn cell_lefts() -> [f32; 7] {
        let total: f32 = CELL_W.iter().sum::<f32>() + (CELL_W.len() - 1) as f32 * (1.0 + 2.0 * DIVIDER_MARGIN);
        // Centered (12 px each side since METER); the dividers land on the
        // whole pixel below (floor).
        let mut x = ((DISPLAY_W - total) * 0.5).floor();
        let mut out = [0.0; 7];
        for (i, w) in CELL_W.iter().enumerate() {
            out[i] = x;
            x += w + 1.0 + 2.0 * DIVIDER_MARGIN;
        }
        out
    }

    /// The hover help for the cell under `x` (logical px from the
    /// display's left): each says what it shows (CB-06).
    pub fn help_at(x: f32) -> &'static str {
        use crate::help_words as w;
        let lefts = Self::cell_lefts();
        let cell = lefts.iter().rposition(|&l| x >= l - DIVIDER_MARGIN).unwrap_or(0);
        [w::DISPLAY_LIGHTS, w::DISPLAY_TIME, w::DISPLAY_POSITION, w::DISPLAY_START, w::DISPLAY_LENGTH, w::BPM, METER_HELP][cell]
    }

    /// The editable cell (`BPM_CELL`, `METER_CELL`) under `x`, with its
    /// margins.
    fn editable_at(x: f32) -> Option<usize> {
        [BPM_CELL, METER_CELL].into_iter().find(|&k| {
            let l = Self::cell_lefts()[k];
            x >= l - DIVIDER_MARGIN && x <= l + CELL_W[k] + DIVIDER_MARGIN
        })
    }

    /// The METER number under `x`: the cell's left half is the numerator.
    pub fn meter_part(x: f32) -> MeterPart {
        if x < Self::cell_lefts()[METER_CELL] + CELL_W[METER_CELL] * 0.5 {
            MeterPart::Num
        } else {
            MeterPart::Den
        }
    }

    /// The playhead's tick and the signature in force there.
    fn meter_now(&self) -> (u32, Sig) {
        let t = self.s.transport.with_untracked(|t| t.playhead_ticks).max(0.0) as u32;
        (t, self.s.arrangement.with_untracked(|a| a.meter.sig_at(t as i64)))
    }

    /// Changes the signature in force at `tick` (never adds a change: spec
    /// §2.4); the caller's commit or gesture end makes it one undo step.
    fn set_meter(&self, tick: u32, sig: Sig) {
        if self.s.arrangement.with_untracked(|a| a.meter.sig_at(tick as i64)) != sig {
            self.s.arrangement.update(|a| a.meter.set_in_force(tick, sig));
        }
    }

    /// Opens the BPM's or the METER's (`k`) text field over its cell, unless
    /// it is open: a double-click's release must not open a second field
    /// over the first (the first one's late blur would close it).
    fn edit_cell(&self, cx: &mut EventContext, k: usize) {
        use crate::edit::RenameTarget;
        let target = if k == METER_CELL { RenameTarget::Meter } else { RenameTarget::Bpm };
        if self.s.rename.with_untracked(|r| r.as_ref().is_some_and(|r| r.target == target)) {
            return;
        }
        let s = cx.scale_factor();
        let b = cx.bounds();
        let l = Self::cell_lefts()[k];
        let (x, y, w) = (b.x / s + l - DIVIDER_MARGIN, b.y / s + (WELL_H - crate::edit::RENAME_H) * 0.5, CELL_W[k] + 2.0 * DIVIDER_MARGIN);
        cx.emit(if k == METER_CELL { AppEvent::EditMeter(x, y, w) } else { AppEvent::EditBpm(x, y, w) });
    }

    fn over_bpm(x: f32) -> bool {
        Self::editable_at(x) == Some(BPM_CELL)
    }

    fn over_meter(x: f32) -> bool {
        Self::editable_at(x) == Some(METER_CELL)
    }

    fn overhang(&self, canvas: &Canvas, inner: vg::RRect, s: f32) {
        let r = *inner.rect();
        let key = (r.width().round() as i32, r.height().round() as i32, (s * 100.0).round() as u32);
        let mut cache = self.overhang.borrow_mut();
        if cache.as_ref().is_none_or(|o| o.key != key) {
            *cache = render_overhang(key.0, key.1, inner.radii(vg::rrect::Corner::UpperLeft).x, s).map(|img| Overhang { key, img });
        }
        if let Some(o) = cache.as_ref() {
            canvas.draw_image(&o.img, (r.left, r.top), None);
        }
    }
}

/// The overhang's reach and its curve (VISUAL-SPEC.md §13, G11; the
/// `fixups` board): black at alpha `0.6 · (1 − y/48)^2.2`, easing out over
/// 48 px (it was a 34 px linear-ish ramp), sampled every 4 px as the board's
/// gradient is.
pub const OVERHANG_REACH: f32 = 48.0;
const OVERHANG_ALPHA: f32 = 0.6;
const OVERHANG_EASE: f32 = 2.2;
const OVERHANG_STEP: f32 = 4.0;

/// The overhang's alpha `y` CSS px below the display's inner top.
pub fn overhang_alpha(y: f32) -> f32 {
    OVERHANG_ALPHA * (1.0 - (y / OVERHANG_REACH).clamp(0.0, 1.0)).powf(OVERHANG_EASE)
}

/// The overhang: the eased gradient above plus the softer inset
/// `0 16px 24px −12px` black at 0.55, in the display's padding box (radius 7).
fn render_overhang(w: i32, h: i32, radius: f32, s: f32) -> Option<vg::Image> {
    let mut surface = vg::surfaces::raster_n32_premul((w.max(1), h.max(1)))?;
    let c = surface.canvas();
    c.clear(vg::Color::TRANSPARENT);
    let r = vg::Rect::from_xywh(0.0, 0.0, w as f32, h as f32);
    let rr = gfx::rrect(r, radius);
    c.save();
    c.clip_rrect(rr, vg::ClipOp::Intersect, true);
    let n = (OVERHANG_REACH / OVERHANG_STEP) as usize;
    let ys: Vec<f32> = (0..=n).map(|k| k as f32 * OVERHANG_STEP).collect();
    let colors: Vec<Rgba> = ys.iter().map(|y| Rgba::black(overhang_alpha(*y))).collect();
    let pos: Vec<f32> = ys.iter().map(|y| y / OVERHANG_REACH).collect();
    c.draw_rect(
        vg::Rect::from_xywh(0.0, 0.0, w as f32, OVERHANG_REACH * s),
        &gfx::shaded(gfx::linear((0.0, 0.0), (0.0, OVERHANG_REACH * s), &colors, Some(&pos))),
    );
    c.restore();
    gfx::css_inset_shadow(c, &rr, 0.0, 16.0 * s, 24.0 * s, -12.0 * s, Rgba::black(0.55));
    Some(surface.image_snapshot())
}

#[cfg(test)]
mod overhang_tests {
    /// G11: the board's stops (`fixups`: .600 at 0, .495 at 4, .183 at 20,
    /// .028 at 36, 0 at 48).
    #[test]
    fn the_overhang_eases_out_over_48_px() {
        for (y, a) in [(0.0, 0.600), (4.0, 0.495), (20.0, 0.183), (36.0, 0.028), (48.0, 0.0)] {
            assert!((super::overhang_alpha(y) - a).abs() < 0.0015, "{y}: {}", super::overhang_alpha(y));
        }
    }
}

impl View for DisplayWell {
    fn element(&self) -> Option<&'static str> {
        Some("display")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseDown(MouseButton::Left) if Self::over_bpm(local_mouse(cx).0) => {
                let bpm = crate::tempo::shown_bpm(&self.s);
                self.scrub = Some(Scrub::Bpm(local_mouse(cx).1, bpm, false));
                cx.emit(AppEvent::GestureBegin);
                cx.capture();
                meta.consume();
            }
            WindowEvent::MouseDown(MouseButton::Left) if Self::over_meter(local_mouse(cx).0) => {
                let (x, y) = local_mouse(cx);
                let (tick, sig) = self.meter_now();
                self.scrub = Some(Scrub::Meter(y, Self::meter_part(x), sig, tick, false));
                cx.emit(AppEvent::GestureBegin);
                cx.capture();
                meta.consume();
            }
            WindowEvent::MouseMove(_, _) => {
                let (x, y) = local_mouse(cx);
                match self.scrub {
                    Some(Scrub::Bpm(y0, bpm0, dragging)) => {
                        if let Some(bpm) = bpm_scrub(y0, y, bpm0, cx.modifiers().shift(), dragging) {
                            self.scrub = Some(Scrub::Bpm(y0, bpm0, true));
                            cx.emit(AppEvent::SetBpm(bpm));
                        }
                    }
                    Some(Scrub::Meter(y0, part, sig0, tick, dragging)) => {
                        if let Some(sig) = meter_scrub(y0, y, sig0, part, dragging) {
                            self.scrub = Some(Scrub::Meter(y0, part, sig0, tick, true));
                            self.set_meter(tick, sig);
                            cx.needs_redraw();
                        }
                    }
                    None => {
                        let help = if Self::over_meter(x) {
                            self.s.arrangement.with_untracked(|a| meter_help(&a.meter, self.s.transport.with_untracked(|t| t.playhead_ticks)))
                        } else if Self::help_at(x) == crate::help_words::DISPLAY_LENGTH {
                            let range = self.s.time_sel.get_untracked().map(|t| (t.start, t.end)).or_else(|| self.s.arrangement.with_untracked(|a| a.selection_span()));
                            self.s.arrangement.with_untracked(|a| length_help(&a.meter, range))
                        } else {
                            Self::help_at(x).into()
                        };
                        cx.emit(AppEvent::HoverHelp(help));
                        let over = Self::editable_at(x);
                        if over != self.hover {
                            self.hover = over;
                            cx.emit(WindowEvent::SetCursor(if over.is_some() { CursorIcon::NsResize } else { CursorIcon::Default }));
                            cx.needs_redraw();
                        }
                    }
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) => {
                if let Some(scrub) = self.scrub.take() {
                    cx.emit(AppEvent::GestureEnd);
                    cx.release();
                    // A click (no drag) opens the cell's field: type a tempo
                    // (F8) or a time signature, Enter.
                    let x = local_mouse(cx).0;
                    match scrub {
                        Scrub::Bpm(_, _, false) if Self::over_bpm(x) => self.edit_cell(cx, BPM_CELL),
                        Scrub::Meter(.., false) if Self::over_meter(x) => self.edit_cell(cx, METER_CELL),
                        _ => {}
                    }
                }
            }
            WindowEvent::MouseDoubleClick(MouseButton::Left) if Self::editable_at(local_mouse(cx).0).is_some() => {
                if let Some(k) = Self::editable_at(local_mouse(cx).0) {
                    self.edit_cell(cx, k);
                }
                meta.consume();
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) if Self::over_bpm(local_mouse(cx).0) => {
                let steps = self.wheel.steps(crate::input::lines(we).1);
                if steps != 0 {
                    let bpm = crate::tempo::shown_bpm(&self.s);
                    cx.emit(AppEvent::SetBpm(bpm.round() + steps as f32));
                    cx.emit(AppEvent::Commit);
                }
                meta.consume();
            }
            WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) if Self::over_meter(local_mouse(cx).0) => {
                let steps = self.wheel.steps(crate::input::lines(we).1);
                if steps != 0 {
                    let (tick, sig) = self.meter_now();
                    self.set_meter(tick, meter_step(sig, Self::meter_part(local_mouse(cx).0), steps));
                    cx.emit(AppEvent::Commit);
                    cx.needs_redraw();
                }
                meta.consume();
            }
            WindowEvent::MouseLeave if self.hover.is_some() => {
                self.hover = None;
                cx.emit(WindowEvent::SetCursor(CursorIcon::Default));
                cx.needs_redraw();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Chrome);
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        // The well, its dividers and the labels: one image per size and scale.
        {
            let key = (r.width().round() as i32, r.height().round() as i32, (s * 100.0).round() as u32);
            let mut cache = self.static_layer.borrow_mut();
            if cache.as_ref().is_none_or(|(k, _)| *k != key) {
                *cache = render_display_static(key.0, key.1, s).map(|img| (key, img));
            }
            match cache.as_ref() {
                Some((_, img)) => {
                    canvas.draw_image(img, (r.left, r.top), None);
                }
                None => gfx::well(canvas, r, RADIUS_KEY_BIG * s, s),
            }
        }
        let t = DisplayText::of(&self.s);
        let lefts = Self::cell_lefts();
        let vb = Self::value_base(r.top, s);

        // 1. Indicators: play and loop icons over the format. Their glows are
        // blurs, so the cell is rendered once per state, not per time tick.
        {
            let key = (t.playing, t.looping, t.format_on, t.rate.clone(), t.bits.clone(), (s * 100.0).round() as u32);
            let mut cache = self.indicators.borrow_mut();
            if cache.as_ref().is_none_or(|(k, _)| *k != key) {
                *cache = render_indicators(&t, r.height(), s).map(|img| (key, img));
            }
            if let Some((_, img)) = cache.as_ref() {
                let pad = (IND_PAD * s).round();
                canvas.draw_image(img, ((r.left + lefts[0] * s).round() - pad, r.top), None);
            }
        }

        // 2–7. Value over label.
        let inter = gfx::font(Face::SemiBold, VALUE_PX * s);
        let mono_font = gfx::font(Face::MonoSemiBold, MONO_PX * s);
        // The widest digit, once per face (tabular figures).
        let (inter_cell, mono_cell) = (digit_cell(&inter), digit_cell(&mono_font));
        let cells: [(&str, &str, bool); 6] = [
            (&t.time, "TIME", false),
            (&t.position, "POSITION", true),
            (&t.start, "START", true),
            (&t.length, "LENGTH", true),
            (&t.bpm, "BPM", false),
            (&t.meter, "METER", false),
        ];
        for (k, (value, label, mono)) in cells.into_iter().enumerate() {
            let (cl, cw) = (r.left + lefts[k + 1] * s, CELL_W[k + 1] * s);
            let cx_ = cl + cw * 0.5;
            // Tabular figures: every digit in the widest digit's cell.
            let (mut f, mut cell) = if mono { (mono_font.clone(), mono_cell) } else { (inter.clone(), inter_cell) };
            // A long position (bar 100+) shrinks to fit its cell and margins.
            let room = cw + DIVIDER_MARGIN * s;
            let mut w = tabular_width(&f, cell, value);
            if w > room {
                f.set_size(f.size() * room / w);
                cell = digit_cell(&f);
                w = tabular_width(&f, cell, value);
            }
            // The cell being dragged, or under the pointer, is lit.
            let cell_k = k + 1;
            let pressed = match self.scrub {
                Some(Scrub::Bpm(..)) => Some(BPM_CELL),
                Some(Scrub::Meter(..)) => Some(METER_CELL),
                None => None,
            };
            let lit = pressed.or(self.hover) == Some(cell_k);
            let ink = if lit { Rgba::white(1.0) } else { TEXT_VALUE };
            draw_tabular(canvas, value, cx_ - w * 0.5, vb, &f, cell, ink);
            let _ = label;
        }

        // The overhang, over the values (inside the border).
        let hl = gfx::hairline(s);
        let inner = gfx::rrect(r.with_inset((hl, hl)), (RADIUS_KEY_BIG - 1.0) * s);
        self.overhang(canvas, inner, s);
    }
}

/// The widest digit's advance: tabular figures without OpenType features.
fn digit_cell(f: &vg::Font) -> f32 {
    ('0'..='9').map(|d| gfx::text_width(f, d.encode_utf8(&mut [0; 4]))).fold(0.0f32, f32::max)
}

fn tabular_width(f: &vg::Font, cell: f32, text: &str) -> f32 {
    text.chars().map(|c| if c.is_ascii_digit() { cell } else { gfx::text_width(f, c.encode_utf8(&mut [0; 4])) }).sum()
}

fn draw_tabular(canvas: &Canvas, text: &str, x: f32, base: f32, f: &vg::Font, cell: f32, ink: Rgba) {
    let mut x = x;
    let mut buf = [0u8; 4];
    for c in text.chars() {
        let g = c.encode_utf8(&mut buf);
        let gw = gfx::text_width(f, g);
        let w = if c.is_ascii_digit() { cell } else { gw };
        gfx::draw_text(canvas, g, x + (w - gw) * 0.5, base, f, ink);
        x += w;
    }
}

// ─────────────────────────────── CPU / MEMORY ───────────────────────────────

/// The read-out's width: "MEMORY" in full and a four-digit "MB" value, on the
/// 4 px grid (SN11; the mockup's 84 px held "MEM").
pub const CPU_MEM_W: f32 = 112.0;
/// Its two columns (AL1): CPU's, then MEMORY's after the gap, each value
/// centred over its caption.
pub const CPU_COL_W: f32 = 40.0;
pub const CPU_COL_GAP: f32 = SP_2;
pub const MEM_COL_W: f32 = CPU_MEM_W - CPU_COL_W - CPU_COL_GAP;
/// The values: Inter 600 13, `#E6E6E6`; the captions in the display's label
/// face (Inter 600 10, tracking .1em, `#808080`).
pub const STAT_VALUE_PX: f32 = 13.0;

/// CPU (the audio callback's load) and MEMORY (the process's private memory)
/// on the display's lines (AL1, d-2026-12-09-1): each value on the value
/// line (with 0:00.00, 1.1.1 and 150.00), its caption under it on the label
/// line (with TIME, POSITION and BPM); the read-out is the display's height,
/// level with it. A value there is none of reads "–", as the display's
/// empty cells do.
pub struct CpuMem {
    s: Signals,
}

impl CpuMem {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        let shown = RefCell::new(Self::values(&s));
        Self { s }
            .build(cx, |_| {})
            .class("cpu-mem")
            .id("cpu-mem")
            .hoverable(true)
            .width(Pixels(CPU_MEM_W))
            .height(Pixels(WELL_H))
            .bind(s.mem_mb, |mut h| h.needs_redraw())
            .bind(s.audio_load, move |mut h| {
                let v = Self::values(&s);
                if *shown.borrow() != v {
                    *shown.borrow_mut() = v;
                    h.needs_redraw();
                }
            })
    }

    fn values(s: &Signals) -> (String, String) {
        let (pct, hz) = s.audio_load.get_untracked();
        Self::texts(pct, hz, s.mem_mb.get_untracked())
    }

    /// The two values from the load (%, the output's rate: 0 when none runs)
    /// and the memory (MB, if known). F-38: with no output running the load
    /// isn't 0 %, it is not there: "–".
    pub fn texts(pct: u32, hz: u32, mem_mb: Option<u32>) -> (String, String) {
        let cpu = if hz == 0 { NONE.to_string() } else { format!("{pct}%") };
        let mem = mem_mb.map_or(NONE.to_string(), |mb| format!("{mb} MB"));
        (cpu, mem)
    }

    /// Where CPU and MEMORY are drawn (device px, in a read-out whose
    /// snapped top is `top`): (label baseline, value baseline) of each.
    pub fn bases(top: f32, s: f32) -> [(f32, f32); 2] {
        let line = (DisplayWell::label_base(top, s), DisplayWell::value_base(top, s));
        [line, line]
    }

    /// The columns' (left, width), logical px from the read-out's left.
    pub fn columns() -> [(f32, f32); 2] {
        [(0.0, CPU_COL_W), (CPU_COL_W + CPU_COL_GAP, MEM_COL_W)]
    }

    /// The rows as drawn, label and value (the state file's `cpu_mem`).
    pub fn rows(s: &Signals) -> [(&'static str, String); 2] {
        let (cpu, mem) = Self::values(s);
        [(LABELS[0], cpu), (LABELS[1], mem)]
    }
}

/// The read-out's labels, in full words (SN11: "MEM" read as an abbreviation).
pub const LABELS: [&str; 2] = ["CPU", "MEMORY"];
/// No value (an en dash, as the display's empty START and LENGTH).
pub const NONE: &str = "\u{2013}";

impl View for CpuMem {
    fn element(&self) -> Option<&'static str> {
        Some("cpu-mem")
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let _perf = crate::perf::scope(crate::perf::Span::Pills);
        let s = cx.scale_factor();
        let r = gfx::snap(cx.bounds().into());
        let vf = gfx::font(Face::SemiBold, STAT_VALUE_PX * s);
        let lf = gfx::font(Face::SemiBold, LABEL_PX * s);
        let ltr = LABEL_TRACKING * LABEL_PX * s;
        let bases = Self::bases(r.top, s);
        let cols = Self::columns();
        for (k, (label, value)) in Self::rows(&self.s).into_iter().enumerate() {
            let (left, w) = cols[k];
            let mid = r.left + (left + w * 0.5) * s;
            let vw = gfx::text_width(&vf, &value);
            gfx::draw_text(canvas, &value, (mid - vw * 0.5).round(), bases[k].1, &vf, TEXT_HI);
            let lw = gfx::tracked_width(label, &lf, ltr);
            gfx::draw_text_tracked(canvas, label, (mid - lw * 0.5).round(), bases[k].0, &lf, ltr, TEXT_LO);
        }
    }
}

/// The BPM a text field entry asks for, if it is a number in range.
pub fn parse_bpm(text: &str) -> Option<f32> {
    let v: f32 = text.trim().replace(',', ".").parse().ok()?;
    (v.is_finite()).then(|| v.clamp(Transport::MIN_BPM, Transport::MAX_BPM))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::TICKS_PER_BAR;

    #[test]
    fn formats() {
        let m = MeterMap::default();
        assert_eq!(position_text(&m, 0.0), "1.1.1");
        let t = (16 * TICKS_PER_BAR + PPQ + 2 * (PPQ / 4)) as f64;
        assert_eq!(position_text(&m, t), "17.2.3");
        assert_eq!(length_text(&m, 0, 2 * TICKS_PER_BAR), "2.0.0");
        assert_eq!(rate_text(48_000), "48k");
        assert_eq!(rate_text(44_100), "44.1k");
        assert_eq!(parse_bpm(" 128,5 "), Some(128.5));
        assert_eq!(parse_bpm("abc"), None);
    }

    #[test]
    fn cells_fill_the_display_symmetrically() {
        let l = DisplayWell::cell_lefts();
        let right = l[6] + CELL_W[6];
        // Centred within a pixel.
        assert!((l[0] - (DISPLAY_W - right)).abs() <= 1.0, "{l:?} {right}");
    }
}

#[cfg(test)]
#[path = "topbar_bpm_tests.rs"]
mod bpm_tests;

#[cfg(test)]
#[path = "topbar_meter_cell_tests.rs"]
mod meter_cell_tests;

#[cfg(test)]
#[path = "topbar_meter_tests.rs"]
mod meter_tests;

#[cfg(test)]
#[path = "topbar_short_bar_tests.rs"]
mod short_bar_tests;
