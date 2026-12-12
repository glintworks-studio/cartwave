//! MS2 (make-a-song frictions F2, F10, F12): the arrangement's grid can
//! follow the zoom (Settings ▸ Editing ▸ Adaptive, Ctrl+5), a new clip lands
//! on the bar then, a drag held at the view's edge scrolls the view, and the
//! piano roll's ruler reads the song's bar numbers.

use crate::file::{settings_from_str, Settings};
use crate::snap::ADAPTIVE;
use crate::state::{Arrangement, Snap, Viewport, PPQ, TICKS_PER_BAR};
use crate::views::arrangement::new_clip_start;
use crate::views::edge_scroll::{drag_ticks, scrolled, step_px, EDGE_BAND};
use crate::views::piano_roll::ruler_bars;

const BAR: u32 = TICKS_PER_BAR;

/// The arrangement with Settings ▸ Editing ▸ Arrangement grid: Adaptive.
fn at_zoom(px_per_bar: f64) -> Arrangement {
    let mut a = Arrangement::new_project();
    a.use_default_grid(ADAPTIVE);
    a.view.px_per_tick = px_per_bar / BAR as f64;
    a
}

/// F2, manual 6.10: the adaptive grid follows the zoom; its lines are
/// never closer than a person can hit, and at the zooms the song run used
/// (60 and 18 px a bar) it is no longer a 1/16 of 4 px and 1 px.
#[test]
fn the_adaptive_grid_follows_the_zoom() {
    assert!(at_zoom(92.0).grid_opts.adaptive);
    for (ppb, want) in [(18.0, BAR), (60.0, BAR / 2), (92.0, PPQ), (200.0, PPQ / 2), (640.0, PPQ / 8)] {
        let a = at_zoom(ppb);
        let g = a.grid();
        assert_eq!(g.ticks, want, "{ppb} px a bar");
        assert!(g.on);
        assert!(g.ticks as f64 * a.view.px_per_tick >= 16.0 || g.ticks == BAR, "{ppb} px a bar: lines {} px apart", g.ticks as f64 * a.view.px_per_tick);
    }
    assert_eq!(at_zoom(92.0).grid_label(), "Adaptive 1/4");
}

/// A size the person picks in Settings ▸ Editing stays at every zoom; an
/// older settings file's size reads the same as before.
#[test]
fn a_chosen_fixed_grid_stays_fixed() {
    for (label, want) in [("1/16", PPQ / 4), ("1/4", PPQ), ("Bar", TICKS_PER_BAR)] {
        for ppb in [18.0, 60.0, 92.0, 640.0] {
            let mut a = at_zoom(ppb);
            a.use_default_grid(label);
            assert!(!a.grid_opts.adaptive);
            assert_eq!(a.grid().ticks, want, "{label} at {ppb} px a bar");
        }
    }
    let mut a = at_zoom(92.0);
    a.use_default_grid("1/16");
    assert_eq!(a.grid_label(), "1/16");
    a.use_default_grid(ADAPTIVE);
    assert_eq!(a.grid_label(), "Adaptive 1/4");
}

/// MS2b: Adaptive is the default setting; the app opens with the grid
/// following the zoom.
#[test]
fn the_default_setting_is_adaptive() {
    assert_eq!(Settings::default().arrangement_grid, ADAPTIVE);
    let mut a = Arrangement::new_project();
    a.use_default_grid(&Settings::default().arrangement_grid);
    a.view.px_per_tick = 92.0 / BAR as f64;
    assert_eq!(a.grid_label(), "Adaptive 1/4");
}

/// R20-D9: a settings file written before the move that holds "1/16" (the
/// old default) becomes Adaptive, once; a 1/16 picked after the move stays,
/// through a save and a read; other sizes are kept.
#[test]
fn an_old_settings_1_16_moves_to_adaptive_once() {
    let old = settings_from_str(r#"{"arrangement_grid": "1/16", "piano_grid": "1/8"}"#).unwrap();
    assert_eq!(old.arrangement_grid, ADAPTIVE);
    assert!(old.grid_moved);
    assert_eq!(old.piano_grid, "1/8", "the rest is read as it was");
    for kept in ["1/4", "Bar"] {
        let s = settings_from_str(&format!(r#"{{"arrangement_grid": "{kept}"}}"#)).unwrap();
        assert_eq!(s.arrangement_grid, kept);
    }
    // The person picks 1/16 afterwards: it is saved with the move marked done.
    let mut picked = old;
    picked.arrangement_grid = "1/16".into();
    let text = serde_json::to_string_pretty(&picked).unwrap();
    let again = settings_from_str(&text).unwrap();
    assert_eq!(again.arrangement_grid, "1/16");
    assert_eq!(settings_from_str(&serde_json::to_string(&again).unwrap()).unwrap().arrangement_grid, "1/16");
    // A first start's settings (no file) are Adaptive; once saved, a 1/16
    // picked there stays too (the move is marked done).
    let first = Settings { grid_moved: true, ..Settings::default() };
    assert_eq!(first.arrangement_grid, ADAPTIVE);
    let picked = Settings { arrangement_grid: "1/16".into(), ..first };
    assert_eq!(settings_from_str(&serde_json::to_string(&picked).unwrap()).unwrap().arrangement_grid, "1/16");
}

/// F2: a double-click anywhere in a bar makes the clip on that bar's line
/// (the song run got 1.1.3 and 1.1.4); since d-2026-12-10-60 (owner) a fixed
/// grid and the bypass key do too: the whole bar clicked in, always.
#[test]
fn a_new_clip_lands_on_the_bar() {
    for ppb in [18.0, 60.0, 92.0, 200.0, 640.0] {
        let a = at_zoom(ppb);
        for tick in [0, 480, 720, BAR - 1, 2 * BAR + 300] {
            let x = a.view.tick_to_x(tick as f64) as f32;
            assert_eq!(new_clip_start(&a, x), tick / BAR * BAR, "{ppb} px a bar, click at {tick}");
        }
    }
    let mut a = at_zoom(92.0);
    a.snap = Snap::Eighth;
    a.grid_opts.adaptive = false;
    let x = a.view.tick_to_x(1000.0) as f32;
    // Before d-2026-12-10-60: 960 (the 1/8 line) and, with the bypass key, 1000.
    assert_eq!(new_clip_start(&a, x), 0, "a chosen 1/8 grid: still the bar's line");
}

/// F2: an edge dragged at 60 px a bar ends on the grid (half bars there),
/// never at a sixteenth past the bar.
#[test]
fn an_edge_drag_ends_on_the_zooms_grid() {
    let a = at_zoom(60.0);
    let g = a.grid();
    // The song run's drag stopped a hair past bar 9 (8 bars + a sixteenth).
    let end = 8 * BAR + PPQ / 4;
    assert_eq!(g.round(end as i64), 8 * BAR as i64);
}

/// F10: the view steps only inside the edge bands, the right one forward and
/// the left one back, faster deeper in, and never before the song's start.
#[test]
fn a_drag_at_the_edge_scrolls_the_view() {
    let w = 800.0;
    assert_eq!(step_px(w / 2.0, w), 0.0);
    assert_eq!(step_px(EDGE_BAND + 1.0, w), 0.0);
    assert_eq!(step_px(w - EDGE_BAND - 1.0, w), 0.0);
    let (near, deep, past) = (step_px(w - EDGE_BAND + 2.0, w), step_px(w - 2.0, w), step_px(w + 200.0, w));
    assert!(near > 0.0 && deep > near && past >= deep, "{near} {deep} {past}");
    assert!(step_px(2.0, w) < 0.0 && step_px(-100.0, w) < 0.0);
    let v = Viewport::default();
    assert!(scrolled(&v, w - 1.0, w) > 0.0);
    assert_eq!(scrolled(&v, 1.0, w), 0.0, "not before the song's start");
}

/// F10: what is dragged follows the pointer's place in time while the view
/// scrolls under a still pointer.
#[test]
fn the_dragged_clip_goes_along_with_the_scroll() {
    let mut v = Viewport::default();
    let at_press = v.scroll_ticks;
    assert_eq!(drag_ticks(&v, 0.0, at_press), 0.0);
    v.scroll_ticks += 2.0 * BAR as f64;
    assert_eq!(drag_ticks(&v, 0.0, at_press), 2.0 * BAR as f64);
    let dx = 46.0;
    assert!((drag_ticks(&v, dx, at_press) - (2.5 * BAR as f64)).abs() < 1e-6);
}

/// F12: the ruler of a clip off the bar reads the song's whole bar numbers
/// at the song's bar lines; a clip on the bar reads as before.
#[test]
fn the_piano_rulers_numbers_are_song_bars() {
    // A clip at 1.1.4 (tick 720), four bars long.
    let marks = ruler_bars(720, 0.0, 4.0 * BAR as f64);
    assert_eq!(marks, vec![(3120.0, 2), (6960.0, 3), (10800.0, 4), (14640.0, 5)]);
    // A clip on bar 5.
    let marks = ruler_bars(4 * BAR, 0.0, 2.0 * BAR as f64);
    assert_eq!(marks, vec![(0.0, 5), (3840.0, 6), (7680.0, 7)]);
    // Scrolled into the clip.
    assert_eq!(ruler_bars(720, 5000.0, 7000.0), vec![(6960.0, 3)]);
}
