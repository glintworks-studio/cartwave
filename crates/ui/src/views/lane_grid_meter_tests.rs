//! MT2: the grid's lines, the ruler's bars, the Overview's length and the
//! piano roll's ruler counted by the meter map.

use super::{each_line_in, Line};
use crate::snap::meter_tests::exit_map;
use crate::state::meter::MeterMap;
use crate::state::{Arrangement, Snap, Viewport, PPQ, TICKS_PER_BAR};

/// The lines as `each_line` drew them before the meter map (its code, kept
/// here as the reference): bars every 3840 ticks, the grid's divisions
/// counted from the song's start.
fn lines_before(view: &Viewport, ticks: u32, left: f32, w: f32, s: f32) -> Vec<(f32, Line)> {
    let mut v = vec![];
    let ppb = view.px_per_bar() as f32;
    let first_bar = (view.scroll_ticks / TICKS_PER_BAR as f64).floor() as i64;
    let nbars = (w / s / ppb).ceil() as i64 + 2;
    let six_px = ppb / 16.0;
    let step = super::spacing(view, ticks);
    let bars = super::bar_step(ppb as f64) as i64;
    for bar in first_bar.max(0)..first_bar + nbars {
        if bar % bars != 0 {
            continue;
        }
        let bar0 = bar as u32 * TICKS_PER_BAR;
        let bx = left + view.tick_to_x(bar0 as f64) as f32 * s;
        let mut t = if bars > 1 { bar0 + TICKS_PER_BAR } else { bar0.next_multiple_of(step) };
        while t < bar0 + TICKS_PER_BAR {
            if t != bar0 {
                let k = (t - bar0) as f32 / (TICKS_PER_BAR / 16) as f32;
                let line = if t.is_multiple_of(PPQ) { Line::Beat } else { Line::Fine };
                v.push(((bx + k * six_px * s).round(), line));
            }
            t += step;
        }
        v.push((bx.round(), Line::Bar));
    }
    v
}

fn song(snap: Snap, triplet: bool, adaptive: bool, ppb: f64, scroll: f64) -> Arrangement {
    let mut a = Arrangement::new_project();
    a.snap = snap;
    a.grid_opts.triplet = triplet;
    a.grid_opts.adaptive = adaptive;
    a.view.px_per_tick = ppb / TICKS_PER_BAR as f64;
    a.view.scroll_ticks = scroll;
    a
}

fn lines(a: &Arrangement, left: f32, w: f32, s: f32) -> Vec<(f32, Line)> {
    let mut v = vec![];
    each_line_in(&a.view, &a.grid_in(), left, w, s, |x, l| v.push((x, l)));
    v
}

/// The blast exit: a 4/4 song with no changes draws exactly the lines it
/// drew before, at every grid, zoom, scroll and scale, in the same order.
#[test]
fn a_four_four_song_draws_the_same_lines() {
    let zooms = [Viewport::MIN_PX_PER_BAR, 3.0, 5.0, 7.9, 8.0, 12.0, 24.0, 47.0, 48.0, 60.0, 92.0, 100.0, 159.0, 160.0, 320.0, 640.0];
    for s in [1.0f32, 1.25, 1.5, 2.0] {
        for scroll in [0.0, 1234.5, 3839.9, 96000.0, 1_000_000.25] {
            for ppb in zooms {
                for snap in Snap::ALL {
                    for (triplet, adaptive) in [(false, false), (true, false), (false, true), (true, true)] {
                        let a = song(snap, triplet, adaptive, ppb, scroll);
                        for (left, w) in [(0.0, 1440.0 * s), (213.0, 900.5 * s)] {
                            assert_eq!(
                                lines(&a, left, w, s),
                                lines_before(&a.view, a.grid().ticks, left, w, s),
                                "scale {s}, scroll {scroll}, {ppb} px per bar, {snap:?}, triplet {triplet}, adaptive {adaptive}"
                            );
                        }
                    }
                }
            }
        }
    }
}

/// The bar lines' ticks (from x) in the exit map at `ppb`.
fn bar_ticks(a: &Arrangement, s: f32) -> Vec<f64> {
    lines(a, 0.0, 1440.0 * s, s).into_iter().filter(|(_, l)| *l == Line::Bar).map(|(x, _)| a.view.x_to_tick((x / s) as f64)).collect()
}

/// Spec §2.3: the grid's bar lines fall on the map's bars, and in 7/8 the
/// beat lines are eighths.
#[test]
fn the_lines_fall_on_the_maps_bars_and_beats() {
    let want = [0, 3840, 7680, 11520, 15360, 18240, 21120, 24000, 26880, 30240, 33600, 36960, 40800, 44640];
    for s in [1.0f32, 1.5] {
        let mut a = song(Snap::Eighth, false, false, 92.0, 0.0);
        a.meter = exit_map();
        let got = bar_ticks(&a, s);
        for (i, t) in want.iter().enumerate() {
            assert!((got[i] - *t as f64).abs() * a.view.px_per_tick * s as f64 <= 0.5 + 1e-3, "bar {} at {} ticks, drawn at {}", i + 1, t, got[i]);
        }
        // 7/8: lines every eighth, each a beat line; no Fine line inside.
        let in_78: Vec<_> = lines(&a, 0.0, 1440.0 * s, s)
            .into_iter()
            .map(|(x, l)| (a.view.x_to_tick((x / s) as f64), l))
            .filter(|(t, _)| *t > 26880.0 + 10.0 && *t < 36960.0 - 10.0)
            .collect();
        assert_eq!(in_78.len(), 3 * 7 - 1, "20 lines inside three 7/8 bars (two of them bar lines): {in_78:?}");
        assert!(in_78.iter().all(|(_, l)| *l != Line::Fine), "{in_78:?}");
        // A Bar grid: bar lines only.
        a.snap = Snap::Bar;
        assert!(lines(&a, 0.0, 1440.0 * s, s).iter().all(|(_, l)| *l == Line::Bar));
    }
}

/// The exit check: 4/4 → 3/4 (bar 5) → 7/8 (bar 9) → 4/4 (bar 12), the
/// ruler numbers bars 1-14 at the right x (±0.5 px).
#[test]
fn the_ruler_numbers_the_maps_bars_at_the_right_x() {
    let want = [0, 3840, 7680, 11520, 15360, 18240, 21120, 24000, 26880, 30240, 33600, 36960, 40800, 44640];
    let meter = exit_map();
    for s in [1.0f32, 1.5, 2.0] {
        for (ppb, scroll) in [(92.0, 0.0), (100.0, 0.0), (160.0, 960.0)] {
            let view = Viewport { px_per_tick: ppb / TICKS_PER_BAR as f64, scroll_ticks: scroll };
            let mut seen = vec![];
            crate::views::ruler::each_bar(&view, &meter, 0.0, 2560.0 * s, s, |x, b, labelled| {
                assert!(labelled, "at {ppb} px per bar every bar is labelled");
                seen.push((b.number, x));
            });
            for (i, t) in want.iter().enumerate() {
                let n = i as i64 + 1;
                let x = seen.iter().find(|(m, _)| *m == n).map(|(_, x)| *x).unwrap_or_else(|| panic!("bar {n} not drawn: {seen:?}"));
                let exact = ((*t as f64 - scroll) * view.px_per_tick) as f32 * s;
                if *t as f64 >= scroll {
                    assert!((x - exact).abs() <= 0.5, "scale {s}, {ppb} px: bar {n} at {x}, exactly {exact}");
                }
            }
        }
    }
}

/// The ruler of a 4/4 song: every bar line and label where it was (bars
/// every 3840 ticks; labels every `label_step`).
#[test]
fn a_four_four_ruler_draws_the_same_bars() {
    let meter = MeterMap::default();
    for s in [1.0f32, 1.25, 1.5, 2.0] {
        for scroll in [0.0, 1234.5, 3839.9, 96000.0] {
            for ppb in [Viewport::MIN_PX_PER_BAR, 3.0, 5.0, 8.0, 12.0, 24.0, 44.0, 47.0, 92.0, 640.0] {
                let view = Viewport { px_per_tick: ppb / TICKS_PER_BAR as f64, scroll_ticks: scroll };
                let w = 1440.0 * s;
                let mut got = vec![];
                crate::views::ruler::each_bar(&view, &meter, 7.0, w, s, |x, b, major| got.push((x, b.number, major)));
                // The ruler's code before the meter map.
                let mut want = vec![];
                let step = crate::views::ruler::label_step(ppb);
                let first_bar = (view.scroll_ticks / TICKS_PER_BAR as f64).floor() as i64;
                let visible = (w as f64 / s as f64 / ppb).ceil() as i64 + 2;
                let thin = super::bar_step(ppb) as i64;
                for bar in first_bar.max(0)..first_bar + visible {
                    if bar % thin != 0 {
                        continue;
                    }
                    let x = (7.0 + view.tick_to_x((bar as u32 * TICKS_PER_BAR) as f64) as f32 * s).round();
                    want.push((x, bar + 1, (bar as u32).is_multiple_of(step)));
                }
                assert_eq!(got, want, "scale {s}, scroll {scroll}, {ppb} px per bar");
            }
        }
    }
}

/// The Overview's "N BARS" and extent: the map's bars (a 4/4 song as before).
#[test]
fn the_overview_counts_the_maps_bars() {
    let four = MeterMap::default();
    for end in [0u32, 1, 3839, 3840, 3841, 15359, 15360, 15361, 100_000, 3_840_000] {
        let bars = end.max(4 * TICKS_PER_BAR).div_ceil(TICKS_PER_BAR);
        assert_eq!(super::super::overview::bars_to(&four, end), (bars, bars * TICKS_PER_BAR), "end {end}");
    }
    let m = exit_map();
    assert_eq!(super::super::overview::bars_to(&m, 40000), (12, 40800), "in bar 12 (4/4 from 36960)");
    assert_eq!(super::super::overview::bars_to(&m, 26880), (8, 26880), "four 3/4 bars after four 4/4 bars");
    assert_eq!(super::super::overview::bars_to(&m, 26881), (9, 30240), "into the first 7/8 bar");
}

/// The piano roll's ruler (P14) numbers the song's bars from the same map.
#[test]
fn the_piano_rulers_bars_are_the_maps() {
    use crate::views::piano_roll::{ruler_bars, ruler_bars_in};
    let four = MeterMap::default();
    for (start, t0, t1) in [(720u32, 0.0, 4.0 * 3840.0), (4 * 3840, 0.0, 2.0 * 3840.0), (720, 5000.0, 7000.0), (0, 0.0, 0.0), (3840, 0.5, 3839.5)] {
        assert_eq!(ruler_bars_in(&four, start, t0, t1), ruler_bars(start, t0, t1));
    }
    // A clip from 15360 + 1000 (in 3/4 bar 5) over 5000 ticks: bars 6 and 7.
    let m = exit_map();
    assert_eq!(ruler_bars_in(&m, 16360, 0.0, 5000.0), vec![(18240.0 - 16360.0, 6), (21120.0 - 16360.0, 7)]);
    // Across the 7/8 change.
    assert_eq!(ruler_bars_in(&m, 24000, 0.0, 6720.0), vec![(0.0, 8), (2880.0, 9), (6240.0, 10)]);
}

/// "One bar" is the bar in force (spec §2.3): a double-click makes a clip
/// one bar of the meter there; the ruler's context press selects that bar;
/// with the grid following the zoom a new clip starts on the map's bar line.
#[test]
fn one_bar_is_the_bar_in_force() {
    use crate::views::arrangement::{new_clip_len, new_clip_start};
    let mut a = song(Snap::Bar, false, true, 92.0, 0.0);
    assert_eq!(new_clip_len(&a, 0), TICKS_PER_BAR, "4/4 as before");
    a.meter = exit_map();
    assert_eq!(new_clip_len(&a, 18240), 2880);
    assert_eq!(new_clip_len(&a, 30240), 3360);
    let x = a.view.tick_to_x(30240.0 + 2000.0) as f32;
    assert_eq!(new_clip_start(&a, x), 30240, "adaptive: the 7/8 bar's line");
    a.grid_opts.adaptive = false;
    assert_eq!(new_clip_start(&a, x), 30240, "Bar grid: the 7/8 bar's line");
    // Before d-2026-12-10-60 the bypass key put it at the pointer (32240);
    // now no key or grid moves it off the bar's line, so there is no key case.
}

/// Review G7: what is drawn is what snaps. Over the exit map at every fixed
/// grid (zoomed in so no line is thinned out), each drawn line is a fixed
/// point of `Grid::round`, and `round` of any tick is a drawn line.
#[test]
fn the_lines_drawn_are_the_snap_points() {
    let ppb = 640.0;
    for snap in Snap::ALL {
        for triplet in [false, true] {
            let mut drawn = vec![];
            let mut a = song(snap, triplet, false, ppb, 0.0);
            a.meter = exit_map();
            let w = 1440.0f32;
            let span = a.view.x_to_tick(w as f64) - 1000.0;
            let mut scroll = 0.0;
            while scroll < 48000.0 {
                a.view.scroll_ticks = scroll;
                let mut xs = vec![];
                each_line_in(&a.view, &a.grid_in(), 0.0, w, 1.0, |x, l| xs.push((x, l)));
                drawn.extend(xs.into_iter().filter(|(x, _)| *x >= 0.0 && *x < w).map(|(x, l)| (a.view.x_to_tick(x as f64), l)));
                scroll += span;
            }
            let g = a.grid_in();
            let px = |t: f64| t * a.view.px_per_tick;
            // Ticks of lines, from whole px: within a px of the exact line.
            // A triplet bar's bar lines are drawn but aren't on its grid (as
            // in 4/4 since the grid was built).
            for &(t, l) in &drawn {
                if snap == Snap::Bar && triplet && l == Line::Bar {
                    continue;
                }
                let r = g.round(t.round() as i64) as f64;
                assert!(px((r - t).abs()) <= 1.0, "{snap:?} triplet {triplet}: line at {t} snaps to {r}");
            }
            for t in (0..47000).step_by(37) {
                let r = g.round(t) as f64;
                assert!(drawn.iter().any(|(d, _)| px((d - r).abs()) <= 1.0), "{snap:?} triplet {triplet}: {t} snaps to {r}, not drawn");
            }
        }
    }
}

/// Review G5: a short bar too narrow for its number isn't labelled, so the
/// next bar's number doesn't land on it.
#[test]
fn a_narrow_short_bar_has_no_number() {
    use crate::state::meter::{Change, Sig};
    // 4/4, then 3/4 one eighth into bar 3: bar 3 is an eighth long.
    let m = MeterMap::new(Sig::FOUR_FOUR, vec![Change { tick: 7680 + 480, sig: Sig::new(3, 4).unwrap() }]);
    let view = Viewport { px_per_tick: 92.0 / TICKS_PER_BAR as f64, scroll_ticks: 0.0 };
    let mut seen = vec![];
    crate::views::ruler::each_bar(&view, &m, 0.0, 1440.0, 1.0, |_, b, labelled| seen.push((b.number, b.len, labelled)));
    assert_eq!(seen[2], (3, 480, false), "bar 3: one eighth, 11.5 px, no number");
    assert!(seen[3].2, "bar 4 keeps its number");
}
