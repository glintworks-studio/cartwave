//! The in-window menu bar's views (Linux; `crate::menubar` holds the rows,
//! the navigation and the geometry).
//!
//! - `MenuBarStrip`: the 28 px bar along the window's top, above the control
//!   bar: the titles, the open one lit as a context menu's hovered row.
//!   It takes the titles' presses and moves while a menu is open too.
//! - `MenuBarDrop`: while a menu is open, a layer over the app below the bar
//!   (as the context menus' backdrop): the dropdown and its submenu in the
//!   context menus' look, and every press and move there goes here, so a
//!   click outside closes the menu and reaches nothing else. It leaves the
//!   bar to the strip: vizia finds the view under the pointer only when the
//!   pointer moves, so a layer over the titles, gone after a press closed
//!   its menu, took the next press on the same spot.
//!
//! Both send `AppEvent::MenuBar`; the app keeps the state (`Signals::menubar`)
//! and runs the commands as `AppEvent::MenuCmd` would.

use vizia::prelude::*;
use vizia::vg;

use super::gfx::{self, Face};
use crate::menubar::{self as mb, Menu, Nav, Row};
use crate::theme::tokens::*;
use crate::{AppEvent, Signals};

/// The bar's fill: the status bar's (`#0F0F0F`); the control bar's own 1 px
/// top line separates the two.
const BAR_BG: Rgba = Rgba::hex(0x0F0F0F);
/// A title under the mouse while no menu is open: white at 6 %.
const TITLE_WASH: Rgba = Rgba::white(0.06);

/// What the bar's views send the app.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    ClickTitle(usize),
    HoverTitle(usize),
    HoverRow(Option<usize>),
    HoverSub(Option<usize>),
    /// The release over a row: hover it, then run it.
    ReleaseRow(usize),
    ReleaseSub(usize),
    Close,
}

/// A text's width at the menu text size (logical px).
pub fn measure(t: &str) -> f32 {
    thread_local! {
        static FONT: vg::Font = gfx::font(Face::Medium, mb::TEXT_PX);
    }
    FONT.with(|f| gfx::text_width(f, t))
}

fn local(cx: &EventContext) -> (f32, f32) {
    let b = cx.bounds();
    let s = cx.scale_factor();
    ((cx.mouse().cursor_x - b.x) / s, (cx.mouse().cursor_y - b.y) / s)
}

/// The open menus as the app has them now.
fn menus(s: &Signals) -> Vec<Menu> {
    s.menubar_state.with_untracked(mb::build)
}

pub struct MenuBarStrip {
    s: Signals,
    hover: Option<usize>,
}

impl MenuBarStrip {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        Self { s, hover: None }
            .build(cx, |_| {})
            .height(Pixels(mb::BAR_H))
            .width(Stretch(1.0))
            .role(Role::MenuBar)
            .bind(s.menubar, |mut h| h.needs_redraw())
            .bind(s.menubar_state, |mut h| h.needs_redraw())
    }
}

impl View for MenuBarStrip {
    fn element(&self) -> Option<&'static str> {
        Some("menu-bar")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseMove(..) => {
                let m = menus(&self.s);
                let (x, y) = local(cx);
                let t = (0.0..mb::BAR_H).contains(&y).then(|| mb::title_at(&mb::titles(&m, &measure), x)).flatten();
                if t != self.hover {
                    self.hover = t;
                    cx.needs_redraw();
                    // While a menu is open, the title under the pointer opens instead.
                    if let (Some(i), true) = (t, self.s.menubar.get_untracked().is_open()) {
                        cx.emit(AppEvent::MenuBar(Input::HoverTitle(i)));
                    }
                }
            }
            WindowEvent::MouseLeave => {
                self.hover = None;
                cx.needs_redraw();
            }
            // A quick second press reaches views only as a double-click
            // (vizia consumes its MouseDown): the same press here.
            WindowEvent::MouseDown(MouseButton::Left) | WindowEvent::MouseDoubleClick(MouseButton::Left) | WindowEvent::MouseTripleClick(MouseButton::Left) => {
                let m = menus(&self.s);
                match mb::title_at(&mb::titles(&m, &measure), local(cx).0) {
                    Some(i) => cx.emit(AppEvent::MenuBar(Input::ClickTitle(i))),
                    // The bar beside the titles: closes an open menu.
                    None if self.s.menubar.get_untracked().is_open() => cx.emit(AppEvent::MenuBar(Input::Close)),
                    None => {}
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
        canvas.draw_rect(r, &gfx::fill(BAR_BG));
        let m = menus(&self.s);
        let nav = self.s.menubar.get_untracked();
        let f = gfx::font(Face::Medium, mb::TEXT_PX * s);
        let base = gfx::baseline_for_center(&f, r.center_y()).round();
        for (i, (x, w)) in mb::titles(&m, &measure).into_iter().enumerate() {
            let cell = vg::Rect::from_xywh(r.left + x * s, r.top + mb::TITLE_INSET_Y * s, w * s, (mb::BAR_H - 2.0 * mb::TITLE_INSET_Y) * s);
            let open = nav.menu == Some(i);
            let ink = if open {
                canvas.draw_rrect(gfx::rrect(cell, RADIUS_KEY * s), &gfx::vgrad(cell, NEUTRAL_HI.lighten(0.05), NEUTRAL_HI.darken(0.15)));
                Rgba::hex(0x0A0A0A)
            } else if self.hover == Some(i) {
                canvas.draw_rrect(gfx::rrect(cell, RADIUS_KEY * s), &gfx::fill(TITLE_WASH));
                TEXT_HI
            } else {
                TEXT_MID.lighten(0.2)
            };
            let text = m[i].text();
            let tx = (cell.left + mb::TITLE_PAD_X * s).round();
            gfx::draw_text(canvas, &text, tx, base, &f, ink);
            // The underlined letter (Alt + it opens the menu).
            if let Some((k, _)) = m[i].mnemonic() {
                let pre: String = text.chars().take(k).collect();
                let ch: String = text.chars().skip(k).take(1).collect();
                let ux = tx + gfx::text_width(&f, &pre);
                let uw = gfx::text_width(&f, &ch);
                let uy = (base + 2.0 * s).round();
                canvas.draw_rect(vg::Rect::from_xywh(ux, uy, uw, gfx::hairline(s)), &gfx::fill(ink));
            }
        }
    }
}

/// The open dropdown and submenu (window logical px), for the menus `m`.
fn layout(m: &[Menu], nav: Nav, win: (f32, f32)) -> Option<(mb::Rect, Option<mb::Rect>)> {
    let i = nav.menu?;
    let menu = m.get(i)?;
    let t = mb::titles(m, &measure);
    let d = mb::dropdown(t[i], mb::size(&menu.rows, &measure), win);
    let sub = match (nav.sub_open, nav.row.and_then(|r| menu.rows.get(r).map(|x| (r, x)))) {
        (true, Some((r, Row::Sub { rows, .. }))) => Some(mb::submenu(d, mb::row_top(&menu.rows, r), mb::size(rows, &measure), win)),
        _ => None,
    };
    Some((d, sub))
}

fn sub_rows(menu: &Menu, nav: Nav) -> Option<&[Row]> {
    match nav.row.and_then(|r| menu.rows.get(r)) {
        Some(Row::Sub { rows, .. }) if nav.sub_open => Some(rows),
        _ => None,
    }
}

pub struct MenuBarDrop {
    s: Signals,
}

impl MenuBarDrop {
    pub fn new(cx: &mut Context, s: Signals) -> Handle<'_, Self> {
        Self { s }
            .build(cx, |_| {})
            .position_type(PositionType::Absolute)
            .left(Pixels(0.0))
            .top(Pixels(mb::BAR_H))
            .width(Stretch(1.0))
            .height(Stretch(1.0))
            .role(Role::Menu)
            .bind(s.menubar, |mut h| h.needs_redraw())
            .bind(s.menubar_state, |mut h| h.needs_redraw())
    }

    /// The window's size (logical px): the layer and the bar above it.
    fn win(cx: &EventContext) -> (f32, f32) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        (b.w / s, b.h / s + mb::BAR_H)
    }
}

/// Where a point is, for the open menu.
enum Hit {
    Row(Option<usize>),
    Sub(Option<usize>),
    Outside,
}

impl MenuBarDrop {
    fn hit(&self, cx: &EventContext) -> Hit {
        let m = menus(&self.s);
        let nav = self.s.menubar.get_untracked();
        // Window coordinates: the layer starts under the bar.
        let (x, y) = local(cx);
        let y = y + mb::BAR_H;
        let Some((d, sub)) = layout(&m, nav, Self::win(cx)) else { return Hit::Outside };
        let menu = &m[nav.menu.unwrap_or(0)];
        if let (Some(sr), Some(rows)) = (sub, sub_rows(menu, nav)) {
            if mb::contains(sr, x, y) {
                return Hit::Sub(mb::row_at(rows, y - sr.1));
            }
        }
        if mb::contains(d, x, y) {
            return Hit::Row(mb::row_at(&menu.rows, y - d.1));
        }
        Hit::Outside
    }
}

impl View for MenuBarDrop {
    fn element(&self) -> Option<&'static str> {
        Some("menu-bar-drop")
    }

    fn event(&mut self, cx: &mut EventContext, event: &mut Event) {
        event.map(|we, meta| match we {
            WindowEvent::MouseMove(..) => {
                match self.hit(cx) {
                    Hit::Row(r) => cx.emit(AppEvent::MenuBar(Input::HoverRow(r))),
                    Hit::Sub(r) => cx.emit(AppEvent::MenuBar(Input::HoverSub(r))),
                    // Off the menu the highlight stays (a menu opened from the keys keeps
                    // its row when the pointer is elsewhere).
                    Hit::Outside => {}
                }
                meta.consume();
            }
            WindowEvent::MouseDown(_) | WindowEvent::MouseDoubleClick(_) | WindowEvent::MouseTripleClick(_) => {
                match self.hit(cx) {
                    Hit::Row(_) | Hit::Sub(_) => {}
                    // Outside: the menu closes and the press reaches nothing.
                    Hit::Outside => cx.emit(AppEvent::MenuBar(Input::Close)),
                }
                meta.consume();
            }
            WindowEvent::MouseUp(MouseButton::Left) => {
                match self.hit(cx) {
                    Hit::Row(Some(r)) => cx.emit(AppEvent::MenuBar(Input::ReleaseRow(r))),
                    Hit::Sub(Some(r)) => cx.emit(AppEvent::MenuBar(Input::ReleaseSub(r))),
                    _ => {}
                }
                meta.consume();
            }
            WindowEvent::MouseUp(_) | WindowEvent::MouseScroll(..) | WindowEvent::MouseScrollPixels(..) => meta.consume(),
            _ => {}
        });
    }

    fn draw(&self, cx: &mut DrawContext, canvas: &Canvas) {
        let b = cx.bounds();
        let s = cx.scale_factor();
        let m = menus(&self.s);
        let nav = self.s.menubar.get_untracked();
        let Some((d, sub)) = layout(&m, nav, (b.w / s, b.h / s + mb::BAR_H)) else { return };
        let menu = &m[nav.menu.unwrap_or(0)];
        // The panels' rectangles are in window coordinates.
        let origin = (b.x, b.y - mb::BAR_H * s);
        draw_panel(canvas, origin, s, d, &menu.rows, nav.row);
        if let (Some(sr), Some(rows)) = (sub, sub_rows(menu, nav)) {
            draw_panel(canvas, origin, s, sr, rows, nav.sub_row);
        }
    }
}

/// One dropdown in the context menus' look (`views::chrome::ContextMenu`):
/// the box, rows with the label left and the shortcut right, the hovered row
/// lit, disabled rows dimmed, a tick for checked items, ▸ for submenus.
fn draw_panel(canvas: &Canvas, origin: (f32, f32), s: f32, rect: mb::Rect, rows: &[Row], hot: Option<usize>) {
    let r = gfx::snap(vg::Rect::from_xywh(origin.0 + rect.0 * s, origin.1 + rect.1 * s, rect.2 * s, rect.3 * s));
    let rr = gfx::rrect(r, RADIUS_BOX * s);
    gfx::drop_shadow(canvas, &rr, 0.0, 6.0 * s, 16.0 * s, 0.0, Rgba::black(0.6));
    canvas.draw_rrect(rr, &gfx::fill(BG_2));
    gfx::ring(canvas, &rr, gfx::hairline(s), &gfx::fill(STROKE));
    gfx::top_sheen(canvas, &rr, gfx::hairline(s), STROKE, KEY_SHEEN.with_alpha(0.6));
    let f = gfx::font(Face::Medium, mb::TEXT_PX * s);
    let checks = rows.iter().any(|x| matches!(x, Row::Item { check: Some(_), .. }));
    for (i, row) in rows.iter().enumerate() {
        let top = mb::row_top(rows, i);
        let h = row.height();
        let line = vg::Rect::from_xywh(r.left + mb::PAD * s, r.top + top * s, r.width() - 2.0 * mb::PAD * s, h * s);
        if matches!(row, Row::Separator) {
            let y = line.center_y().round();
            canvas.draw_rect(vg::Rect::from_xywh(line.left + 8.0 * s, y, line.width() - 16.0 * s, gfx::hairline(s)), &gfx::fill(LINE));
            continue;
        }
        let enabled = !matches!(row, Row::Item { enabled: false, .. });
        let lit = hot == Some(i);
        // A highlighted disabled row (the keys reach it) gets a faint wash only.
        if lit && enabled {
            canvas.draw_rrect(gfx::rrect(line, RADIUS_KEY * s), &gfx::vgrad(line, NEUTRAL_HI.lighten(0.05), NEUTRAL_HI.darken(0.15)));
        } else if lit {
            canvas.draw_rrect(gfx::rrect(line, RADIUS_KEY * s), &gfx::fill(TITLE_WASH));
        }
        let on = lit && enabled;
        let ink = if on {
            Rgba::hex(0x0A0A0A)
        } else if enabled {
            TEXT_HI
        } else {
            TEXT_LO
        };
        let base = gfx::baseline_for_center(&f, line.center_y()).round();
        let mut x = line.left + mb::TEXT_X * s;
        if let Row::Item { check: Some(true), .. } = row {
            gfx::draw_text(canvas, "\u{2713}", x.round(), base, &f, ink);
        }
        if checks {
            x += mb::CHECK_W * s;
        }
        gfx::draw_text(canvas, row.label(), x.round(), base, &f, ink);
        let ink2 = if on { Rgba::hex(0x0A0A0A).with_alpha(0.6) } else { TEXT_LO };
        match row {
            Row::Sub { .. } => {
                let (tx, ty) = (line.right - mb::TEXT_X * s - 3.0 * s, line.center_y());
                let mut pb = vg::PathBuilder::new();
                pb.move_to((tx - 3.0 * s, ty - 4.0 * s));
                pb.line_to((tx + 3.0 * s, ty));
                pb.line_to((tx - 3.0 * s, ty + 4.0 * s));
                pb.close();
                canvas.draw_path(&pb.detach(), &gfx::fill(ink2));
            }
            Row::Item { shortcut, .. } if !shortcut.is_empty() => {
                let sw = gfx::text_width(&f, shortcut);
                gfx::draw_text(canvas, shortcut, (line.right - mb::TEXT_X * s - sw).round(), base, &f, ink2);
            }
            _ => {}
        }
    }
}

/// The bar (on systems where the app draws it) as the shell's first row.
pub fn strip(cx: &mut Context, s: Signals) {
    if mb::SHOWN {
        MenuBarStrip::new(cx, s);
    }
}

/// The open menu's layer; built last in the shell so it is above everything.
pub fn layer(cx: &mut Context, s: Signals) {
    if !mb::SHOWN {
        return;
    }
    let open = Memo::new(move |_| s.menubar.get().is_open());
    Binding::new(cx, open, move |cx| {
        if open.get() {
            MenuBarDrop::new(cx, s);
        }
    });
}
