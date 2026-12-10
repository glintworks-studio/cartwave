//! PF2: the bars drawn from the sheet (one atlas draw) give the same pixels as
//! a draw per bar, wherever the well sits against the 8 px dither pattern, and
//! the sheet is what draws them (not the fallback).

use super::*;

/// The old way, the bars only: a draw per bar, a gradient made per bar (main 29a0ecd).
fn per_bar(canvas: &Canvas, r: vg::Rect, s: f32, bars: &[f32; SPECTRUM_BARS]) {
    let hl = gfx::hairline(s);
    let foot = (r.bottom - hl - SPECTRUM_PAD_BOTTOM * s).round();
    let full = foot - (r.top + hl) - (PEAK_H + PEAK_GAP) * s;
    let w = (SPECTRUM_BAR_W * s).round();
    let n_bars = super::super::barfit::bars(r.width() / s + 0.5);
    for k in 0..n_bars {
        let x = (r.left + hl + (SPECTRUM_PAD_X + k as f32 * SPECTRUM_PITCH) * s).round();
        let h = (super::super::barfit::level(bars, k, n_bars) * full).round();
        if h >= 1.0 {
            let paint = gfx::shaded(gfx::linear((0.0, foot), (0.0, foot - h), &[BAR_FOOT, BAR_MID, BAR_TOP], Some(&[0.0, 0.6, 1.0])));
            canvas.draw_rect(vg::Rect::from_ltrb(x, foot - h, x + w, foot), &paint);
        }
    }
}

fn pixels(f: impl Fn(&Canvas), w: i32, h: i32) -> Vec<u8> {
    let mut surface = vg::surfaces::raster_n32_premul((w, h)).unwrap();
    surface.canvas().clear(vg::Color::from_rgb(14, 14, 14));
    f(surface.canvas());
    let info = vg::ImageInfo::new_n32_premul((w, h), None);
    let mut out = vec![0u8; (w * h * 4) as usize];
    assert!(surface.read_pixels(&info, &mut out, (w * 4) as usize, (0, 0)));
    out
}

/// Every height from 0 to full scale across the bars, shifted by `seed`.
fn ramp(seed: usize) -> [f32; SPECTRUM_BARS] {
    std::array::from_fn(|k| ((k + seed) % 41) as f32 / 40.0)
}

fn sheet_drawn() -> bool {
    BAR_SHEET.with(|c| c.borrow().is_some())
}

#[test]
fn the_sheet_draws_the_same_pixels_as_a_draw_per_bar_at_every_dither_phase() {
    for s in [1.0f32, 1.25, 1.5, 2.0] {
        for off in 0..8 {
            let (lw, lh) = (600.0f32, 40.0f32);
            let (w, h) = ((lw * s) as i32 + 24, (lh * s) as i32 + 24);
            let r = vg::Rect::from_xywh(off as f32 + 3.0, (off * 3 % 8) as f32 + 5.0, (lw * s).round(), (lh * s).round());
            for seed in [0, 7, 19] {
                let bars = ramp(seed);
                let peaks = [0.0; SPECTRUM_BARS];
                let a = pixels(|c| per_bar(c, r, s, &bars), w, h);
                BAR_SHEET.with(|c| *c.borrow_mut() = None);
                let b = pixels(|c| draw_spectrum(c, r, s, SpectrumStyle::Bars, &bars, &peaks), w, h);
                assert!(sheet_drawn(), "{s}x offset {off}: the sheet wasn't made");
                let differ = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
                assert_eq!(differ, 0, "{s}x offset {off} seed {seed}: {differ} pixels differ");
            }
        }
    }
}

#[test]
fn the_sheet_is_made_once_and_reused_while_the_well_stays() {
    let s = 1.5;
    let r = vg::Rect::from_xywh(4.0, 4.0, (1172.0f32 * s).round(), (40.0f32 * s).round());
    let (w, h) = (r.right as i32 + 8, r.bottom as i32 + 8);
    BAR_SHEET.with(|c| *c.borrow_mut() = None);
    let _ = pixels(|c| draw_spectrum(c, r, s, SpectrumStyle::Bars, &ramp(1), &[0.0; SPECTRUM_BARS]), w, h);
    let first = BAR_SHEET.with(|c| c.borrow().as_ref().map(|(_, i)| i.unique_id())).unwrap();
    let _ = pixels(|c| draw_spectrum(c, r, s, SpectrumStyle::Bars, &ramp(9), &[0.0; SPECTRUM_BARS]), w, h);
    let second = BAR_SHEET.with(|c| c.borrow().as_ref().map(|(_, i)| i.unique_id())).unwrap();
    assert_eq!(first, second, "a new frame with new levels redrew the sheet");
    // The well moves down 1 px: the foot moves, so a new sheet.
    let r2 = r.with_offset((0.0, 1.0));
    let _ = pixels(|c| draw_spectrum(c, r2, s, SpectrumStyle::Bars, &ramp(9), &[0.0; SPECTRUM_BARS]), w, h + 1);
    let third = BAR_SHEET.with(|c| c.borrow().as_ref().map(|(_, i)| i.unique_id())).unwrap();
    assert_ne!(second, third, "the sheet wasn't remade for a new foot");
}
