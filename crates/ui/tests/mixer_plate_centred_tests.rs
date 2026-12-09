//! IN1 (d-2026-12-09b-6, Run 19's AL1 finding): the mixer strip's name plate
//! centres its two lines. The ink from line 1's capitals (the number and the
//! name; Main: its name) to line 2's baseline (the badge, capitals) sits
//! midway between the 4 px colour bar and the plate's bottom, at 100 % and
//! 150 %, on a track's strip and on Main. AL1 measured it 1.4 px low.

use ui::views::gfx::{self, Face};
use ui::views::mixer::{plate_baselines, PLATE};

fn cap(face: Face, px: f32, s: f32) -> f32 {
    gfx::font(face, px * s).metrics().1.cap_height
}

/// (space above the ink, space below it), logical px.
fn margins(main: bool, s: f32) -> (f32, f32) {
    let (b1, b2) = plate_baselines(main, s);
    let c1 = if main { cap(Face::SemiBold, 12.0, s) } else { cap(Face::HeavyItalic, 14.0, s) };
    let top = (b1 - c1) / s;
    let bottom = b2 / s;
    (top - (PLATE.1 + 4.0), PLATE.1 + PLATE.3 - bottom)
}

#[test]
fn the_name_plates_two_lines_are_centred_under_the_colour_bar() {
    for main in [false, true] {
        for s in [1.0, 1.5, 2.0] {
            let (above, below) = margins(main, s);
            // Whole device pixels: within one device pixel of centred.
            assert!((above - below).abs() <= 1.0 / s + 0.01, "main {main}, scale {s}: {above:.2} above, {below:.2} below");
            assert!(above > 2.0 && below > 2.0, "main {main}, scale {s}: inside the plate ({above:.2}, {below:.2})");
        }
    }
}

#[test]
fn the_lines_keep_their_spacing() {
    // Line 2's box 1 px under line 1's, as before: about 17 px apart at 100 %.
    let (b1, b2) = plate_baselines(false, 1.0);
    let (c1, c2) = plate_baselines(false, 2.0);
    assert!((b2 - b1 - (c2 - c1) / 2.0).abs() <= 1.0, "{b1} {b2} / {c1} {c2}");
    assert!(b2 > b1 + 8.0, "two lines: {b1} {b2}");
}
