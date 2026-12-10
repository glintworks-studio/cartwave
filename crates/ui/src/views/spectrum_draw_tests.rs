//! PF1: the spectrum drawn in a few regions (the bars one region per height,
//! the peak marks, LEDs and dots one region each) gives the same pixels as the old
//! way, a draw per bar and per peak mark with a gradient made per bar. `old`
//! below is that code as it was on main 29a0ecd, kept only as the reference.

use super::*;

fn old(canvas: &Canvas, r: vg::Rect, s: f32, style: SpectrumStyle, bars: &[f32; SPECTRUM_BARS], peaks: &[f32; SPECTRUM_BARS]) {
    let hl = gfx::hairline(s);
    let foot = (r.bottom - hl - SPECTRUM_PAD_BOTTOM * s).round();
    let full = foot - (r.top + hl) - (PEAK_H + PEAK_GAP) * s;
    let w = (SPECTRUM_BAR_W * s).round();
    let x_of = |k: usize| (r.left + hl + (SPECTRUM_PAD_X + k as f32 * SPECTRUM_PITCH) * s).round();
    let bar_paint = |top: f32| gfx::shaded(gfx::linear((0.0, foot), (0.0, top), &[BAR_FOOT, BAR_MID, BAR_TOP], Some(&[0.0, 0.6, 1.0])));
    let peak = gfx::fill(PEAK_INK.with_alpha(PEAK_ALPHA));
    let mut line = vg::PathBuilder::new();
    let n_bars = super::super::barfit::bars(r.width() / s + 0.5);
    let tallest = |v: &[f32; SPECTRUM_BARS], k: usize| super::super::barfit::level(v, k, n_bars);
    for k in 0..n_bars {
        let x = x_of(k);
        let h = (tallest(bars, k) * full).round();
        let peak_v = tallest(peaks, k);
        let ph = (peak_v * full).round();
        match style {
            SpectrumStyle::Bars => {
                if h >= 1.0 {
                    canvas.draw_rect(vg::Rect::from_ltrb(x, foot - h, x + w, foot), &bar_paint(foot - h));
                }
            }
            SpectrumStyle::Leds => {
                let paint = bar_paint(foot - full);
                let n = (h / (LED_PITCH * s)).floor() as i32;
                for i in 0..n {
                    let y = foot - (i as f32 + 1.0) * LED_PITCH * s + (LED_PITCH - LED_H) * s;
                    canvas.draw_rect(vg::Rect::from_xywh(x, y.round(), w, (LED_H * s).round()), &paint);
                }
            }
            SpectrumStyle::Line => {
                let p = (x + w * 0.5, foot - h);
                if k == 0 {
                    line.move_to(p);
                } else {
                    line.line_to(p);
                }
            }
            SpectrumStyle::Dots => {
                if h >= 1.0 {
                    canvas.draw_rect(vg::Rect::from_xywh(x, foot - h, w, w), &gfx::fill(BAR_TOP));
                }
            }
        }
        if style != SpectrumStyle::Line && peak_v > 0.01 {
            let top = foot - ph.max(h) - (PEAK_GAP + PEAK_H) * s;
            canvas.draw_rect(vg::Rect::from_xywh(x, top.round(), w, (PEAK_H * s).round()), &peak);
        }
    }
    if style == SpectrumStyle::Line && bars.iter().any(|b| *b > 0.0) {
        let path = line.detach();
        let mut area = vg::PathBuilder::new();
        area.add_path(&path);
        area.line_to((x_of(n_bars - 1) + w * 0.5, foot));
        area.line_to((x_of(0) + w * 0.5, foot));
        area.close();
        canvas.draw_path(&area.detach(), &gfx::fill(BAR_MID.with_alpha(0.15)));
        let mut p = gfx::stroke(BAR_TOP, 1.5 * s);
        p.set_stroke_join(vg::PaintJoin::Round);
        canvas.draw_path(&path, &p);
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

/// Levels from a fixed seed: silence, full scale, tiny values and everything between.
fn levels(seed: u32) -> ([f32; SPECTRUM_BARS], [f32; SPECTRUM_BARS]) {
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
        b[k] = match k % 5 {
            0 => 0.0,
            1 => 1.0,
            2 => next() * 0.02,
            _ => next(),
        };
        p[k] = (b[k] + next() * 0.3).min(1.0);
    }
    (b, p)
}

#[test]
fn the_shared_gradient_draws_the_same_pixels_as_a_gradient_per_bar() {
    // The wide well (row 2 at 1440: 1172 px), a narrow one (the old top-bar cell) and an odd width; 100, 150 and 200 %.
    for (lw, s) in [(1172.0f32, 1.0f32), (1172.0, 1.5), (200.0, 1.0), (200.0, 1.5), (533.0, 2.0)] {
        let (w, h) = ((lw * s) as i32 + 8, (48.0 * s) as i32 + 8);
        let r = vg::Rect::from_xywh(4.0, 4.0, (lw * s).round(), (40.0 * s).round());
        for style in SpectrumStyle::ALL {
            for seed in 1..6 {
                let (bars, peaks) = levels(seed);
                let a = pixels(|c| old(c, r, s, style, &bars, &peaks), w, h);
                let b = pixels(|c| draw_spectrum(c, r, s, style, &bars, &peaks), w, h);
                let differ = a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p != q).count();
                assert_eq!(differ, 0, "{lw} px at {s}x, {style:?}, seed {seed}: {differ} pixels differ");
                assert!(a.chunks(4).any(|p| p[0] > 60), "{lw} px at {s}x, {style:?}, seed {seed}: nothing drawn");
            }
        }
    }
}
