//! The scrub area's own cursor: a small speaker (CU1, d-2026-12-10-12).
//!
//! Live shows a speaker-shaped pointer over its scrub areas (Live 12 manual, "The Clip Scrub
//! Areas" figure). This one is our own pixel art: a black speaker with two sound waves and a
//! white outline, drawn here from [`SPEAKER`] and handed to the toolkit as a cursor image.

use std::sync::{Mutex, OnceLock};

use vizia::prelude::*;

/// The speaker, 16 x 16 at 100 %: `#` ink, anything else clear. The white outline is drawn
/// around the ink (its 8 neighbors) by [`speaker_rgba`].
pub const SPEAKER: [&str; 16] = [
    "................",
    "................",
    ".......#........",
    "......##...#....",
    ".....###....#...",
    "....####.#...#..",
    ".#######..#..#..",
    ".#######..#..#..",
    ".#######..#..#..",
    ".#######..#..#..",
    "....####.#...#..",
    ".....###....#...",
    "......##...#....",
    ".......#........",
    "................",
    "................",
];

/// The pixel that points (at 100 %): the middle of the image, so the scrub lands under the
/// speaker's middle.
pub const SPEAKER_HOTSPOT: (u16, u16) = (8, 8);

/// The ink and outline colors (RGBA).
const INK: [u8; 4] = [0, 0, 0, 255];
const OUTLINE: [u8; 4] = [255, 255, 255, 255];

/// How many screen pixels one art pixel takes at `scale_factor`. macOS sizes a cursor image
/// in points (the system doubles it on a Retina screen), so it gets the 100 % image there.
pub fn art_scale(scale_factor: f32) -> u16 {
    if cfg!(target_os = "macos") {
        1
    } else {
        (scale_factor.round() as u16).clamp(1, 4)
    }
}

/// The speaker as RGBA rows, each art pixel `k` x `k` screen pixels: ink, its outline, clear
/// elsewhere. Returns the pixels and the side length.
pub fn speaker_rgba(k: u16) -> (Vec<u8>, u16) {
    let n = SPEAKER.len();
    let ink = |r: isize, c: isize| {
        (0..n as isize).contains(&r) && (0..n as isize).contains(&c) && SPEAKER[r as usize].as_bytes()[c as usize] == b'#'
    };
    let side = n as u16 * k;
    let mut out = vec![0u8; side as usize * side as usize * 4];
    for r in 0..n as isize {
        for c in 0..n as isize {
            let px = if ink(r, c) {
                INK
            } else if (-1..=1).any(|dr| (-1..=1).any(|dc| ink(r + dr, c + dc))) {
                OUTLINE
            } else {
                continue;
            };
            for y in 0..k as usize {
                for x in 0..k as usize {
                    let at = ((r as usize * k as usize + y) * side as usize + c as usize * k as usize + x) * 4;
                    out[at..at + 4].copy_from_slice(&px);
                }
            }
        }
    }
    (out, side)
}

/// The speaker cursor for `scale_factor`.
pub fn speaker(scale_factor: f32) -> CursorImage {
    speaker_at(art_scale(scale_factor))
}

/// The speaker with each art pixel `k` x `k`, built once per `k`.
fn speaker_at(k: u16) -> CursorImage {
    static BUILT: OnceLock<Mutex<Vec<(u16, CursorImage)>>> = OnceLock::new();
    let mut built = BUILT.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, img)) = built.iter().find(|(s, _)| *s == k) {
        return img.clone();
    }
    let (rgba, side) = speaker_rgba(k);
    let img = CursorImage::from_rgba(rgba, side, side, SPEAKER_HOTSPOT.0 * k, SPEAKER_HOTSPOT.1 * k)
        .expect("the speaker art is square and its hotspot inside");
    built.push((k, img.clone()));
    img
}

/// Whether `img` is the speaker at some scale (the state hook names it).
pub fn is_speaker(img: &CursorImage) -> bool {
    let n = SPEAKER.len() as u16;
    let k = img.width() / n;
    (1..=4).contains(&k) && img.width() == n * k && speaker_at(k) == *img
}

/// What a scrub area sends the window at `scale_factor`: the speaker (MS10's
/// own scrub cursor, Live's shape since CU1).
pub fn event(scale_factor: f32) -> WindowEvent {
    WindowEvent::SetCursorImage(speaker(scale_factor))
}

/// Shows the speaker cursor (over a scrub area).
pub fn show(cx: &mut EventContext) {
    cx.emit(event(cx.scale_factor()));
}
