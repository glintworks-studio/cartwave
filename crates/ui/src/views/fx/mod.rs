//! An effect's card body in the device chain (DC4; `views::chain` draws the
//! card's box, title bar and activator around it).
//!
//! Every effect starts with the **generic card**: its parameters, in its
//! table's order (`devices::<effect>::PARAMS`), in columns of three cells.
//! A number is a knob, a switch an ON / OFF key, a choice a field naming
//! the option; each cell has its name above and (for a knob) its value
//! below, as Live's devices show a knob's name and value. Each effect's
//! own file (`chip_arp.rs` … `reverb.rs`) gives its layout; they all use
//! the generic one until the effect's ticket (DC5–DC7, DC10–DC13) lays out
//! its own (a meter, a curve, grouped controls).
//!
//! Geometry is logical px from the card's top-left, on the 4 px grid. The
//! card is as tall as the instrument (`DEVICE_H`): the same 40 px title bar
//! and the same recessed section from y 52 to 320.

pub mod chip_arp;
pub mod chord;
pub mod compressor;
pub mod delay;
pub mod limiter;
pub mod reverb;
pub mod scale;

use vizia::vg;

use super::gfx::{self, Face};
use crate::devices::{AudioEffect, Kind, MidiKind, Param, Unit};
use crate::theme::tokens::*;

/// The title bar's height (the instrument's header).
pub const HEADER_H: f32 = 40.0;
/// The recessed section: its top and height (the instrument's sections).
pub const SEC_Y: f32 = 52.0;
pub const SEC_H: f32 = 268.0;
/// The section's inset from the card's sides, and its own padding.
pub const SEC_X: f32 = SP_3;
pub const SEC_PAD: f32 = SP_3;
/// One control's cell: name, control, value.
pub const CELL_W: f32 = 64.0;
pub const CELL_H: f32 = 84.0;
/// Cells per column in the generic card (three fill the section).
pub const ROWS: usize = 3;
/// The narrowest card: room for the activator, a name and "OFF".
pub const MIN_W: f32 = 160.0;
/// The knob (the instrument's 40 px knob).
pub const KNOB_D: f32 = 40.0;
/// A switch's key and a choice's field.
pub const KEY_W: f32 = 48.0;
pub const FIELD_W: f32 = 56.0;
pub const CTL_H: f32 = 24.0;
/// The name line and the value line: 12 px each; the control between.
const LINE_H: f32 = 12.0;
const KNOB_TOP: f32 = 16.0;
const VALUE_TOP: f32 = 62.0;

/// One control in a card: parameter `param` (an index into the kind's
/// table) in cell (`col`, `row`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub param: usize,
    pub col: usize,
    pub row: usize,
}

/// A card's body: how many columns, and where each control is.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub cols: usize,
    pub cells: Vec<Cell>,
}

impl Layout {
    /// The card's width: the cells, the section's padding and inset, never
    /// under [`MIN_W`] (always on the 4 px grid).
    pub fn width(&self) -> f32 {
        (2.0 * (SEC_X + SEC_PAD) + self.cols as f32 * CELL_W).max(MIN_W)
    }

    /// A cell's rect, card-local (x, y, w, h): the columns centred in the
    /// section, rows from its top padding.
    pub fn cell_rect(&self, c: &Cell) -> (f32, f32, f32, f32) {
        let inner = self.width() - 2.0 * SEC_X;
        let x0 = SEC_X + ((inner - self.cols as f32 * CELL_W) * 0.5 / SP_1).floor() * SP_1;
        (x0 + c.col as f32 * CELL_W, SEC_Y + SEC_PAD + c.row as f32 * CELL_H, CELL_W, CELL_H)
    }

    /// The control's own rect inside its cell (knob, key or field).
    pub fn control_rect(&self, c: &Cell, p: &Param) -> (f32, f32, f32, f32) {
        let (x, y, w, _) = self.cell_rect(c);
        let cw = match p.unit {
            Unit::Switch => KEY_W,
            Unit::Choice(_) => FIELD_W,
            _ => KNOB_D,
        };
        let ch = if matches!(p.unit, Unit::Switch | Unit::Choice(_)) { CTL_H } else { KNOB_D };
        (x + (w - cw) * 0.5, y + KNOB_TOP + (KNOB_D - ch) * 0.5, cw, ch)
    }

    /// The cell at a card-local point.
    pub fn cell_at(&self, x: f32, y: f32) -> Option<Cell> {
        self.cells.iter().copied().find(|c| {
            let (cx, cy, cw, ch) = self.cell_rect(c);
            x >= cx && x < cx + cw && y >= cy && y < cy + ch
        })
    }
}

/// The generic card: the parameters in table order, in columns of [`ROWS`].
pub fn generic(kind: Kind) -> Layout {
    let n = kind.params().len();
    let cells = (0..n).map(|i| Cell { param: i, col: i / ROWS, row: i % ROWS }).collect();
    Layout { cols: n.div_ceil(ROWS).max(1), cells }
}

/// The layout of a kind's card (its own file decides).
pub fn layout(kind: Kind) -> Layout {
    match kind {
        Kind::Midi(MidiKind::ChipArp) => chip_arp::layout(),
        Kind::Midi(MidiKind::Chord) => chord::layout(),
        Kind::Midi(MidiKind::Scale) => scale::layout(),
        Kind::Audio(AudioEffect::Compressor) => compressor::layout(),
        Kind::Audio(AudioEffect::Limiter) => limiter::layout(),
        Kind::Audio(AudioEffect::Delay) => delay::layout(),
        Kind::Audio(AudioEffect::Reverb) => reverb::layout(),
    }
}

// ───────────────────────────── values ─────────────────────────────

/// Whether a knob moves on a log scale: a time, a frequency or a ratio,
/// whose range spans decades (20 Hz to 20 kHz on a straight knob would
/// leave the low end in its first degree).
fn log_scale(p: &Param) -> bool {
    matches!(p.unit, Unit::Ms | Unit::Seconds | Unit::Hz | Unit::Ratio) && p.min > 0.0 && p.max / p.min >= 10.0
}

/// A value's place on its knob, 0 to 1.
pub fn to_norm(p: &Param, v: f32) -> f32 {
    if p.max <= p.min {
        return 0.0;
    }
    let v = v.clamp(p.min, p.max);
    if log_scale(p) {
        (v / p.min).ln() / (p.max / p.min).ln()
    } else {
        (v - p.min) / (p.max - p.min)
    }
}

/// The value at a knob place (0 to 1), made a value the parameter holds.
pub fn from_norm(p: &Param, n: f32) -> f32 {
    let n = n.clamp(0.0, 1.0);
    let v = if log_scale(p) { p.min * (p.max / p.min).powf(n) } else { p.min + n * (p.max - p.min) };
    p.clamp(v)
}

/// How many steps a stepped parameter has (`None`: continuous, or so many
/// steps that a drag moves it by its place on the knob).
pub fn steps(p: &Param) -> Option<usize> {
    (p.step > 0.0).then(|| ((p.max - p.min) / p.step).round() as usize).filter(|n| *n <= 96)
}

/// One step up (`dir` 1) or down (−1): a stepped value's step, else a
/// hundredth of the knob.
pub fn nudge(p: &Param, v: f32, dir: i32) -> f32 {
    if steps(p).is_some() {
        p.clamp(v + dir as f32 * p.step)
    } else {
        from_norm(p, to_norm(p, v) + dir as f32 * 0.01)
    }
}

/// The minus sign the app shows (`state::format_db`).
const MINUS: char = '\u{2212}';

fn signed(v: f32, places: usize) -> String {
    let t = format!("{:.*}", places, v.abs());
    let zero = t.chars().all(|c| c == '0' || c == '.');
    if v < 0.0 && !zero {
        format!("{MINUS}{t}")
    } else {
        t
    }
}

/// A value as the card and the status bar show it.
pub fn value_text(p: &Param, v: f32) -> String {
    match p.unit {
        Unit::Db => format!("{} dB", signed(v, 1)),
        Unit::Ms if v >= 1000.0 => format!("{:.2} s", v / 1000.0),
        Unit::Ms if v < 10.0 => format!("{v:.1} ms"),
        Unit::Ms => format!("{v:.0} ms"),
        Unit::Seconds => format!("{v:.1} s"),
        Unit::Hz if v >= 1000.0 => format!("{:.1} kHz", v / 1000.0),
        Unit::Hz => format!("{v:.0} Hz"),
        Unit::Percent => format!("{v:.0} %"),
        Unit::Semitones => {
            let n = v.round() as i32;
            match n {
                0 => "0 st".into(),
                n if n > 0 => format!("+{n} st"),
                n => format!("{MINUS}{} st", -n),
            }
        }
        Unit::Frames => {
            let n = v.round() as i32;
            if n == 1 { "1 frame".into() } else { format!("{n} frames") }
        }
        Unit::Beats => {
            let q = (v * 4.0).round() as i32;
            let (whole, part) = (q / 4, q % 4);
            let frac = ["", " ¼", " ½", " ¾"][part as usize];
            match (whole, part) {
                (0, _) => format!("{} beat", frac.trim()),
                (1, 0) => "1 beat".into(),
                (w, _) => format!("{w}{frac} beats"),
            }
        }
        Unit::Ratio => format!("{v:.1} : 1"),
        Unit::Count => format!("{}", v.round() as i32),
        Unit::Switch => if v >= 0.5 { "On" } else { "Off" }.into(),
        Unit::Choice(o) => o.get(v.round().max(0.0) as usize).map_or(String::new(), |c| c.name.to_string()),
    }
}

/// A control's hover line: the device, the name, the value and how to
/// change it.
pub fn help(kind: Kind, p: &Param, v: f32) -> String {
    let how = match p.unit {
        Unit::Switch => "click to switch it",
        Unit::Choice(_) => "click for the next one (Shift: the one before), drag or wheel to step",
        _ => "drag up or down (Shift: finer), wheel or ↑ ↓ to step, double-click or Delete for the default",
    };
    // A device's own words for a value (DC7: Scale's Degrees).
    let note = match kind {
        Kind::Midi(MidiKind::Scale) => scale::note(p, v).map(|n| format!(" · {n}")),
        _ => None,
    };
    format!("{} · {}: {}{} · {how}", kind.name(), p.name, value_text(p, v), note.unwrap_or_default())
}

// ───────────────────────────── drawing ─────────────────────────────

/// Draws a card's body: the recessed section and every control, at scale
/// `s` on a canvas whose origin is the card's top-left. `off`: the device
/// is switched off (its controls at 40 %, as the instrument's inert knobs).
pub fn draw_body(c: &vg::Canvas, kind: Kind, values: &[f32], lay: &Layout, hover: Option<usize>, off: bool, s: f32) {
    let at = |x: f32, y: f32, w: f32, h: f32| vg::Rect::from_xywh(x * s, y * s, w * s, h * s);
    let w = lay.width();
    super::device::section(c, &at, SEC_X, w - 2.0 * SEC_X, "", s);
    let params = kind.params();
    let lbl = gfx::font(Face::SemiBold, 10.0 * s);
    let fv = gfx::font(Face::SemiBold, 11.0 * s);
    for cell in &lay.cells {
        let Some(p) = params.get(cell.param) else { continue };
        let v = values.get(cell.param).copied().unwrap_or(p.default);
        let (x, y, cw, _) = lay.cell_rect(cell);
        let hovered = hover == Some(cell.param);
        let r = at(x, y, cw, CELL_H);
        if off {
            c.save_layer_alpha_f(r, 0.4);
        } else {
            c.save();
        }
        // The name, above.
        let name = p.name.to_uppercase();
        let base = gfx::css_baseline(&lbl, y * s, LINE_H * s);
        let maxw = (cw - SP_1) * s;
        let tw = gfx::tracked_width(&name, &lbl, 0.8 * s).min(maxw);
        let ink = if hovered { TEXT_HI } else { DEVICE_INK_LO };
        if gfx::tracked_width(&name, &lbl, 0.8 * s) <= maxw {
            gfx::draw_text_tracked(c, &name, ((x + cw * 0.5) * s - tw * 0.5).round(), base.round(), &lbl, 0.8 * s, ink);
        } else {
            gfx::draw_text_clipped(c, &name, ((x + SP_1 * 0.5) * s).round(), base.round(), maxw, &lbl, ink);
        }
        // The control.
        let (kx, ky, kw, kh) = lay.control_rect(cell, p);
        let kr = at(kx, ky, kw, kh);
        match p.unit {
            Unit::Switch => {
                super::device::key_body(c, kr, s, hovered);
                let on = v >= 0.5;
                let t = if on { "ON" } else { "OFF" };
                let tw = gfx::text_width(&fv, t);
                // Lime only for a switched-on state (VISUAL-SPEC §13).
                gfx::draw_text(c, t, (kr.center_x() - tw * 0.5).round(), gfx::baseline_for_center(&fv, kr.center_y()).round(), &fv, if on { ACCENT } else { TEXT_MID });
            }
            Unit::Choice(_) => {
                super::device::field_body(c, kr, s, hovered);
                let t = value_text(p, v);
                let room = kr.width() - 2.0 * SP_1 * s;
                let tw = gfx::fitted_width(&t, room, &fv);
                gfx::draw_text_clipped(c, &t, (kr.center_x() - tw * 0.5).round(), gfx::baseline_for_center(&fv, kr.center_y()).round(), room, &fv, TEXT_HI);
            }
            _ => {
                super::device::knob(c, (kr.center_x(), kr.center_y()), KNOB_D, to_norm(p, v), s, false);
                let t = value_text(p, v);
                let vb = gfx::css_baseline(&fv, (y + VALUE_TOP) * s, LINE_H * s);
                let room = (cw - SP_1) * s;
                let tw = gfx::fitted_width(&t, room, &fv);
                gfx::draw_text_clipped(c, &t, ((x + cw * 0.5) * s - tw * 0.5).round(), vb.round(), room, &fv, if hovered { TEXT_HI } else { TEXT_MID });
            }
        }
        c.restore();
    }
}
