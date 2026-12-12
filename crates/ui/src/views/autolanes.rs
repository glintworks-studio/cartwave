//! Automation lanes in the arrangement (Batch 5; Live 12 manual ch. 26,
//! UX.md §5.6): their geometry, drawing (VISUAL-SPEC.md §14) and the editor
//! that turns mouse gestures into envelope edits.
//!
//! - **Lanes** sit under each track's row in Automation Mode (A), one row
//!   height each (the headers' row heights). A locked track's lanes draw
//!   **steps**: the value quantised at each frame tick, what the chip plays.
//! - **Editing** (the reference's breakpoint behaviour): a click on the line
//!   adds a breakpoint; a click on a breakpoint deletes it (VISION.md, R108);
//!   a drag moves one (snapped unless bypassed), replacing the ones it passes
//!   at the drop; a drag near a segment moves it and Alt-drag bends it
//!   (`lane_gesture`); a drag elsewhere selects time (its envelope then moves,
//!   copies, pastes and deletes); a double-click away from the line adds a
//!   point (R106). In **Draw Mode** (B) a drag draws steps at the grid, or
//!   freehand (`lane_draw`). Every gesture is one undo step (`GestureBegin` …
//!   `GestureEnd`, or a `Commit`).
//! - **Snap to Grid** (Cmd+4; manual 6.10, 26.6.2): on, the lanes show the
//!   rows' grid lines (`lane_grid`) and times snap; off, no lines and no
//!   snapping. The bypass key inverts it while held (`snap`).
//! - **Text**: Inter only (">"-style "›" separators; the chevron is drawn).
//! - **Colours**: the warm white line and dots, grey when overridden, a
//!   neutral selection; never lime, never the track colour.

use vizia::prelude::*;
use vizia::vg;

use super::gfx::{self, Face};
use super::lane_draw::Stroke;
use super::lane_gesture::{self, Drag, Grab};
use super::lane_warp::{self, Handles, WarpDrag};
use crate::automation::{self as au, AutoKey, AutoOwner, Envelope, Pt};
use crate::params::Param;
use crate::state::{self, Arrangement};
use crate::theme::tokens::*;
use crate::Signals;

/// One shown lane: where it is and what it automates.
#[derive(Clone, Debug)]
pub struct LaneGeo {
    /// The track row it belongs to (`usize::MAX`: Main).
    pub track: usize,
    /// Its place among the track's lanes.
    pub k: usize,
    pub key: AutoKey,
    pub param: Param,
    /// Lane space (logical px from the first row's top; Main: the view's).
    pub top: f32,
    pub h: f32,
    /// Quantised per frame (a locked track).
    pub stepped: bool,
    pub overridden: bool,
}

impl LaneGeo {
    /// The value area's y for value `v`.
    pub fn y_of(&self, v: f32) -> f32 {
        let (t, b) = (self.top + AUTO_INSET, self.top + self.h - AUTO_INSET - 1.0);
        b - au::norm(&self.param, v) * (b - t)
    }

    /// The value at y (snapped to the parameter's steps).
    pub fn v_of(&self, y: f32) -> f32 {
        let (t, b) = (self.top + AUTO_INSET, self.top + self.h - AUTO_INSET - 1.0);
        au::denorm(&self.param, ((b - y) / (b - t).max(1.0)).clamp(0.0, 1.0))
    }

    pub fn contains(&self, y: f32) -> bool {
        y >= self.top && y < self.top + self.h
    }
}

/// Every lane shown in the arrangement now (Automation Mode on).
pub fn lanes(a: &Arrangement) -> Vec<LaneGeo> {
    let mut out = Vec::new();
    if !a.auto_mode {
        return out;
    }
    for i in 0..a.lanes.len() {
        let l = &a.lanes[i];
        let owner = AutoOwner::Track(l.id);
        let reg = au::registry_for(&a.lanes, owner).unwrap_or_default();
        let top = a.lane_top(i);
        for (k, id) in a.auto_lanes(i).into_iter().enumerate() {
            let Some(param) = reg.iter().find(|p| p.id == id).cloned() else { continue };
            // A device's discrete parameters draw as steps (manual 26.6.1:
            // no diagonals); its continuous ones as the line, wherever the
            // track plays (an audio effect takes it off the console: K-07).
            let stepped = if crate::params::DeviceParamId::parse(param.id).is_some() { param.stepped } else { l.channel.is_some() };
            let key = (owner, id);
            let overridden = a.automation.overridden.contains(&key);
            out.push(LaneGeo { track: i, k, key, param, top: top + l.pitch() * (k + 1) as f32, h: l.pitch() - state::ROW_HAIRLINE, stepped, overridden });
        }
    }
    out
}

/// Main's lanes, below its row (manual 26.5.2, 26.9.1), one row height each:
/// tops from the Main row's top. Song Tempo's lane shows its range.
pub fn main_lanes(a: &Arrangement) -> Vec<LaneGeo> {
    let reg = au::registry_in(a, AutoOwner::Main).unwrap_or_default();
    let mut out = Vec::new();
    for (k, id) in a.auto_lanes(usize::MAX).into_iter().enumerate() {
        // A lane of a device Main no longer has is skipped.
        let Some(mut param) = reg.iter().find(|p| p.id == id).cloned() else { continue };
        if param.id == crate::tempo::ID {
            (param.min, param.max) = crate::tempo::range(a);
        }
        let key = (AutoOwner::Main, id);
        let overridden = a.automation.overridden.contains(&key);
        let top = super::main_track::MAIN_TOTAL_H + super::main_track::MAIN_LANE_PITCH * k as f32;
        let stepped = crate::params::DeviceParamId::parse(param.id).is_some() && param.stepped;
        out.push(LaneGeo { track: usize::MAX, k, key, param, top, h: super::main_track::MAIN_ROW_H, stepped, overridden });
    }
    out
}

/// The menu of lane `k` of `row` (`usize::MAX`: Main): what it can show, then
/// "Show Automated Parameters Only" (the reference has it at the list's
/// bottom: manual 26.5.2). The reference picks a lane's parameter with two
/// choosers, Device then Control (26.5.2); ours is one list of "Device ›
/// Control" items, grouped by device: the track's (Mixer, Chip Synth), then
/// each device of its chain in signal order, a separator before each.
pub fn chooser_menu(a: &Arrangement, row: usize, k: usize) -> Vec<state::MenuItem> {
    use state::{MenuAction, MenuItem};
    let owner = au::row_owner(&a.lanes, row);
    let reg = owner.and_then(|o| au::registry_in(a, o)).unwrap_or_default();
    let cur = a.auto_lanes(row).get(k).cloned();
    let item = |i: usize, p: &Param| {
        // An automated parameter is marked (the dot, as on its control).
        let label = format!("{}{}", lane_label(p), if owner.is_some_and(|o| a.automation.has(o, p.id)) { " (automated)" } else { "" });
        MenuItem::new(MenuAction::AutoParam(row, k, i), label).checked(cur.as_deref() == Some(p.id))
    };
    let mut v: Vec<MenuItem> = Vec::with_capacity(reg.len() + 2);
    let mut device = None;
    for (i, p) in reg.iter().enumerate() {
        // The action keeps the registry's index (`auto_lane_choose`).
        let d = crate::params::DeviceParamId::parse(p.id).map(|d| d.device);
        if d.is_some() && d != device {
            v.push(MenuItem::sep());
        }
        device = d;
        v.push(item(i, p));
    }
    v.push(MenuItem::sep());
    v.push(MenuItem::new(MenuAction::AutoShowAutomated(row), "Show Automated Parameters Only"));
    v
}

/// The value the parameter has without automation (the dashed line).
pub fn static_value(a: &Arrangement, (master_db, bpm): (f32, f32), g: &LaneGeo) -> f32 {
    if g.param.id == crate::tempo::ID {
        return bpm;
    }
    // A device's parameter: its own value (Device On: 1 on, 0 off).
    if let Some(p) = crate::params::DeviceParamId::parse(g.param.id) {
        let d = a.chain(g.key.0).and_then(|c| p.device_in(c));
        return match (d, p.param) {
            (Some(d), Some(i)) => d.values[i],
            (Some(d), None) => f32::from(u8::from(d.on)),
            (None, _) => g.param.default,
        };
    }
    let Some(l) = a.lanes.get(g.track) else { return if master_db.is_finite() { master_db } else { au::DB_FLOOR } };
    let pid = |id: &str| crate::automation::target_of(id, l.voice).and_then(|t| if let chip::auto::AutoTarget::Chip(p) = t { Some(p) } else { None });
    match g.param.id {
        "track.gain" => {
            if l.vol_db.is_finite() {
                l.vol_db
            } else {
                au::DB_FLOOR
            }
        }
        "track.pan" => l.pan as f32,
        "voice.unison" => l.unison.voices as f32,
        "voice.detune" => l.unison.detune as f32,
        "voice.drift" => l.unison.drift as f32,
        id => match pid(id) {
            Some(p) => l.params[p as usize] as f32,
            None => g.param.default,
        },
    }
}

/// The value the lane's header shows at `tick`.
fn value_at(a: &Arrangement, (master_db, bpm): (f32, f32), g: &LaneGeo, tick: f64) -> f32 {
    match a.automation.get(&g.key) {
        Some(e) if !g.overridden => {
            let v = e.value_at(tick).unwrap_or(0.0);
            if g.stepped { au::quantised(&g.param, v) } else { v }
        }
        _ => static_value(a, (master_db, bpm), g),
    }
}

/// A value as the lane header shows it.
pub fn value_text(p: &Param, v: f32) -> String {
    if let Some(d) = crate::params::DeviceParamId::parse(p.id) {
        return device_value_text(d, v);
    }
    match p.id {
        "track.gain" | "main.gain" => crate::state::format_db(if v <= au::DB_FLOOR { f32::NEG_INFINITY } else { v }),
        "track.pan" => crate::state::format_pan(v.round() as i8),
        "track.active" | "chip.loop" | "macro.gate" => if v >= 0.5 { "On" } else { "Off" }.into(),
        crate::tempo::ID => format!("{v:.2}"),
        _ if p.stepped => format!("{}", v.round() as i32),
        _ => format!("{v:.1}"),
    }
}

/// A device parameter's value as its lane header shows it, in its unit.
fn device_value_text(d: crate::params::DeviceParamId, v: f32) -> String {
    use crate::devices::Unit;
    let Some(p) = crate::params::device_table_param(d) else { return if v >= 0.5 { "On" } else { "Off" }.into() };
    let v = p.clamp(v);
    match p.unit {
        Unit::Switch => if v >= 0.5 { "On" } else { "Off" }.into(),
        Unit::Choice(o) => o.get(v.round() as usize).map_or_else(String::new, |c| c.name.to_string()),
        Unit::Db => format!("{v:.1} dB"),
        Unit::Ms if v < 10.0 => format!("{v:.1} ms"),
        Unit::Ms => format!("{v:.0} ms"),
        Unit::Seconds => format!("{v:.2} s"),
        Unit::Hz => format!("{v:.0} Hz"),
        Unit::Percent => format!("{v:.0} %"),
        Unit::Semitones => format!("{:+} st", v.round() as i32),
        Unit::Frames => format!("{} fr", v.round() as i32),
        Unit::Beats => format!("{v:.2}"),
        Unit::Ratio => format!("{v:.1} : 1"),
        Unit::Count => format!("{}", v.round() as i32),
    }
}

/// The lane's label: "Device ▸ Parameter" (Live's two choosers, as one). A
/// device's parameter names its device ("Delay ▸ Mix").
pub fn lane_label(p: &Param) -> String {
    let device = match crate::params::DeviceParamId::parse(p.id) {
        Some(d) => d.kind.name(),
        None if p.id.starts_with("track.") || p.id.starts_with("main.") || p.id == crate::tempo::ID => "Mixer",
        None => "Chip Synth",
    };
    format!("{device} \u{203A} {}", p.name)
}

// ───────────────────────────── Drawing ─────────────────────────────

/// Draws `lanes` (lane-space tops; `y0`: the screen y of lane space 0, px)
/// with their envelopes, over `rect` (the lanes' screen area).
#[allow(clippy::too_many_arguments)]
pub fn draw(canvas: &vg::Canvas, a: &Arrangement, (master_db, bpm): (f32, f32), lanes: &[LaneGeo], rect: vg::Rect, y0: f32, s: f32, ed: &Editor) {
    let view = a.view;
    let x_of = |t: f64| rect.left + view.tick_to_x(t) as f32 * s;
    let t_of = |x: f32| view.x_to_tick(((x - rect.left) / s) as f64).max(0.0);
    let hl = gfx::hairline(s);
    for g in lanes {
        let top = y0 + g.top * s;
        let band = vg::Rect::from_ltrb(rect.left, top.round(), rect.right, (top + g.h * s).round());
        if band.bottom < rect.top || band.top > rect.bottom {
            continue;
        }
        ed.grid.draw(canvas, &view, band, s, &a.grid_in());
        canvas.draw_rect(vg::Rect::from_ltrb(rect.left, band.bottom, rect.right, band.bottom + hl), &gfx::fill(LINE));
        // The lane's time selection: a neutral wash.
        if let Some(sel) = ed.sel.as_ref().filter(|s| s.key == g.key) {
            let r = vg::Rect::from_ltrb(x_of(sel.t0 as f64).round(), band.top, x_of(sel.t1 as f64).round(), band.bottom);
            canvas.draw_rect(r, &gfx::fill(Rgba::white(0.06)));
            let edge = gfx::fill(Rgba::white(0.18));
            canvas.draw_rect(vg::Rect::from_xywh(r.left, r.top, hl, r.height()), &edge);
            canvas.draw_rect(vg::Rect::from_xywh(r.right - hl, r.top, hl, r.height()), &edge);
        }
        let sy = |v: f32| y0 + g.y_of(v) * s;
        let env = a.automation.get(&g.key);
        let col = if g.overridden { AUTO_OVERRIDDEN } else { AUTO_LINE };
        let w = AUTO_LINE_W * s;
        let Some(env) = env else {
            // No automation: the control's own value, dashed and dim.
            let y = sy(static_value(a, (master_db, bpm), g)).round() + 0.5;
            let mut x = rect.left;
            let dash = gfx::fill(AUTO_LINE.with_alpha(0.35));
            while x < rect.right {
                canvas.draw_rect(vg::Rect::from_xywh(x, y - w * 0.5, 6.0 * s, w), &dash);
                x += 10.0 * s;
            }
            continue;
        };
        let (left_t, right_t) = (t_of(rect.left), t_of(rect.right));
        let r = AUTO_POINT_D * 0.5 * s;
        // Band-local y (the cached paths move with the band: scrolling
        // rebuilds nothing).
        let sy = |v: f32| sy(v) - top;
        let ck = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            env.points_hash().hash(&mut h);
            for f in [x_of(0.0), x_of(960_000.0), rect.left, rect.right, g.h, s, bpm, r] {
                f.to_bits().hash(&mut h);
            }
            g.stepped.hash(&mut h);
            h.finish()
        };
        let mut cache = ed.cache.borrow_mut();
        if cache.get(&g.key).is_none_or(|c| c.0 != ck) {
        let mut path = vg::PathBuilder::new();
        if g.stepped {
            // What the chip plays: the value quantised per frame tick (one
            // sample per pixel column at least).
            let frame = 960.0 * bpm as f64 / 60.0 / chip::tables::FRAME_HZ_NTSC;
            let px_t = view.px_to_ticks(1.0).max(1e-6);
            let step = frame.max(px_t);
            let mut t = (left_t / frame).floor() * frame;
            let mut last: Option<f32> = None;
            while t <= right_t + step {
                let v = au::quantised(&g.param, env.value_at(t).unwrap_or(0.0));
                let (x, y) = (x_of(t), sy(v));
                match last {
                    None => path.move_to((x, y)),
                    Some(lv) if lv != v => {
                        path.line_to((x, sy(lv)));
                        path.line_to((x, y))
                    }
                    _ => &mut path,
                };
                last = Some(v);
                t += step;
            }
            if let Some(lv) = last {
                path.line_to((rect.right, sy(lv)));
            }
        } else {
            let pts = &env.points;
            let first = pts.partition_point(|p| (p.t as f64) < left_t).saturating_sub(1);
            path.move_to((rect.left, sy(env.value_at(left_t).unwrap_or(0.0))));
            for i in first..pts.len() {
                let p = pts[i];
                if p.t as f64 > right_t {
                    path.line_to((x_of(p.t as f64), sy(p.v)));
                    break;
                }
                if p.t as f64 >= left_t {
                    path.line_to((x_of(p.t as f64), sy(p.v)));
                }
                // A curved segment in pieces.
                if p.c != 0.0 {
                    if let Some(n) = pts.get(i + 1) {
                        for j in 1..16 {
                            let t = p.t as f64 + (n.t as f64 - p.t as f64) * j as f64 / 16.0;
                            if t >= left_t && t <= right_t {
                                path.line_to((x_of(t), sy(env.value_at(t).unwrap_or(p.v))));
                            }
                        }
                    }
                }
            }
            if pts.last().is_some_and(|p| (p.t as f64) < right_t) {
                path.line_to((rect.right, sy(pts.last().unwrap().v)));
            }
        }
        // Breakpoints: 6 px dots (cull to the visible range). When zoomed far
        // out, dots closer than 3 px are skipped (the line shows them).
        let mut dots = vg::PathBuilder::new();
        let lo = env.points.partition_point(|p| (p.t as f64) < left_t);
        let hi = env.points.partition_point(|p| (p.t as f64) <= right_t);
        let mut last_x = f32::NEG_INFINITY;
        for p in &env.points[lo..hi] {
            let x = x_of(p.t as f64);
            if x - last_x < 3.0 * s {
                continue;
            }
            last_x = x;
            dots.add_circle((x, sy(p.v)), r, None);
        }
        cache.insert(g.key.clone(), (ck, path.detach(), dots.detach()));
        }
        let (_, line, dots) = &cache[&g.key];
        canvas.save();
        canvas.clip_rect(band, None, None);
        canvas.translate((0.0, top));
        let mut paint = gfx::stroke(col, w);
        paint.set_anti_alias(true);
        canvas.draw_path(line, &paint);
        let mut fill = gfx::fill(col);
        fill.set_anti_alias(true);
        canvas.draw_path(dots, &fill);
        // The picked and hovered breakpoints over the cached dots.
        let marks = [
            (ed.picked.as_ref().filter(|(k, _)| *k == g.key).map(|(_, i)| *i), false),
            (ed.moving(&g.key), false),
            (ed.hover.as_ref().filter(|(k, _)| *k == g.key).and_then(|(_, i)| *i), true),
        ];
        for (i, hot) in marks.into_iter().filter_map(|(i, hot)| i.map(|i| (i, hot))) {
            let Some(p) = env.points.get(i) else { continue };
            let (x, y) = (x_of(p.t as f64), sy(p.v));
            if hot {
                canvas.draw_circle((x, y), r + 1.0 * s, &gfx::fill(col));
            } else {
                // Neutral selection: a white outline with a soft glow.
                canvas.draw_circle((x, y), r + 4.0 * s, &gfx::fill(Rgba::white(0.10)));
                canvas.draw_circle((x, y), r + 1.5 * s, &gfx::fill(Rgba::white(1.0)));
                canvas.draw_circle((x, y), r, &gfx::fill(col));
            }
        }
        if let Some(sel) = ed.sel.as_ref().filter(|s| s.key == g.key) {
            // In screen px, so the squares stay on whole ones.
            canvas.translate((0.0, -top));
            ed.handles.draw(canvas, a, g, (sel.t0, sel.t1), ((rect.left, y0), s), ed.warping());
        }
        canvas.restore();
    }
}

/// The lane header's text (inside the arrangement's header column). A
/// selected one's surface is lifted, as a selected track header's is.
#[allow(clippy::too_many_arguments)]
pub fn draw_header(canvas: &vg::Canvas, g: &LaneGeo, value: f32, r: vg::Rect, s: f32, last: bool, hover: Option<HeaderPart>, selected: bool) {
    canvas.draw_rect(r, &gfx::fill(if selected { AUTO_LANE_BG.lighten(HEADER_SELECTED) } else { AUTO_LANE_BG }));
    let f = gfx::font(Face::Medium, 11.0 * s);
    let fv = gfx::font(Face::MonoMedium, 10.0 * s);
    let label = lane_label(&g.param);
    let col = if hover == Some(HeaderPart::Chooser) { TEXT_HI } else { AUTO_LABEL };
    let base = (r.top + 18.0 * s).round();
    gfx::draw_text(canvas, &label, r.left + 16.0 * s, base, &f, col);
    // The chooser's chevron (drawn: Inter has no small down triangle).
    let cx0 = r.left + 16.0 * s + gfx::text_width(&f, &label) + 7.0 * s;
    let cy0 = base - 6.0 * s;
    let mut tri = vg::PathBuilder::new();
    tri.move_to((cx0, cy0));
    tri.line_to((cx0 + 6.0 * s, cy0));
    tri.line_to((cx0 + 3.0 * s, cy0 + 3.5 * s));
    tri.close();
    canvas.draw_path(&tri.detach(), &gfx::fill(col));
    let v = value_text(&g.param, value);
    gfx::draw_text(canvas, &v, r.left + 16.0 * s, (r.top + 34.0 * s).round(), &fv, if g.overridden { AUTO_OVERRIDDEN.lighten(0.25) } else { AUTO_LABEL });
    // − (hide) and, on the last lane, + (another parameter).
    for (part, glyph, x) in [(HeaderPart::Remove, "\u{2212}", r.right - 24.0 * s), (HeaderPart::Add, "+", r.right - 48.0 * s)] {
        if part == HeaderPart::Add && !last {
            continue;
        }
        let b = vg::Rect::from_xywh(x, r.top + 6.0 * s, 18.0 * s, 18.0 * s);
        let hot = hover == Some(part);
        canvas.draw_rrect(gfx::rrect(b, 4.0 * s), &gfx::fill(Rgba::white(if hot { 0.12 } else { 0.05 })));
        let gw = gfx::text_width(&f, glyph);
        gfx::draw_text(canvas, glyph, (b.center_x() - gw * 0.5).round(), gfx::baseline_for_center(&f, b.center_y()).round(), &f, if hot { TEXT_HI } else { AUTO_LABEL });
    }
    // Song Tempo: the two ends of the range its lane shows (manual 26.9.1).
    if g.param.id == crate::tempo::ID {
        for (part, text, x) in [(HeaderPart::RangeMin, format!("Min {:.0}", g.param.min), RANGE_X.0), (HeaderPart::RangeMax, format!("Max {:.0}", g.param.max), RANGE_X.1)] {
            let b = vg::Rect::from_xywh(r.left + x * s, r.top + RANGE_Y * s, RANGE_W * s, RANGE_H * s);
            let hot = hover == Some(part);
            canvas.draw_rrect(gfx::rrect(b, 4.0 * s), &gfx::fill(Rgba::white(if hot { 0.12 } else { 0.05 })));
            let tw = gfx::text_width(&fv, &text);
            gfx::draw_text(canvas, &text, (b.center_x() - tw * 0.5).round(), gfx::baseline_for_center(&fv, b.center_y()).round(), &fv, if hot { TEXT_HI } else { AUTO_LABEL });
        }
    }
}

/// The range boxes in Song Tempo's lane header (logical px, on the 4 px grid):
/// the lefts of the two, their top and size.
const RANGE_X: (f32, f32) = (16.0, 88.0);
const RANGE_Y: f32 = 44.0;
const RANGE_W: f32 = 64.0;
const RANGE_H: f32 = 16.0;

/// The range box at `(x, y)` (header-local logical px).
fn range_part(x: f32, y: f32) -> Option<HeaderPart> {
    let over = |left: f32| (left..left + RANGE_W).contains(&x) && (RANGE_Y..RANGE_Y + RANGE_H).contains(&y);
    match () {
        _ if over(RANGE_X.0) => Some(HeaderPart::RangeMin),
        _ if over(RANGE_X.1) => Some(HeaderPart::RangeMax),
        _ => None,
    }
}

/// The parts of a lane header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderPart {
    Chooser,
    Add,
    Remove,
    /// Song Tempo's range: its lower and upper end.
    RangeMin,
    RangeMax,
}

/// Which part of a header `(x, y)` (header-local logical px) is on.
pub fn header_part(w: f32, x: f32, y: f32, last: bool) -> Option<HeaderPart> {
    if (6.0..24.0).contains(&y) {
        if x >= w - 24.0 && x < w - 6.0 {
            return Some(HeaderPart::Remove);
        }
        if last && x >= w - 48.0 && x < w - 30.0 {
            return Some(HeaderPart::Add);
        }
    }
    (x >= 10.0 && x < w - 52.0 && y < 26.0).then_some(HeaderPart::Chooser)
}

/// The hover help for a lane (status bar). `snap`: Snap to Grid is on.
pub fn help(g: &LaneGeo, draw: bool, snap: bool) -> String {
    let key = if crate::shortcuts::MACOS { "Cmd" } else { "Alt" };
    let label = lane_label(&g.param);
    let mut t = match (draw, snap) {
        (true, true) => format!("{label}: Draw Mode draws steps at the grid ({key}: freehand, B turns it off)"),
        (true, false) => format!("{label}: Draw Mode draws freehand, Snap to Grid is off ({key}: steps at the grid, B turns it off)"),
        (false, _) => format!(
            "{label}: click the line to add a breakpoint · click a breakpoint to delete it · drag to move it (Shift: fine, {key}: {} the grid) · Alt-drag a segment to curve it · drag in the lane to select time",
            if snap { "off" } else { "on" }
        ),
    };
    if g.stepped {
        t.push_str(" · stepped: plays per frame at the chip's steps");
    }
    if g.overridden {
        t.push_str(" · overridden by hand: Re-Enable Automation in the transport");
    }
    t
}

// ───────────────────────────── The editor ─────────────────────────────

/// A time selection in one lane.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneSel {
    pub key: AutoKey,
    pub t0: u32,
    pub t1: u32,
}

#[derive(Clone, Debug)]
enum Gesture {
    /// A press on breakpoint `i`: a click deletes it, a drag moves it.
    Point { key: AutoKey, i: usize, drag: Drag, moved: bool },
    /// A press near a segment, or with Shift on it: a drag moves it
    /// (`click`: where a click puts the insert marker).
    Segment { key: AutoKey, drag: Drag, click: Option<u32> },
    /// Alt-drag on the segment starting at `i`.
    Curve { key: AutoKey, i: usize, press_y: f32, orig: f32, rising: bool },
    /// A press on the line: a click adds a point there; a drag (it was
    /// added on press) moves it.
    Added { key: AutoKey, i: usize, drag: Drag, moved: bool },
    /// Draw Mode: steps at the grid, or freehand, while dragging.
    Draw { key: AutoKey, stroke: Stroke },
    /// A drag selecting time in a lane.
    Select { key: AutoKey, t0: u32, press: (f32, f32), moved: bool },
    /// Dragging the selected time's envelope.
    MoveSel { key: AutoKey, sel: (u32, u32), press_x: f32, base: Envelope },
    /// A handle of the selected time: stretch or skew (manual 26.7.2).
    Warp { key: AutoKey, drag: Box<WarpDrag> },
}

/// The editing state one view keeps (the arrangement, the Main row).
#[derive(Default)]
pub struct Editor {
    gesture: Option<Gesture>,
    /// The lane's selected time (Copy / Paste / Delete act on it).
    pub sel: Option<LaneSel>,
    /// The lane under the mouse and the breakpoint under it.
    pub hover: Option<(AutoKey, Option<usize>)>,
    /// The breakpoint last pressed (drawn selected).
    pub picked: Option<(AutoKey, usize)>,
    /// The selected time's stretch and skew handles.
    pub handles: Handles,
    /// The lanes' band with the grid lines.
    grid: super::lane_grid::Strip,
    /// Each lane's line and dots as paths in band-local coordinates, rebuilt
    /// only when the envelope, the view or the geometry changes: the
    /// arrangement redraws every frame while it plays, and rebuilt paths cost
    /// their building and Skia's tessellation each time (B5-D14).
    cache: std::cell::RefCell<std::collections::HashMap<AutoKey, (u64, vg::Path, vg::Path)>>,
}

impl Editor {
    pub fn busy(&self) -> bool {
        self.gesture.is_some()
    }

    /// The handle being dragged.
    fn warping(&self) -> Option<&WarpDrag> {
        match self.gesture.as_ref()? {
            Gesture::Warp { drag, .. } => Some(drag),
            _ => None,
        }
    }

    /// Hover over the selected time's handles (none in Draw Mode: its presses
    /// draw). Returns whether to redraw.
    pub fn hover_handles(&mut self, a: &Arrangement, lanes: &[LaneGeo], draw: bool, x: f32, y: f32) -> bool {
        let sel = self.sel.as_ref().filter(|_| !draw);
        let g = sel.and_then(|sl| lanes.iter().find(|g| g.key == sl.key));
        let changed = self.handles.hover(a, g, sel.map(|sl| (sl.t0, sl.t1)), x, y);
        // A press takes the handle, so a breakpoint under it isn't lit.
        if let Some(h) = self.hover.as_mut().filter(|_| self.handles.hot.is_some()) {
            h.1 = None;
        }
        changed
    }

    /// The mouse left the view: no handles. Returns whether to redraw.
    pub fn leave(&mut self, a: &Arrangement) -> bool {
        self.handles.hover(a, None, None, 0.0, 0.0)
    }

    /// The breakpoint a gesture is moving on lane `key`.
    fn moving(&self, key: &AutoKey) -> Option<usize> {
        match self.gesture.as_ref()? {
            Gesture::Point { key: k, i, moved: true, .. } | Gesture::Added { key: k, i, moved: true, .. } if k == key => Some(*i),
            _ => None,
        }
    }

    /// The breakpoint of `env` near screen-space (x, y) (lane-space px).
    fn point_at(a: &Arrangement, g: &LaneGeo, env: &Envelope, x: f32, y: f32) -> Option<usize> {
        let t0 = a.view.x_to_tick((x - AUTO_HIT_POINT) as f64);
        let t1 = a.view.x_to_tick((x + AUTO_HIT_POINT) as f64);
        let lo = env.points.partition_point(|p| (p.t as f64) < t0);
        let mut best: Option<(usize, f32)> = None;
        for (j, p) in env.points.iter().enumerate().skip(lo) {
            if p.t as f64 > t1 {
                break;
            }
            let (px, py) = (a.view.tick_to_x(p.t as f64) as f32, g.y_of(p.v));
            let d = ((px - x).powi(2) + (py - y).powi(2)).sqrt();
            if d <= AUTO_HIT_POINT && best.is_none_or(|b| d < b.1) {
                best = Some((j, d));
            }
        }
        best.map(|b| b.0)
    }

    /// Hover: the lane and breakpoint under the mouse (redraw on change).
    pub fn hover(&mut self, a: &Arrangement, lanes: &[LaneGeo], x: f32, y: f32) -> bool {
        let now = lanes.iter().find(|g| g.contains(y)).map(|g| {
            let i = a.automation.get(&g.key).and_then(|e| Self::point_at(a, g, e, x, y));
            (g.key.clone(), i)
        });
        let changed = now != self.hover;
        self.hover = now;
        changed
    }

    /// A left press at lane-space (x, y). Returns true when an automation
    /// lane took it (the caller captures the mouse).
    pub fn press(&mut self, cx: &mut EventContext, s: &Signals, lanes: &[LaneGeo], x: f32, y: f32) -> bool {
        let Some(g) = lanes.iter().find(|g| g.contains(y)).cloned() else { return false };
        let mods = *cx.modifiers();
        let draw = s.piano.with_untracked(|p| p.draw);
        let (snap_t, env) = s.arrangement.with_untracked(|a| {
            (a.snap_x(x, crate::input::bypass_snap(&mods)), a.automation.get(&g.key).cloned())
        });
        cx.emit(crate::AppEvent::EditorFocus(crate::shortcuts::Ctx::Arrangement));
        self.picked = None;
        if draw {
            self.sel = None;
            cx.emit(crate::AppEvent::GestureBegin);
            let mut stroke = Stroke::default();
            s.arrangement.update(|a| stroke.draw(a, &g, x, y, crate::input::bypass_snap(&mods)));
            self.gesture = Some(Gesture::Draw { key: g.key.clone(), stroke });
            return true;
        }
        // A handle of the selected time (manual 26.7.2) before what it is
        // drawn over: a press on one never deletes a breakpoint.
        if let (Some(sel), Some(e)) = (self.sel.as_ref().filter(|sl| sl.key == g.key).map(|sl| (sl.t0, sl.t1)), env.as_ref()) {
            let on = s.arrangement.with_untracked(|a| self.handles.quad(a, &g, sel).and_then(|q| lane_warp::hit(a, &g, &q, x, y)));
            if let Some(h) = on {
                cx.emit(crate::AppEvent::GestureBegin);
                let drag = WarpDrag::new(&g, e, sel, self.handles.last.as_ref(), h, (x, y));
                self.gesture = Some(Gesture::Warp { key: g.key.clone(), drag: Box::new(drag) });
                return true;
            }
        }
        let hit = env.as_ref().and_then(|e| s.arrangement.with_untracked(|a| Self::point_at(a, &g, e, x, y)));
        if let (Some(i), Some(e)) = (hit, env.as_ref()) {
            self.sel = None;
            cx.emit(crate::AppEvent::GestureBegin);
            self.gesture = Some(Gesture::Point { key: g.key.clone(), i, drag: Drag::new(e.clone(), i, i, (x, y)), moved: false });
            return true;
        }
        let grab = s.arrangement.with_untracked(|a| {
            let t = a.view.x_to_tick(x as f64);
            let in_sel = self.sel.as_ref().is_some_and(|sl| sl.key == g.key && t >= sl.t0 as f64 && t < sl.t1 as f64);
            lane_gesture::grab(a, &g, env.as_ref(), (x, y), (mods.shift(), mods.alt()), in_sel)
        });
        let on_line = grab == Grab::Line;
        match (grab, env.as_ref()) {
            // Alt-drag on a sloped segment bends it.
            (Grab::Curve(i), Some(e)) => {
                let (p, n) = (e.points[i], e.points[i + 1]);
                cx.emit(crate::AppEvent::GestureBegin);
                self.gesture = Some(Gesture::Curve { key: g.key.clone(), i, press_y: y, orig: p.c, rising: n.v > p.v });
                return true;
            }
            // Near a segment, or Shift on it: a drag moves it; a click near
            // it is a click in the lane.
            (Grab::Segment(i), Some(e)) => {
                self.sel = None;
                cx.emit(crate::AppEvent::GestureBegin);
                let click = (!mods.shift()).then_some(snap_t);
                self.gesture = Some(Gesture::Segment { key: g.key.clone(), drag: Drag::new(e.clone(), i, i + 1, (x, y)), click });
                return true;
            }
            _ => {}
        }
        // Inside the lane's time selection: drag its envelope.
        if let Some(sel) = self.sel.clone().filter(|sl| sl.key == g.key) {
            let t = s.arrangement.with_untracked(|a| a.view.x_to_tick(x as f64));
            if t >= sel.t0 as f64 && t < sel.t1 as f64 && !on_line {
                if let Some(e) = env.clone() {
                    cx.emit(crate::AppEvent::GestureBegin);
                    self.gesture = Some(Gesture::MoveSel { key: g.key.clone(), sel: (sel.t0, sel.t1), press_x: x, base: e });
                    return true;
                }
            }
        }
        if on_line {
            // A click on the line adds a breakpoint (on the line's value; a
            // new envelope starts at the mouse).
            let v = match env.as_ref() {
                Some(e) => e.value_at(snap_t as f64).unwrap_or_else(|| g.v_of(y)),
                None => s.arrangement.with_untracked(|a| static_value(a, (s.master_db.get_untracked(), s.transport.with_untracked(|t| t.bpm)), &g)),
            };
            let v = if g.param.stepped { v.round() } else { v };
            cx.emit(crate::AppEvent::GestureBegin);
            let mut i = 0;
            let mut base = Envelope::default();
            s.arrangement.update(|a| {
                let e = a.automation.edit(&g.key);
                i = e.add(snap_t, v);
                base = e.clone();
            });
            self.sel = None;
            self.gesture = Some(Gesture::Added { key: g.key.clone(), i, drag: Drag::new(base, i, i, (x, y)), moved: false });
            return true;
        }
        // Elsewhere: select time in this lane.
        self.sel = None;
        self.gesture = Some(Gesture::Select { key: g.key.clone(), t0: snap_t, press: (x, y), moved: false });
        true
    }

    /// The mouse moved with the button down.
    pub fn drag(&mut self, cx: &mut EventContext, s: &Signals, lanes: &[LaneGeo], x: f32, y: f32) {
        let mods = *cx.modifiers();
        let Some(gest) = self.gesture.as_mut() else { return };
        let key = match gest {
            Gesture::Point { key, .. } | Gesture::Segment { key, .. } | Gesture::Curve { key, .. } | Gesture::Added { key, .. } | Gesture::Draw { key, .. } | Gesture::Select { key, .. } | Gesture::MoveSel { key, .. } | Gesture::Warp { key, .. } => key.clone(),
        };
        let Some(g) = lanes.iter().find(|g| g.key == key).cloned() else { return };
        match gest {
            Gesture::Point { i, drag, moved, .. } | Gesture::Added { i, drag, moved, .. } => {
                s.arrangement.update(|a| {
                    if let Some(at) = drag.drag(a, &g, (x, y), mods.shift(), crate::input::bypass_snap(&mods)) {
                        (*i, *moved) = (at, true);
                    }
                });
            }
            Gesture::Segment { drag, .. } => s.arrangement.update(|a| {
                drag.drag(a, &g, (x, y), mods.shift(), crate::input::bypass_snap(&mods));
            }),
            Gesture::Curve { i, press_y, orig, rising, .. } => {
                // Up bends a rising segment toward its end value early.
                let d = (*press_y - y) / 60.0 * if *rising { 1.0 } else { -1.0 };
                let c = (*orig + d).clamp(-0.95, 0.95);
                let i = *i;
                s.arrangement.update(|a| a.automation.edit(&g.key).set_curve(i, c));
            }
            Gesture::Draw { stroke, .. } => s.arrangement.update(|a| stroke.draw(a, &g, x, y, crate::input::bypass_snap(&mods))),
            Gesture::Select { t0, press, moved, .. } => {
                if !*moved && (x - press.0).abs() < 3.0 {
                    return;
                }
                *moved = true;
                let t0 = *t0;
                let t = s.arrangement.with_untracked(|a| a.snap_x(x, crate::input::bypass_snap(&mods)));
                let (a0, a1) = (t0.min(t), t0.max(t));
                self.sel = (a1 > a0).then(|| LaneSel { key: g.key.clone(), t0: a0, t1: a1 });
            }
            Gesture::Warp { drag, .. } => {
                s.arrangement.update(|a| drag.drag(a, &g, (x, y), mods.shift(), mods.alt(), crate::input::bypass_snap(&mods)));
                let q = drag.warp.quad;
                self.sel = Some(LaneSel { key: g.key.clone(), t0: q.l, t1: q.r });
            }
            Gesture::MoveSel { sel, press_x, base, .. } => {
                let (sel, press_x, base) = (*sel, *press_x, base.clone());
                let dt = s.arrangement.with_untracked(|a| a.snap_delta(x - press_x, crate::input::bypass_snap(&mods)));
                let dt = dt.max(-(sel.0 as i64));
                s.arrangement.update(|a| {
                    let e = a.automation.edit(&g.key);
                    *e = base.clone();
                    e.shift_range(sel.0, sel.1, dt);
                });
                self.sel = Some(LaneSel { key: g.key.clone(), t0: (sel.0 as i64 + dt) as u32, t1: (sel.1 as i64 + dt) as u32 });
            }
        }
    }

    /// The button came up: finish the gesture (one undo step).
    pub fn release(&mut self, cx: &mut EventContext, s: &Signals) {
        let Some(g) = self.gesture.take() else { return };
        match g {
            Gesture::Point { key, i, moved, .. } => {
                if !moved {
                    // A click on a breakpoint deletes it (VISION.md, R108).
                    s.arrangement.update(|a| {
                        a.automation.edit(&key).delete(i);
                        a.automation.prune();
                    });
                    cx.emit(crate::AppEvent::HoverHelp("Breakpoint deleted".into()));
                } else {
                    self.picked = Some((key, i));
                }
                cx.emit(crate::AppEvent::GestureEnd);
            }
            Gesture::Added { key, i, .. } => {
                self.picked = Some((key, i));
                cx.emit(crate::AppEvent::GestureEnd);
            }
            Gesture::Draw { key, stroke } => {
                s.arrangement.update(|a| {
                    stroke.finish(a, &key);
                    a.automation.prune();
                });
                cx.emit(crate::AppEvent::GestureEnd);
            }
            Gesture::Segment { drag, click, .. } => {
                if let Some(t0) = click.filter(|_| !drag.moved()) {
                    let lane = s.arrangement.with_untracked(|a| a.insert.1);
                    cx.emit(crate::AppEvent::SetInsert(t0, lane));
                }
                cx.emit(crate::AppEvent::GestureEnd);
            }
            Gesture::Warp { drag, .. } => {
                let q = drag.warp.quad;
                self.handles.last = Some(drag.warp);
                cx.emit(crate::AppEvent::GestureEnd);
                // The bench's proof that a handle was dragged.
                if crate::dev::enabled() {
                    eprintln!("dev: automation handle {:?} {q:?}", drag.handle);
                }
            }
            Gesture::Curve { .. } | Gesture::MoveSel { .. } => {
                s.arrangement.update(|a| a.automation.prune());
                cx.emit(crate::AppEvent::GestureEnd);
            }
            Gesture::Select { moved, t0, .. } => {
                if !moved {
                    // A click in empty lane space: the insert marker, as in
                    // the clip area.
                    let lane = s.arrangement.with_untracked(|a| a.insert.1);
                    cx.emit(crate::AppEvent::SetInsert(t0, lane));
                } else if crate::dev::enabled() {
                    // The bench's proof that a time selection was dragged.
                    if let Some(sel) = self.sel.as_ref() {
                        eprintln!("dev: automation time selection {} {} on {}", sel.t0, sel.t1, sel.key.1);
                    }
                }
            }
        }
        if crate::dev::enabled() {
            let n = s.arrangement.with_untracked(|a| a.automation.point_count());
            eprintln!("dev: automation points {n}");
        }
    }

    /// A double-click away from the line adds a breakpoint at the mouse
    /// (R106). Returns whether a lane took it.
    pub fn double_click(&mut self, cx: &mut EventContext, s: &Signals, lanes: &[LaneGeo], x: f32, y: f32) -> bool {
        let Some(g) = lanes.iter().find(|g| g.contains(y)).cloned() else { return false };
        if s.piano.with_untracked(|p| p.draw) {
            return true;
        }
        let mods = *cx.modifiers();
        let on_point = s.arrangement.with_untracked(|a| a.automation.get(&g.key).and_then(|e| Self::point_at(a, &g, e, x, y)).is_some());
        // Two quick presses on a handle add no breakpoint under it.
        let on_handle = self.sel.as_ref().filter(|sl| sl.key == g.key).is_some_and(|sl| {
            s.arrangement.with_untracked(|a| self.handles.quad(a, &g, (sl.t0, sl.t1)).and_then(|q| lane_warp::hit(a, &g, &q, x, y)).is_some())
        });
        if on_point || on_handle {
            return true;
        }
        // Alt (Option) on a curved segment straightens it (manual 26.7.1).
        if mods.alt() {
            let mut done = false;
            s.arrangement.update(|a| done = lane_gesture::straighten(a, &g, x, y));
            if done {
                cx.emit(crate::AppEvent::Commit);
                return true;
            }
        }
        let v = g.v_of(y);
        s.arrangement.update(|a| {
            let t = a.snap_x(x, crate::input::bypass_snap(&mods));
            a.automation.edit(&g.key).add(t, v);
        });
        cx.emit(crate::AppEvent::Commit);
        true
    }
}

// ───────────────────────────── Lane headers ─────────────────────────────

/// A track's automation lane headers, under its row in the header column:
/// the parameter chooser ("Device ▸ Parameter"), the value at the playhead,
/// − (hide the lane) and, on the last one, + (another parameter). Main's
/// (`usize::MAX`) are the same, below its row.
pub struct AutoLaneHeaders {
    s: Signals,
    lane: usize,
    hover: Option<(usize, HeaderPart)>,
    /// A drag on a range box: which, the press's y and its value then.
    range_drag: Option<(HeaderPart, f32, f32)>,
    /// Their top is the lower half of the band over the line under the
    /// track's row (RS1, `row_edge`).
    edge: super::row_edge::EdgeGrab,
}

impl AutoLaneHeaders {
    pub fn new(cx: &mut Context, s: Signals, lane: usize) -> Handle<'_, Self> {
        let h = Self { s, lane, hover: None, range_drag: None, edge: Default::default() }
            .build(cx, |_| {})
            .width(Stretch(1.0))
            .bind(s.arrangement, |mut h| h.needs_redraw())
            .bind(s.lane_heads, |mut h| h.needs_redraw());
        if lane != usize::MAX {
            return h.bind(s.transport, |mut h| h.needs_redraw());
        }
        // Main's: only when a value it shows changes (the arrangement's own
        // changes redraw it above).
        let values = Memo::new(move |_| {
            let t = s.transport.with(|t| (t.playhead_ticks, t.bpm));
            let master = s.master_db.get();
            s.arrangement.with(|a| main_lanes(a).iter().map(|g| value_text(&g.param, value_at(a, (master, t.1), g, t.0))).collect::<Vec<_>>())
        });
        h.bind(values, |mut h| h.needs_redraw())
    }

    fn geos(&self) -> Vec<LaneGeo> {
        self.s.arrangement.with_untracked(|a| if self.lane == usize::MAX { main_lanes(a) } else { lanes(a).into_iter().filter(|g| g.track == self.lane).collect() })
    }

    /// From one lane header to the next.
    fn pitch(&self) -> f32 {
        if self.lane == usize::MAX {
            return super::main_track::MAIN_LANE_PITCH;
        }
        self.s.arrangement.with_untracked(|a| a.lanes.get(self.lane).map_or(1.0, |l| l.pitch()))
    }

    /// Drags a range box: up is faster, as on the tempo field (Shift: fine).
    fn drag_range(&self, cx: &EventContext, (part, y0, v0): (HeaderPart, f32, f32)) {
        let dy = y0 - cx.mouse().cursor_y / cx.scale_factor();
        let v = v0 + dy * super::topbar::BPM_PER_PX * if cx.modifiers().shift() { 0.1 } else { 1.0 };
        self.s.arrangement.update(|a| crate::tempo::set_range(a, part == HeaderPart::RangeMin, v));
    }

    /// Selects the header under the mouse.
    fn select(&self, cx: &EventContext, toggle: bool, range: bool) {
        let y = (cx.mouse().cursor_y - cx.bounds().y) / cx.scale_factor();
        self.s.arrangement.with_untracked(|a| {
            let Some(l) = a.lanes.get(self.lane) else { return };
            let h = (AutoOwner::Track(l.id), (y / l.pitch()).max(0.0) as usize);
            self.s.lane_heads.update(|s| crate::lane_heads::click(s, a, h, toggle, range));
        });
    }

    /// (lane k, part) under the mouse.
    fn at(&self, cx: &EventContext) -> Option<(usize, HeaderPart)> {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let (x, y) = ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s);
        let geos = self.geos();
        let pitch = self.pitch();
        let k = (y / pitch).floor().max(0.0) as usize;
        let last = k + 1 == geos.len();
        let g = geos.get(k)?;
        let y = y - k as f32 * pitch;
        let range = if g.param.id == crate::tempo::ID { range_part(x, y) } else { None };
        range.or_else(|| header_part(b.w / s, x, y, last)).map(|p| (k, p))
    }
}

impl View for AutoLaneHeaders {
    fn element(&self) -> Option<&'static str> {
        Some("auto-lane-headers")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            _ if self.lane != usize::MAX && self.range_drag.is_none() && self.edge.event(cx, &self.s, we, meta) => {}
            WindowEvent::MouseMove(..) if self.range_drag.is_some() => {
                if let Some(d) = self.range_drag {
                    self.drag_range(cx, d);
                }
            }
            WindowEvent::MouseUp(MouseButton::Left) if self.range_drag.take().is_some() => cx.release(),
            WindowEvent::MouseMove(..) => {
                let now = self.at(cx);
                if self.edge.left_band() || now != self.hover {
                    self.hover = now;
                    cx.needs_redraw();
                    let geos = self.geos();
                    let help = match now {
                        Some((k, HeaderPart::Chooser)) => geos.get(k).map(|g| format!("{}: choose the parameter this lane shows (Show Automated Parameters Only is in the list)", lane_label(&g.param))),
                        Some((_, HeaderPart::Add)) => Some("Show another parameter in a new lane".into()),
                        Some((_, HeaderPart::Remove)) => Some("Hide this lane (its automation stays)".into()),
                        Some((_, HeaderPart::RangeMin)) => Some("The lowest tempo this lane shows: drag up or down (Shift: fine) · it changes no breakpoint".into()),
                        Some((_, HeaderPart::RangeMax)) => Some("The highest tempo this lane shows: drag up or down (Shift: fine) · it changes no breakpoint".into()),
                        None => geos.first().map(|_| "An automation lane: its parameter and the value at the playhead".into()),
                    };
                    cx.emit(crate::AppEvent::HoverHelp(help.unwrap_or_default()));
                }
            }
            WindowEvent::MouseLeave => {
                if self.hover.take().is_some() {
                    cx.needs_redraw();
                }
                // On a band the view there already said what it does.
                if self.lane == usize::MAX || super::row_edge::edge_under_pointer(cx, &self.s).is_none() {
                    cx.emit(crate::AppEvent::HoverHelp(String::new()));
                }
            }
            WindowEvent::MouseDown(MouseButton::Left) => {
                let s = cx.scale_factor();
                let mods = *cx.modifiers();
                let (toggle, range) = (crate::input::command(&mods), mods.shift());
                let at = self.at(cx);
                // A press anywhere but the buttons selects (26.5.2).
                if !matches!(at, Some((_, HeaderPart::Add | HeaderPart::Remove))) {
                    self.select(cx, toggle, range);
                }
                match at {
                    Some((_, HeaderPart::Chooser)) if toggle || range => {}
                    Some((k, HeaderPart::Chooser)) => {
                        cx.emit(crate::AppEvent::ContextMenu(crate::edit::MenuSite::AutoParam(self.lane, k), cx.mouse().cursor_x / s, cx.mouse().cursor_y / s));
                    }
                    Some((k, HeaderPart::Add)) => cx.emit(crate::AppEvent::Menu(crate::state::MenuAction::AutoLaneAdd(self.lane, k, crate::lane_heads::add_kind(&mods)))),
                    Some((k, HeaderPart::Remove)) => cx.emit(crate::AppEvent::Menu(crate::state::MenuAction::AutoLaneRemove(self.lane, k, crate::input::bypass_snap(&mods)))),
                    Some((_, part @ (HeaderPart::RangeMin | HeaderPart::RangeMax))) => {
                        let (lo, hi) = self.s.arrangement.with_untracked(crate::tempo::range);
                        self.range_drag = Some((part, cx.mouse().cursor_y / s, if part == HeaderPart::RangeMin { lo } else { hi }));
                        cx.capture();
                    }
                    None => {}
                }
                meta.consume();
            }
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &vg::Canvas) {
        let b = cx.bounds();
        if b.h < 1.0 {
            return;
        }
        let s = cx.scale_factor();
        let geos = self.geos();
        let pitch = self.pitch();
        let (playhead, bpm) = self.s.transport.with_untracked(|t| (t.playhead_ticks, t.bpm));
        let master = self.s.master_db.get_untracked();
        let hl = gfx::hairline(s);
        let selected = self.s.arrangement.with_untracked(|a| self.s.lane_heads.with_untracked(|h| h.live(a)));
        for (k, g) in geos.iter().enumerate() {
            let top = b.y + k as f32 * pitch * s;
            let r = vg::Rect::from_xywh(b.x, top.round(), b.w, (g.h * s).round());
            let value = self.s.arrangement.with_untracked(|a| value_at(a, (master, bpm), g, playhead));
            let hover = self.hover.filter(|h| h.0 == k).map(|h| h.1);
            draw_header(canvas, g, value, r, s, k + 1 == geos.len(), hover, selected.contains(&(g.key.0, g.k)));
            canvas.draw_rect(vg::Rect::from_ltrb(b.x, r.bottom, b.x + b.w, r.bottom + hl), &gfx::fill(LINE));
        }
    }
}

/// Copies a selected lane time's envelope (relative points).
pub fn copy(a: &Arrangement, sel: &LaneSel) -> Vec<Pt> {
    a.automation.get(&sel.key).map(|e| e.copy_range(sel.t0, sel.t1)).unwrap_or_default()
}
