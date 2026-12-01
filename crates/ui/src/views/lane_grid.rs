//! The arrangement's grid lines, and the automation lanes' copy of them
//! (Live 12 manual 6.10, 26.6.2): a lane shows the lines the track rows show
//! while Snap to Grid is on, and none while it is off.

use std::cell::RefCell;

use vizia::vg;

use super::gfx;
use crate::state::{Viewport, TICKS_PER_BAR};
use crate::theme::tokens::*;

/// A grid line's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Bar,
    Beat,
    Sixteenth,
}

impl Line {
    /// Its colour (VISUAL-SPEC.md §5): the same in the rows and the lanes.
    pub fn color(self) -> Rgba {
        match self {
            Line::Bar => GRID_BAR,
            Line::Beat => GRID_BEAT,
            Line::Sixteenth => Rgba::white(0.01),
        }
    }
}

/// Calls `f` with every line's left edge (px, whole) over `left .. left + w`,
/// in drawing order: a bar's inner lines, then its own.
#[inline]
pub fn each_line(view: &Viewport, left: f32, w: f32, s: f32, mut f: impl FnMut(f32, Line)) {
    let ppb = view.px_per_bar() as f32;
    let first_bar = (view.scroll_ticks / TICKS_PER_BAR as f64).floor() as i64;
    let nbars = (w / s / ppb).ceil() as i64 + 2;
    for bar in first_bar.max(0)..first_bar + nbars {
        let bx = left + view.tick_to_x((bar as u32 * TICKS_PER_BAR) as f64) as f32 * s;
        let six_px = ppb / 16.0;
        for k in 1..16u32 {
            let x = (bx + k as f32 * six_px * s).round();
            if k % 4 == 0 {
                if ppb >= 48.0 {
                    f(x, Line::Beat);
                }
            } else if six_px >= 10.0 {
                f(x, Line::Sixteenth);
            }
        }
        f(bx.round(), Line::Bar);
    }
}

/// The lines Main's row shows: its bars only (the board), and as a lane in
/// Automation Mode every line the lanes show, or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MainLines {
    Bars,
    All,
    None,
}

pub fn main_lines(auto_mode: bool, snap: bool) -> MainLines {
    match (auto_mode, snap) {
        (false, _) => MainLines::Bars,
        (true, true) => MainLines::All,
        (true, false) => MainLines::None,
    }
}

/// The strip's key: (scroll, px per bar, left, width, scale) as bits.
type Key = (u64, u64, u32, i32, u32);

/// A lane band with its lines, kept as an image one pixel tall and stretched
/// over each lane: the lanes redraw every frame while playing, and one image
/// per lane costs what its plain fill did.
#[derive(Default)]
pub struct Strip(RefCell<Option<(Key, vg::Image)>>);

impl Strip {
    /// Fills `band` (its left and right are the view's) with the lane's
    /// background and, when `lines`, the grid lines over it.
    pub fn draw(&self, canvas: &vg::Canvas, view: &Viewport, band: vg::Rect, s: f32, lines: bool) {
        let mut cache = self.0.borrow_mut();
        let w = band.width().ceil() as i32;
        let key = (view.scroll_ticks.to_bits(), view.px_per_bar().to_bits(), band.left.to_bits(), w, s.to_bits());
        if lines && cache.as_ref().is_none_or(|(k, _)| *k != key) {
            *cache = vg::surfaces::raster_n32_premul((w.max(1), 1)).map(|mut surface| {
                let c = surface.canvas();
                c.draw_rect(vg::Rect::from_wh(w as f32, 1.0), &gfx::fill(AUTO_LANE_BG));
                let hl = gfx::hairline(s);
                each_line(view, band.left, band.width(), s, |x, line| {
                    c.draw_rect(vg::Rect::from_xywh(x - band.left, 0.0, hl, 1.0), &gfx::fill(line.color()));
                });
                (key, surface.image_snapshot())
            });
        }
        match cache.as_ref().filter(|_| lines) {
            Some((_, img)) => {
                let dst = vg::Rect::from_xywh(band.left, band.top, w as f32, band.height());
                canvas.draw_image_rect(img, None, dst, &vg::Paint::default());
            }
            None => {
                canvas.draw_rect(band, &gfx::fill(AUTO_LANE_BG));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Arrangement, Snap, PPQ};
    use crate::views::autolanes::{self, Editor};

    fn song(snap: bool, ppb: f64, scroll: f64) -> Arrangement {
        let mut a = Arrangement::new_project();
        a.set_auto_mode(true);
        a.grid_opts.snap = snap;
        a.view.px_per_tick = ppb / TICKS_PER_BAR as f64;
        a.view.scroll_ticks = scroll;
        a
    }

    const W: i32 = 900;

    /// The lanes as they are drawn (real `autolanes::draw`), at scale `s`:
    /// the red channel of each lane's pixel row `dy` px above its bottom.
    fn rows(a: &Arrangement, ed: &Editor, s: f32) -> Vec<Vec<u8>> {
        let h = (a.lanes_height() * s).ceil() as i32;
        let mut surface = vg::surfaces::raster_n32_premul((W, h)).unwrap();
        let rect = vg::Rect::from_xywh(0.0, 0.0, W as f32, h as f32);
        let lanes = autolanes::lanes(a);
        autolanes::draw(surface.canvas(), a, (0.0, 120.0), &lanes, rect, 0.0, s, ed);
        let img = surface.image_snapshot();
        let px = img.peek_pixels().unwrap();
        lanes.iter().map(|g| {
            let y = ((g.top + g.h) * s).round() as i32 - 3;
            (0..W).map(|x| px.get_color((x, y)).r()).collect()
        }).collect()
    }

    /// A lane's lines are the grid in effect (manual 6.10, 26.6.2): one at every
    /// division, at every size, fixed and adaptive, straight and triplet. Bars
    /// `#262626` always; divisions on a beat `#1D1D1D`, the others faint,
    /// `#111111` between. Divisions under 2 px apart are thinned by halves, so
    /// what is drawn is still on the grid.
    #[test]
    fn a_lane_draws_the_grid_in_effect() {
        for s in [1.0f32, 1.25, 2.0] {
            for (ppb, scroll) in [(24.0, 0.0), (40.0, 960.0), (92.0, 0.0), (92.0, 1234.5), (320.0, 700.0)] {
                for (adaptive, triplet) in [(false, false), (false, true), (true, false), (true, true)] {
                    for snap in Snap::ALL {
                        let mut a = song(true, ppb, scroll);
                        a.snap = snap;
                        a.grid_opts.adaptive = adaptive;
                        a.grid_opts.triplet = triplet;
                        let hl = gfx::hairline(s) as i32;
                        let mut want = vec![0x11u8; W as usize];
                        // Worked out here from the grid, not by the code under test.
                        let px = |t: u32| (((t as f64 - scroll) * ppb / TICKS_PER_BAR as f64) as f32 * s).round() as i32;
                        let mut put = |t: u32, v: u8| {
                            for c in (px(t)..px(t) + hl).filter(|c| (0..W).contains(c)) {
                                want[c as usize] = v;
                            }
                        };
                        let mut step = a.grid().ticks;
                        while step as f64 * ppb / (TICKS_PER_BAR as f64) < 2.0 {
                            step *= 2;
                        }
                        for t in (0..80 * TICKS_PER_BAR).step_by(step as usize) {
                            put(t, if t % PPQ == 0 { 0x1D } else { 0x13 });
                        }
                        for t in (0..80 * TICKS_PER_BAR).step_by(TICKS_PER_BAR as usize) {
                            put(t, 0x26);
                        }
                        for (i, got) in rows(&a, &Editor::default(), s).into_iter().enumerate() {
                            let off: Vec<_> = (0..W as usize).filter(|x| (got[*x] as i32 - want[*x] as i32).abs() > 1).map(|x| (x, got[x], want[x])).take(6).collect();
                            assert!(off.is_empty(), "scale {s}, {ppb} px per bar, scroll {scroll}, grid {}, lane {i}: (x, drawn, expected) {off:?}", a.grid_label());
                        }
                    }
                }
            }
        }
    }

    /// Snap to Grid off: no lines. The same editor follows the toggle and the
    /// zoom (nothing stale is kept).
    #[test]
    fn the_lines_follow_snap_to_grid_and_the_view() {
        let ed = Editor::default();
        let lines = |a: &Arrangement| rows(a, &ed, 1.0).iter().map(|r| r.iter().filter(|v| **v != 0x11).count()).max().unwrap();
        let song = |snap, ppb| Arrangement { snap: Snap::Quarter, ..song(snap, ppb, 0.0) };
        let on = lines(&song(true, 92.0));
        assert_eq!(on, 40, "900 px of 92 px bars: 10 bar and 30 beat lines");
        assert_eq!(lines(&song(false, 92.0)), 0);
        assert_eq!(lines(&song(true, 92.0)), on);
        assert_ne!(lines(&song(true, 40.0)), on);
        assert_eq!(lines(&song(true, 92.0)), on);
        // The same editor and view: only the grid changes.
        let mut a = song(true, 92.0);
        a.snap = Snap::Bar;
        assert_eq!(lines(&a), 10, "the bars");
        a.snap = Snap::Eighth;
        assert_eq!(lines(&a), 79, "eight to a bar");
        a.grid_opts.triplet = true;
        assert_eq!(lines(&a), 118, "twelve to a bar");
        a.snap = Snap::Quarter;
        a.grid_opts.triplet = false;
        assert_eq!(lines(&a), on);
    }

    /// Main's row follows as a lane, and is its board outside Automation Mode.
    #[test]
    fn mains_row_follows_in_automation_mode_only() {
        for (auto, snap, want) in [(false, true, MainLines::Bars), (false, false, MainLines::Bars), (true, true, MainLines::All), (true, false, MainLines::None)] {
            assert_eq!(main_lines(auto, snap), want, "automation mode {auto}, snap {snap}");
        }
    }

    /// The line is whole from the band's first pixel row to its last, and the
    /// row hairline under it stays.
    #[test]
    fn the_lines_fill_the_band_and_stop_at_the_hairline() {
        let a = song(true, 92.0, 0.0);
        let h = a.lanes_height().ceil() as i32;
        let mut surface = vg::surfaces::raster_n32_premul((W, h)).unwrap();
        let lanes = autolanes::lanes(&a);
        autolanes::draw(surface.canvas(), &a, (0.0, 120.0), &lanes, vg::Rect::from_xywh(0.0, 0.0, W as f32, h as f32), 0.0, 1.0, &Editor::default());
        let img = surface.image_snapshot();
        let px = img.peek_pixels().unwrap();
        let g = &lanes[0];
        let (top, bottom) = (g.top.round() as i32, (g.top + g.h).round() as i32);
        // x 92: bar 2's line (the dashed value line may cross it once).
        let odd = (top..bottom).filter(|y| px.get_color((92, *y)).r() != 0x26).count();
        assert!(odd <= 3, "{odd} of {} rows aren't the line", bottom - top);
        assert_eq!(px.get_color((92, bottom)).r(), 0x1A, "the row hairline");
    }
}
