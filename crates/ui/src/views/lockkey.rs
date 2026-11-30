//! The Lock Envelopes key (Live 12 manual, ch. 26, 26.9.2: a toggle in the
//! bar as well as the menu's): its glyph, its lit state, and the window width
//! it needs. It is a `TopKeyView`, beside the automation keys, and runs the
//! menu item's own action: a setting, so it is in neither undo nor the
//! project, and doesn't mark the project unsaved.

use vizia::vg;

use super::gfx;
use crate::file::Settings;
use crate::shortcuts::Action;
use crate::theme::tokens::*;

/// What a click runs: what Edit ▸ Lock Envelopes runs.
pub const ACTION: Action = Action::LockEnvelopes;

/// The key is lit (in the automation keys' warm white, never lime).
pub fn lit(st: &Settings) -> bool {
    st.lock_envelopes
}

/// The narrowest window (logical px) whose top bar has room for the key:
/// keys 458 + display and TAP 628 + spectrum and CPU/MEM 312 + 2 × 16.
pub const MIN_W: f32 = 1430.0;

/// The key is shown in a window `w` logical px wide. Narrower ones keep the
/// bar they had; the command is always in the Edit menu.
pub fn fits(w: f32) -> bool {
    w >= MIN_W
}

/// An envelope beside a padlock, in the automation keys' 18 × 14 box.
pub fn draw(c: &vg::Canvas, o: (f32, f32), s: f32, ink: Rgba, glow: Option<vg::Paint>) {
    let round = |mut p: vg::Paint, w: f32| {
        p.set_style(vg::PaintStyle::Stroke);
        p.set_stroke_width(w * s);
        p.set_stroke_cap(vg::PaintCap::Round);
        p.set_stroke_join(vg::PaintJoin::Round);
        p
    };
    for (d, w) in [("M1.5 11L4.5 4.5L7.5 8.5", 1.6), ("M11.7 7V4.6a1.8 1.8 0 0 1 3.6 0V7", 1.4)] {
        let path = gfx::svg_path(d, o, s);
        if let Some(g) = &glow {
            c.draw_path(&path, &round(g.clone(), w));
        }
        c.draw_path(&path, &round(gfx::fill(ink), w));
    }
    let body = gfx::svg_path("M10 7H17V12.5H10Z", o, s);
    if let Some(g) = &glow {
        c.draw_path(&body, g);
    }
    c.draw_path(&body, &gfx::fill(ink));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::topbar::{Icon, TopKey};

    /// Every pixel of the glyph at 4×, in an 18 × 14 box with a 4 px margin.
    fn render(ink: Rgba, glow: Option<Rgba>) -> (usize, usize, Vec<u8>) {
        let s = 4.0;
        let (w, h) = (26 * 4, 22 * 4);
        let mut surface = vg::surfaces::raster_n32_premul((w, h)).unwrap();
        surface.canvas().clear(vg::Color::TRANSPARENT);
        Icon::LockEnvelopes.draw_glowing(surface.canvas(), (16.0, 16.0), s, ink, glow);
        let info = vg::ImageInfo::new((w, h), vg::ColorType::RGBA8888, vg::AlphaType::Unpremul, None);
        let mut px = vec![0u8; (w * h * 4) as usize];
        assert!(surface.read_pixels(&info, &mut px, (w * 4) as usize, (0, 0)));
        (w as usize, h as usize, px)
    }

    #[test]
    fn lit_follows_the_setting_the_menu_item_toggles() {
        let mut st = Settings::default();
        assert!(!lit(&st), "off to start with, as in the menu");
        st.lock_envelopes = true;
        assert!(lit(&st));
    }

    #[test]
    fn it_runs_the_menu_items_action() {
        assert_eq!(ACTION, Action::LockEnvelopes);
        assert_eq!(TopKey::LockEnvelopes.id(), "key-lock-envelopes");
        assert!(!TopKey::LockEnvelopes.disabled());
        assert_eq!(TopKey::LockEnvelopes.size(), TopKey::AutoArm.size());
    }

    /// A setting: written to the settings, never to the project.
    #[test]
    fn it_is_a_setting_and_not_in_the_project() {
        let st = Settings { lock_envelopes: true, ..Settings::default() };
        assert!(lit(&st));
        assert!(!crate::file::to_string(&crate::file::Project::new_empty()).contains("lock_envelopes"));
    }

    /// The groups' fixed widths, as `top_bar` and style.css lay them out.
    #[test]
    fn it_shows_only_where_the_bar_has_room() {
        let keys = |n: f32| n * KEY_BIG + (n - 1.0) * 8.0;
        let left = keys(2.0) + keys(4.0) + keys(3.0) + 2.0 + 4.0 * 12.0;
        let centre = DISPLAY_W + 12.0 + KEY_TAP;
        let right = SPECTRUM_W + 12.0 + crate::views::topbar::CPU_MEM_W;
        let need = left + centre + right + 2.0 * 16.0;
        assert_eq!(MIN_W, need);
        assert!(fits(1440.0), "the start size");
        assert!(fits(need) && !fits(need - 1.0));
        assert!(!fits(crate::MIN_WINDOW_SIZE.0 as f32));
    }

    #[test]
    fn the_glyph_fills_the_automation_icons_box() {
        assert_eq!(Icon::LockEnvelopes.size(), Icon::AutoArm.size());
        let (w, h, px) = render(AUTO_LINE, None);
        let (mut x0, mut y0, mut x1, mut y1, mut left, mut right) = (w, h, 0, 0, 0, 0);
        for y in 0..h {
            for x in 0..w {
                if px[(y * w + x) * 4 + 3] > 128 {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                    if x < w / 2 { left += 1 } else { right += 1 }
                }
            }
        }
        println!("ink {x0},{y0} .. {x1},{y1} of {w}x{h} at 4x; {left} px left half, {right} px right half");
        assert!(left > 100 && right > 100, "an envelope at the left, a lock at the right");
        assert!(x0 >= 16 && y0 >= 16 && x1 <= 16 + 72 && y1 <= 16 + 56, "inside the 18 x 14 box");
    }

    /// Lit: warm white with its own glow; no pixel greener than it is red.
    #[test]
    fn lit_is_warm_white_and_never_lime() {
        let (_, _, off) = render(AUTO_LINE, None);
        let (_, _, on) = render(AUTO_LINE, Some(AUTO_LINE.with_alpha(0.65)));
        let alpha = |p: &[u8]| p.iter().skip(3).step_by(4).map(|a| *a as u64).sum::<u64>();
        assert!(alpha(&off) > 0 && alpha(&on) > alpha(&off), "the glow adds light");
        for p in on.chunks(4).filter(|p| p[3] > 64) {
            assert!(p[1] as i32 <= p[0] as i32 + 2, "{p:?}");
            assert!(p[2] as i32 + 40 > p[1] as i32, "{p:?}");
        }
    }
}
