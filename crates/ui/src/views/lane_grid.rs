//! The arrangement's grid lines, and the automation lanes' copy of them
//! (Live 12 manual 6.10, 26.6.2). The lines are the grid in effect, the one
//! positions snap to and Draw Mode steps by: fixed or adaptive, straight or
//! triplet. A lane shows the track rows' lines while Snap to Grid is on, and
//! none while it is off.

use std::cell::RefCell;

use vizia::vg;

use super::gfx;
use crate::snap::Grid;
use crate::state::{MeterMap, Step, Viewport, TICKS_PER_BAR};
use crate::theme::tokens::*;

/// A grid line's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    Bar,
    Beat,
    /// A grid division off the beats.
    Fine,
}

impl Line {
    /// Its colour (VISUAL-SPEC.md §5): the same in the rows and the lanes.
    pub fn color(self) -> Rgba {
        match self {
            Line::Bar => GRID_BAR,
            Line::Beat => GRID_BEAT,
            Line::Fine => Rgba::white(0.01),
        }
    }
}

/// Closer than this (logical px) lines can't be told apart: every other
/// division is left out until the rest are this far apart.
const MIN_LINE_GAP: f64 = 2.0;

/// The spacing of the lines drawn for a grid of `ticks`: the grid itself, or
/// at a zoom too far out for it a power of two of it, so every line drawn is
/// one the grid has.
pub fn spacing(view: &Viewport, ticks: u32) -> u32 {
    spacing_upto(view, ticks, TICKS_PER_BAR)
}

/// [`spacing`], doubling only while under `bar` ticks (the bar in force).
fn spacing_upto(view: &Viewport, ticks: u32, bar: u32) -> u32 {
    let mut step = ticks.max(1);
    while step as f64 * view.px_per_tick < MIN_LINE_GAP && step < bar {
        step *= 2;
    }
    step
}

/// The narrowest gap between bar lines (logical px): zoomed out further,
/// only every 2nd, 4th, … bar has its line.
pub const MIN_BAR_GAP: f64 = 8.0;

/// Every how many bars a bar line is drawn at `px_per_bar` (a power of two;
/// 1 down to `MIN_BAR_GAP` px per bar).
pub fn bar_step(px_per_bar: f64) -> u32 {
    let mut n = 1u32;
    while px_per_bar * (n as f64) < MIN_BAR_GAP && n < 1 << 16 {
        n *= 2;
    }
    n
}

/// Calls `f` with every line's left edge (px, whole) over `left .. left + w`,
/// in drawing order: a bar's inner lines, then its own. The lines are the
/// divisions of the grid in effect (`ticks`, `Arrangement::grid`), counted from
/// the song's start as snapping counts them, and the bars at any grid: a 4/4
/// song's ([`each_line_in`] with no meter changes; `ticks` a 4/4 grid's: a
/// note value, or 2560 for the triplet bar). The reference for
/// `tests/main_lane_view.rs`; views draw with [`each_line_in`].
#[inline]
pub fn each_line(view: &Viewport, ticks: u32, left: f32, w: f32, s: f32, f: impl FnMut(f32, Line)) {
    let four = MeterMap::default();
    each_line_in(view, &four_four(&four, ticks), left, w, s, f);
}

/// A 4/4 song's grid of `ticks` (a note value, or 2560: the triplet bar).
fn four_four(four: &MeterMap, ticks: u32) -> Grid<'_> {
    Grid { meter: four, step: Step { ticks, on: true, bar: false }, bars: !TICKS_PER_BAR.is_multiple_of(ticks) }
}

/// Calls `f` with every line's left edge (px, whole) over `left .. left + w`,
/// in drawing order: a bar's inner lines, then its own. The bars are the
/// meter map's (batch 5 spec §2.3, MT2), and the inner lines the grid's
/// ([`Grid`]: the ticks positions snap to). A line on a beat (the
/// signature's note: eighths in 7/8) is a beat line. Zoomed far out only
/// every 2nd, 4th … bar is drawn, by the bar's own width.
#[inline]
pub fn each_line_in(view: &Viewport, grid: &Grid, left: f32, w: f32, s: f32, mut f: impl FnMut(f32, Line)) {
    // The zoom is in time: a 4/4 bar's width (spec §2.3), so a sixteenth is
    // this sixteenth of it in every meter.
    let ppb = view.px_per_bar() as f32;
    let six_px = ppb / 16.0;
    // From the bar at the left edge, the view's width in 4/4 bars and two
    // more, as the lines have always been drawn.
    let first = grid.meter.bar_at(view.scroll_ticks.max(0.0).floor() as i64);
    let to = first.start + ((w / s / ppb).ceil() as i64 + 2) * TICKS_PER_BAR as i64;
    for b in grid.meter.bars(first.start, to) {
        let full = b.sig.bar_ticks();
        let bars = bar_step(((view.px_per_tick * full as f64) as f32) as f64) as i64;
        if (b.number - 1).rem_euclid(bars) != 0 {
            continue;
        }
        let bx = left + view.tick_to_x(b.start as f64) as f32 * s;
        // Bars thinned out: no lines inside them either.
        if bars == 1 {
            let (s0, _) = grid.counted_from(b.start);
            let step = spacing_upto(view, grid.ticks_in(b.sig), full) as i64;
            let beat = b.sig.beat_ticks() as i64;
            let mut t = s0 + (b.start - s0 + step - 1).div_euclid(step) * step;
            while t < b.end() {
                if t != b.start {
                    // In sixteenths from the bar: whole for a straight grid.
                    let k = (t - b.start) as f32 / (TICKS_PER_BAR / 16) as f32;
                    let line = if (t - b.start) % beat == 0 { Line::Beat } else { Line::Fine };
                    f((bx + k * six_px * s).round(), line);
                }
                t += step;
            }
        }
        f(bx.round(), Line::Bar);
    }
}

/// The grid's lines over `left .. left + w` and `top .. bottom` (whole device
/// px), each `hl` wide, in the colour `ink` gives each kind (`None`: not
/// drawn), as one triangle mesh: two triangles per line, its corners'
/// positions and colours. Only the lines in `clip` are added, cut to it, so a
/// tall view (64 rows) or a wide one costs what its visible part does.
pub fn mesh_in(
    view: &Viewport,
    grid: &Grid,
    (left, w, s): (f32, f32, f32),
    (top, bottom, hl): (f32, f32, f32),
    clip: vg::Rect,
    ink: impl Fn(Line) -> Option<Rgba>,
) -> (Vec<vg::Point>, Vec<vg::Color>) {
    let (top, bottom) = (top.max(clip.top).round(), bottom.min(clip.bottom).round());
    let (mut pos, mut col) = (vec![], vec![]);
    if bottom > top {
        each_line_in(view, grid, left, w, s, |x, line| {
            let Some(c) = ink(line) else { return };
            if x + hl <= clip.left || x >= clip.right {
                return;
            }
            let (l, r) = (x, x + hl);
            pos.extend([(l, top), (r, top), (l, bottom), (r, top), (r, bottom), (l, bottom)].map(vg::Point::from));
            col.extend([c.c4f().to_color(); 6]);
        });
    }
    (pos, col)
}

/// Draws the grid's lines (`mesh`) in one draw call, whatever their number.
/// Every edge is on a whole device pixel, so there is nothing to antialias or
/// tessellate, and the pixels are those of a rect per line on a GPU canvas
/// and a CPU one (the colours per corner are 8-bit, as a rect's are drawn).
/// A path of many rects measured slower than the rects on a GPU canvas (T33).
pub fn draw_lines_in(
    canvas: &vg::Canvas,
    view: &Viewport,
    grid: &Grid,
    across: (f32, f32, f32),
    down: (f32, f32, f32),
    clip: vg::Rect,
    ink: impl Fn(Line) -> Option<Rgba>,
) {
    let (pos, col) = mesh_in(view, grid, across, down, clip, ink);
    if pos.is_empty() {
        return;
    }
    let mut b = vg::vertices::Builder::new(vg::vertices::VertexMode::Triangles, pos.len(), 0, vg::vertices::BuilderFlags::HAS_COLORS);
    b.positions().copy_from_slice(&pos);
    if let Some(c) = b.colors() {
        c.copy_from_slice(&col);
    }
    // No shader: the corners' own colours, blended over what is there.
    canvas.draw_vertices(&b.detach(), vg::BlendMode::Dst, &vg::Paint::default());
}

/// [`mesh_in`] for a 4/4 song with no meter changes and a grid of `ticks`.
#[cfg(test)]
pub fn mesh(view: &Viewport, ticks: u32, across: (f32, f32, f32), down: (f32, f32, f32), clip: vg::Rect, ink: impl Fn(Line) -> Option<Rgba>) -> (Vec<vg::Point>, Vec<vg::Color>) {
    let four = MeterMap::default();
    mesh_in(view, &four_four(&four, ticks), across, down, clip, ink)
}

/// [`draw_lines_in`] for a 4/4 song with no meter changes and a grid of `ticks`.
#[cfg(test)]
pub fn draw_lines(canvas: &vg::Canvas, view: &Viewport, ticks: u32, across: (f32, f32, f32), down: (f32, f32, f32), clip: vg::Rect, ink: impl Fn(Line) -> Option<Rgba>) {
    let four = MeterMap::default();
    draw_lines_in(canvas, view, &four_four(&four, ticks), across, down, clip, ink)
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

/// The strip's key: (scroll, px per bar, left, width, scale) as bits, the
/// grid and the meter map's key.
type Key = (u64, u64, u32, i32, u32, Step, u64);

/// A lane band with its lines, kept as an image one pixel tall and stretched
/// over each lane: the lanes redraw every frame while playing, and one image
/// per lane costs what its plain fill did.
#[derive(Default)]
pub struct Strip(RefCell<Option<(Key, vg::Image)>>);

impl Strip {
    /// Fills `band` (its left and right are the view's) with the lane's
    /// background and, while the grid is on, its lines over it.
    pub fn draw(&self, canvas: &vg::Canvas, view: &Viewport, band: vg::Rect, s: f32, grid: &Grid) {
        let mut cache = self.0.borrow_mut();
        let w = band.width().ceil() as i32;
        let lines = grid.step.on;
        let meter = if lines { crate::snap::meter_key(grid.meter) } else { 0 };
        let key = (view.scroll_ticks.to_bits(), view.px_per_bar().to_bits(), band.left.to_bits(), w, s.to_bits(), grid.step, meter);
        if lines && cache.as_ref().is_none_or(|(k, _)| *k != key) {
            *cache = vg::surfaces::raster_n32_premul((w.max(1), 1)).map(|mut surface| {
                let c = surface.canvas();
                c.draw_rect(vg::Rect::from_wh(w as f32, 1.0), &gfx::fill(AUTO_LANE_BG));
                let hl = gfx::hairline(s);
                each_line_in(view, grid, band.left, band.width(), s, |x, line| {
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
#[path = "lane_grid_meter_tests.rs"]
mod meter_tests;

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

    /// The lines the rows were drawn with before the grid set them: bars,
    /// beats from 48 px per bar, sixteenths from 160.
    fn zoom_lines(view: &Viewport, w: f32, s: f32) -> Vec<f32> {
        let ppb = view.px_per_bar() as f32;
        let first = (view.scroll_ticks / TICKS_PER_BAR as f64).floor() as i64;
        let mut v = vec![];
        for bar in first.max(0)..first + (w / s / ppb).ceil() as i64 + 2 {
            let bx = view.tick_to_x((bar as u32 * TICKS_PER_BAR) as f64) as f32 * s;
            for k in 1..16u32 {
                if if k % 4 == 0 { ppb >= 48.0 } else { ppb / 16.0 >= 10.0 } {
                    v.push((bx + k as f32 * (ppb / 16.0) * s).round());
                }
            }
            v.push(bx.round());
        }
        v
    }

    fn grid_lines(a: &Arrangement, w: f32, s: f32) -> Vec<f32> {
        let mut v = vec![];
        each_line(&a.view, a.grid().ticks, 0.0, w, s, |x, _| v.push(x));
        v
    }

    /// Draw cost: where the grid is what the zoom drew, the same lines in the
    /// same pixels, and no more of them. At the widest zoom, at every grid, at
    /// most one line per `MIN_LINE_GAP`, and the bars.
    #[test]
    fn no_more_lines_than_before_where_the_grid_equals_them() {
        const VIEW: f32 = 1440.0;
        for s in [1.0f32, 1.25, 2.0] {
            for scroll in [0.0, 1234.5, 96000.0] {
                for (ppb, snap) in [(24.0, Snap::Bar), (47.0, Snap::Bar), (48.0, Snap::Quarter), (92.0, Snap::Quarter), (159.0, Snap::Quarter), (160.0, Snap::Sixteenth), (320.0, Snap::Sixteenth), (640.0, Snap::Sixteenth)] {
                    let a = Arrangement { snap, ..song(true, ppb, scroll) };
                    assert_eq!(grid_lines(&a, VIEW * s, s), zoom_lines(&a.view, VIEW * s, s), "scale {s}, {ppb} px per bar, scroll {scroll}");
                }
                for snap in Snap::ALL {
                    for triplet in [false, true] {
                        let mut a = Arrangement { snap, ..song(true, Viewport::MIN_PX_PER_BAR, scroll) };
                        a.grid_opts.triplet = triplet;
                        let n = grid_lines(&a, VIEW * s, s).len();
                        let bars = zoom_lines(&a.view, VIEW * s, s).len();
                        assert!(n <= bars * (Viewport::MIN_PX_PER_BAR / MIN_LINE_GAP) as usize + bars, "{snap:?}, triplet {triplet}: {n} lines, {bars} bars");
                    }
                }
            }
        }
    }

    /// 26.6.2: the edges of a step drawn in Draw Mode are lines on screen,
    /// wherever divisions can be told apart.
    #[test]
    fn a_draw_mode_step_is_between_two_lines() {
        for ppb in [24.0, 48.0, 92.0, 160.0, 320.0, 640.0] {
            for (adaptive, triplet) in [(false, false), (false, true), (true, false), (true, true)] {
                for snap in Snap::ALL {
                    let mut a = song(true, ppb, 0.0);
                    a.snap = snap;
                    a.grid_opts.adaptive = adaptive;
                    a.grid_opts.triplet = triplet;
                    let g = autolanes::lanes(&a).remove(0);
                    let mut stroke = crate::views::lane_draw::Stroke::default();
                    stroke.draw(&mut a, &g, 333.0, g.top + 12.0, false);
                    stroke.finish(&mut a, &g.key);
                    let ticks = a.grid().ticks;
                    if spacing(&a.view, ticks) != ticks {
                        continue;
                    }
                    let lines = grid_lines(&a, 4000.0, 1.0);
                    let cell = a.view.x_to_tick(333.0) as u32 / ticks * ticks;
                    let pts = &a.automation.get(&g.key).unwrap().points;
                    for t in [cell, cell + ticks] {
                        assert!(pts.iter().any(|p| p.t == t), "{ppb} px per bar, {}: no step edge at {t}", a.grid_label());
                        let x = a.view.tick_to_x(t as f64) as f32;
                        assert!(lines.iter().any(|l| (l - x).abs() <= 0.51), "{ppb} px per bar, {}: no line at {x}", a.grid_label());
                    }
                    // And none between the edges (but a bar).
                    let (x0, x1) = (a.view.tick_to_x(cell as f64) as f32, a.view.tick_to_x((cell + ticks) as f64) as f32);
                    for l in lines.iter().filter(|l| **l > x0 + 0.51 && **l < x1 - 0.51) {
                        let t = a.view.x_to_tick(*l as f64);
                        let off = (t / TICKS_PER_BAR as f64).fract();
                        assert!(off.min(1.0 - off) * ppb <= 0.51, "{ppb} px per bar, {}: a line inside the step, at {l}", a.grid_label());
                    }
                }
            }
        }
    }

    /// 64 rows of 72 px seen through a 1440 x 900 view, scrolled half way
    /// down: (view, rows' top, rows' bottom) in device px at scale `s`.
    fn tall(s: f32) -> (vg::Rect, f32, f32) {
        let view = vg::Rect::from_xywh(0.0, 0.0, (1440.0 * s).round(), (900.0 * s).round());
        let top = (-2000.0 * s).round();
        (view, top, top + (64.0 * 72.0 * s).round())
    }

    /// Every grid in every mode, over the zooms the s64 scenes pass through.
    fn every_grid(mut f: impl FnMut(&Arrangement, f32)) {
        for s in [1.0f32, 1.25, 1.5, 2.0] {
            for ppb in [Viewport::MIN_PX_PER_BAR, 24.0, 40.0, 92.0, 160.0, 320.0, 640.0] {
                for (adaptive, triplet) in [(false, false), (false, true), (true, false), (true, true)] {
                    for snap in Snap::ALL {
                        let mut a = song(true, ppb, 1234.5);
                        a.snap = snap;
                        a.grid_opts.adaptive = adaptive;
                        a.grid_opts.triplet = triplet;
                        f(&a, s);
                    }
                }
            }
        }
    }

    /// Draw cost (T33): the grid over 64 rows is one draw call, however many
    /// lines it has, and only the lines in the view, cut to it.
    #[test]
    fn the_grid_is_one_draw_and_only_what_is_seen() {
        every_grid(|a, s| {
            let (view, top, bottom) = tall(s);
            let hl = gfx::hairline(s);
            let mut rec = vg::PictureRecorder::new();
            let c = rec.begin_recording(view, false);
            draw_lines(c, &a.view, a.grid().ticks, (view.left, view.width(), s), (top, bottom, hl), view, |l| Some(l.color()));
            let ops = rec.finish_recording_as_picture(None).unwrap().approximate_op_count();
            let mut seen = 0;
            each_line(&a.view, a.grid().ticks, view.left, view.width(), s, |x, _| seen += usize::from(x + hl > view.left && x < view.right));
            let what = format!("scale {s}, {} px per bar, {}", a.view.px_per_bar(), a.grid_label());
            assert!(ops <= 1, "{what}: {ops} draws for {seen} lines");
            let (pos, _) = mesh(&a.view, a.grid().ticks, (view.left, view.width(), s), (top, bottom, hl), view, |l| Some(l.color()));
            assert_eq!(pos.len(), 6 * seen, "{what}: two triangles per line seen");
            for p in &pos {
                assert!(p.x >= view.left - hl && p.x <= view.right + hl && p.y >= view.top && p.y <= view.bottom, "{what}: {p:?} outside the view");
            }
        });
    }

    /// The fills are the pixels a rect per line drew (T33's drawing).
    #[test]
    fn the_batched_grid_draws_the_same_pixels() {
        every_grid(|a, s| {
            let (view, top, bottom) = tall(s);
            let hl = gfx::hairline(s);
            let draw = |batched: bool| {
                let mut surface = vg::surfaces::raster_n32_premul((view.width() as i32, view.height() as i32)).unwrap();
                let c = surface.canvas();
                c.clear(vg::Color::from_rgb(0x17, 0x17, 0x17));
                if batched {
                    draw_lines(c, &a.view, a.grid().ticks, (view.left, view.width(), s), (top, bottom, hl), view, |l| Some(l.color()));
                } else {
                    each_line(&a.view, a.grid().ticks, view.left, view.width(), s, |x, line| {
                        c.draw_rect(vg::Rect::from_xywh(x, top.max(view.top), hl, bottom - top.max(view.top)), &gfx::fill(line.color()));
                    });
                }
                let img = surface.image_snapshot();
                let px = img.peek_pixels().unwrap();
                (0..view.width() as i32).flat_map(|x| [0, view.height() as i32 / 2, view.height() as i32 - 1].map(|y| px.get_color((x, y)))).collect::<Vec<_>>()
            };
            let (new, old) = (draw(true), draw(false));
            let off: Vec<_> = (0..new.len()).filter(|i| new[*i] != old[*i]).map(|i| (i / 3, new[i], old[i])).take(4).collect();
            assert!(off.is_empty(), "scale {s}, {} px per bar, {}: (x, drawn, a rect per line) {off:?}", a.view.px_per_bar(), a.grid_label());
        });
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

    /// AR-20: zoomed out past 8 px a bar, only every 2nd, 4th, ... bar has
    /// its line, so the lines stay at least `MIN_BAR_GAP` apart.
    #[test]
    fn bars_thin_out_when_zoomed_far_out() {
        assert_eq!(bar_step(24.0), 1);
        assert_eq!(bar_step(8.0), 1);
        assert_eq!(bar_step(4.0), 2);
        assert_eq!(bar_step(Viewport::MIN_PX_PER_BAR), 4);
        for ppb in [Viewport::MIN_PX_PER_BAR, 3.0, 5.0, 7.9] {
            let a = song(true, ppb, 0.0);
            let mut xs = grid_lines(&a, 1440.0, 1.0);
            xs.sort_by(f32::total_cmp);
            assert!(xs.windows(2).all(|w| w[1] - w[0] >= MIN_BAR_GAP as f32 - 1.0), "{ppb}: {xs:?}");
            // The ruler labels only bars that have a line.
            assert_eq!(crate::views::ruler::label_step(ppb) % bar_step(ppb), 0, "{ppb}");
        }
    }
}
