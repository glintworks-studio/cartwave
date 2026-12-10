//! PF2: the bars and peak marks drawn from the sheet (one atlas draw each)
//! give the same pixels as a draw per bar and per mark, wherever the well sits
//! against the 8 px dither pattern, over the real well; and the sheet is what
//! draws them (not the fallback).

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

/// The old way with the peak marks (main 29a0ecd, Line left out): a draw per
/// bar, LED or dot and per mark.
fn per_bar_and_mark(canvas: &Canvas, r: vg::Rect, s: f32, style: SpectrumStyle, bars: &[f32; SPECTRUM_BARS], peaks: &[f32; SPECTRUM_BARS]) {
    let hl = gfx::hairline(s);
    let foot = (r.bottom - hl - SPECTRUM_PAD_BOTTOM * s).round();
    let full = foot - (r.top + hl) - (PEAK_H + PEAK_GAP) * s;
    let w = (SPECTRUM_BAR_W * s).round();
    let n_bars = super::super::barfit::bars(r.width() / s + 0.5);
    let tallest = |v: &[f32; SPECTRUM_BARS], k: usize| super::super::barfit::level(v, k, n_bars);
    let bar_paint = |top: f32| gfx::shaded(gfx::linear((0.0, foot), (0.0, top), &[BAR_FOOT, BAR_MID, BAR_TOP], Some(&[0.0, 0.6, 1.0])));
    for k in 0..n_bars {
        let x = (r.left + hl + (SPECTRUM_PAD_X + k as f32 * SPECTRUM_PITCH) * s).round();
        let h = (tallest(bars, k) * full).round();
        match style {
            SpectrumStyle::Bars if h >= 1.0 => {
                canvas.draw_rect(vg::Rect::from_ltrb(x, foot - h, x + w, foot), &bar_paint(foot - h));
            }
            SpectrumStyle::Leds => {
                for i in 0..(h / (LED_PITCH * s)).floor() as i32 {
                    let y = foot - (i as f32 + 1.0) * LED_PITCH * s + (LED_PITCH - LED_H) * s;
                    canvas.draw_rect(vg::Rect::from_xywh(x, y.round(), w, (LED_H * s).round()), &bar_paint(foot - full));
                }
            }
            SpectrumStyle::Dots if h >= 1.0 => {
                canvas.draw_rect(vg::Rect::from_xywh(x, foot - h, w, w), &gfx::fill(BAR_TOP));
            }
            _ => {}
        }
        let peak_v = tallest(peaks, k);
        if peak_v > 0.01 {
            let top = foot - (peak_v * full).round().max(h) - (PEAK_GAP + PEAK_H) * s;
            canvas.draw_rect(vg::Rect::from_xywh(x, top.round(), w, (PEAK_H * s).round()), &gfx::fill(PEAK_INK.with_alpha(PEAK_ALPHA)));
        }
    }
}

/// Levels with full-scale bars and peaks (marks right under the top border),
/// tiny ones and everything between.
fn mixed(seed: u32) -> ([f32; SPECTRUM_BARS], [f32; SPECTRUM_BARS]) {
    let mut x = seed.wrapping_mul(2_654_435_761).max(1);
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        (x % 1000) as f32 / 999.0
    };
    let mut b = [0.0; SPECTRUM_BARS];
    let mut p = [0.0; SPECTRUM_BARS];
    for k in 0..SPECTRUM_BARS {
        b[k] = match k % 6 {
            0 => 0.0,
            1 => 1.0,
            2 => next() * 0.02,
            _ => next(),
        };
        p[k] = if k % 7 == 3 { 1.0 } else { (b[k] + next() * 0.3).min(1.0) };
    }
    (b, p)
}

#[test]
fn over_the_well_the_marks_from_the_sheet_are_the_same_pixels_as_a_draw_per_mark() {
    for (lw, s) in [(1172.0f32, 1.0f32), (1172.0, 1.25), (1172.0, 1.5), (200.0, 1.0), (200.0, 1.5), (533.0, 2.0)] {
        for off in [0.0f32, 3.0, 5.0] {
            let r = gfx::snap(vg::Rect::from_xywh(4.0 + off, 4.0 + off * 2.0, (lw * s).round(), (40.0 * s).round()));
            let (w, h) = (r.right as i32 + 8, r.bottom as i32 + 8);
            let radius = RADIUS_KEY_BIG * s;
            let well = gfx::well_image(r, radius, s).expect("the well's image");
            for style in [SpectrumStyle::Bars, SpectrumStyle::Leds, SpectrumStyle::Dots] {
                for seed in 1..6 {
                    let (bars, peaks) = mixed(seed);
                    let a = pixels(
                        |c| {
                            gfx::well_cached(c, r, radius, s);
                            per_bar_and_mark(c, r, s, style, &bars, &peaks);
                        },
                        w,
                        h,
                    );
                    let b = pixels(
                        |c| {
                            gfx::well_cached(c, r, radius, s);
                            draw_spectrum_on(c, r, s, style, &bars, &peaks, Some(&well));
                        },
                        w,
                        h,
                    );
                    let marks = BAR_SHEET.with(|c| c.borrow().as_ref().is_some_and(|(k, _)| k.5.is_some()));
                    assert!(marks, "{lw} px at {s}x, {style:?}: the marks weren't on the sheet");
                    let differ = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
                    assert_eq!(differ, 0, "{lw} px at {s}x offset {off}, {style:?}, seed {seed}: {differ} pixels differ");
                }
            }
        }
    }
}
