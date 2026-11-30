//! The browser's Hardware lock, drawn so that its pixels don't depend on what
//! else is repainted in the same frame (T29).
//!
//! The GPU renderer merges rectangle fills of one paint into one batch. A
//! batch of axis-aligned rectangles gives a corner pixel the smaller of its
//! two edge coverages; a batch that also holds a turned rectangle (a diagonal
//! line: the search field's magnifier has one) gives every corner in it the
//! product. At 150% the lock's body has fractional edges on both axes, so its
//! two bottom corners had two values, by whether the magnifier happened to be
//! repainted in the same flush.
//!
//! The body is filled with `SrcATop`. Over an opaque background, which the
//! browser's always is, that is the same arithmetic as `SrcOver`; but it is
//! a different pipeline state, so the body never shares a batch with a line.

use vizia::vg;

use super::gfx;
use crate::theme::tokens::Rgba;

/// The body's paint: never in one batch with the interface's `SrcOver` lines.
fn body_paint(ink: Rgba) -> vg::Paint {
    gfx::fill(ink)
}

/// [`super::device::lock_glyph`] for the browser's sidebar, over its opaque
/// background only.
pub fn lock_glyph(c: &vg::Canvas, o: (f32, f32), s: f32, ink: Rgba) {
    c.draw_path(&gfx::svg_path("M1 4H7V8.5H1Z", o, s), &body_paint(ink));
    c.draw_path(&gfx::svg_path("M2 4V2.8a2 2 0 0 1 4 0V4", o, s), &gfx::stroke(ink, 1.2 * s));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(draw: impl Fn(&vg::Canvas)) -> Vec<u8> {
        let (w, h) = (40, 40);
        let mut surface = vg::surfaces::raster_n32_premul((w, h)).unwrap();
        let c = surface.canvas();
        c.clear(vg::Color::from_rgb(14, 14, 14));
        draw(c);
        let info = vg::ImageInfo::new((w, h), vg::ColorType::RGBA8888, vg::AlphaType::Premul, None);
        let mut px = vec![0u8; (w * h * 4) as usize];
        assert!(c.read_pixels(&info, &mut px, (w * 4) as usize, (0, 0)));
        px
    }

    #[test]
    fn the_body_never_shares_a_batch_with_src_over_lines() {
        let mode = body_paint(Rgba::hex(0x9A9A9A)).as_blend_mode();
        assert_ne!(mode, Some(vg::BlendMode::SrcOver));
    }

    #[test]
    fn it_draws_the_same_pixels_as_the_plain_glyph_on_an_opaque_background() {
        for s in [1.0f32, 1.25, 1.5, 1.75, 2.0, 3.0] {
            for ink in [0x9A9A9A, 0x333333, 0xFFFFFF] {
                let a = pixels(|c| super::super::device::lock_glyph(c, (3.0, 5.0), s, Rgba::hex(ink)));
                let b = pixels(|c| lock_glyph(c, (3.0, 5.0), s, Rgba::hex(ink)));
                assert!(a == b, "scale {s}, ink {ink:06X}");
            }
        }
    }
}
