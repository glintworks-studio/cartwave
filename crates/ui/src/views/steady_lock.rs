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
//! On a GPU canvas the body is filled with `SrcATop`: over an opaque
//! background, which the browser's always is, its pixels equal `SrcOver`'s
//! (measured at every interface scale), but it is a different pipeline state,
//! so the body never shares a batch with a line. Without a GPU there are no
//! batches, and `SrcATop` rounds differently there, so it isn't used.
//!
//! **Only captures of the running app cover the `SrcATop` branch** (T34).
//! The tests below draw on a CPU raster surface, which has no recording
//! context, so [`lock_glyph`] takes the plain `SrcOver` path there, the same
//! as [`super::device::lock_glyph`]: they check the paint's blend mode and the
//! CPU fallback, not the GPU pixels. The GPU pixels are checked by comparing
//! window captures exactly (T29's gate, T34's A/A pairs).

use vizia::vg;

use super::gfx;
use crate::theme::tokens::Rgba;

/// The body's paint on a GPU canvas: never in one batch with the interface's
/// `SrcOver` lines.
fn body_paint(ink: Rgba) -> vg::Paint {
    let mut p = gfx::fill(ink);
    p.set_blend_mode(vg::BlendMode::SrcATop);
    p
}

/// [`super::device::lock_glyph`] for the browser's sidebar, over its opaque
/// background only.
pub fn lock_glyph(c: &vg::Canvas, o: (f32, f32), s: f32, ink: Rgba) {
    let body = if c.recording_context().is_some() { body_paint(ink) } else { gfx::fill(ink) };
    c.draw_path(&gfx::svg_path("M1 4H7V8.5H1Z", o, s), &body);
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

    /// The CPU fallback only (see the module): a raster canvas has no
    /// recording context, so both sides draw the plain `SrcOver` body.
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

    /// The premise of the fallback test above: a raster canvas has no GPU
    /// recording context, so it never reaches the `SrcATop` branch.
    #[test]
    fn a_raster_canvas_has_no_recording_context() {
        let mut surface = vg::surfaces::raster_n32_premul((4, 4)).unwrap();
        assert!(surface.canvas().recording_context().is_none());
    }
}
