//! MT2: the grid in a song's meter ([`Grid`]): what positions snap to.

use crate::state::meter::{Change, MeterMap, Sig};
use crate::state::{Arrangement, Snap, Viewport};

/// The batch 5 exit map: 4/4, 3/4 from bar 5, 7/8 from bar 9, 4/4 from bar 12.
pub(crate) fn exit_map() -> MeterMap {
    let sig = |n, d| Sig::new(n, d).unwrap();
    MeterMap::new(
        Sig::FOUR_FOUR,
        vec![
            Change { tick: 15360, sig: sig(3, 4) },
            Change { tick: 26880, sig: sig(7, 8) },
            Change { tick: 36960, sig: Sig::FOUR_FOUR },
        ],
    )
}

fn song(snap: Snap, triplet: bool, adaptive: bool, ppb: f64) -> Arrangement {
    let mut a = Arrangement::new_project();
    a.snap = snap;
    a.grid_opts.triplet = triplet;
    a.grid_opts.adaptive = adaptive;
    a.view.px_per_tick = ppb / 3840.0;
    a
}

/// Every grid, straight and triplet, fixed and adaptive: a 4/4 song with no
/// changes snaps exactly as before the meter map (`Step::round`, `floor`),
/// ties included, before the song's start too.
#[test]
fn a_four_four_song_snaps_as_it_always_has() {
    let ticks: Vec<i64> = (-20_000..80_000).step_by(97).chain([-1920, 1920, 1280, 2560, 3840, 0, 120, 60, 7680 + 1280]).collect();
    for snap in Snap::ALL {
        for (triplet, adaptive) in [(false, false), (true, false), (false, true), (true, true)] {
            for ppb in [Viewport::MIN_PX_PER_BAR, 24.0, 92.0, 640.0] {
                let mut a = song(snap, triplet, adaptive, ppb);
                for on in [true, false] {
                    a.grid_opts.snap = on;
                    let (step, grid) = (a.grid(), a.grid_in());
                    for &t in &ticks {
                        assert_eq!(grid.round(t), step.round(t), "{snap:?} triplet {triplet} adaptive {adaptive} {ppb} px, t {t}");
                        assert_eq!(grid.floor(t), step.floor(t), "{snap:?} triplet {triplet} adaptive {adaptive} {ppb} px, t {t}");
                    }
                }
            }
        }
    }
}

/// Spec §2.3 exit: Snap to Bar lands on the 2880-tick (3/4) and 3360-tick
/// (7/8) bars.
#[test]
fn snap_to_bar_lands_on_the_maps_bar_lines() {
    let mut a = song(Snap::Bar, false, false, 92.0);
    a.meter = exit_map();
    let g = a.grid_in();
    assert_eq!(g.round(15360 + 2880 + 1000), 15360 + 2880, "3/4 bar 6");
    assert_eq!(g.round(15360 + 2880 + 1500), 15360 + 2 * 2880, "3/4 bar 7 (past half a 3/4 bar)");
    assert_eq!(g.round(26880 + 3360 + 1700), 26880 + 2 * 3360, "7/8 bar 11");
    assert_eq!(g.round(26880 + 3360 + 1600), 26880 + 3360, "7/8 bar 10");
    assert_eq!(g.floor(36960 - 1), 26880 + 2 * 3360, "7/8 bar 11's start");
    assert_eq!(a.snap_x(a.view.tick_to_x(18240.0 + 700.0) as f32, false), 18240);
}

/// A note value counts from the change before it, so each change's first
/// bar starts on a line, and a line is never past the next change.
#[test]
fn a_note_grid_counts_from_each_change() {
    let mut a = song(Snap::Quarter, false, false, 92.0);
    a.meter = exit_map();
    let g = a.grid_in();
    // 7/8 from 26880: quarters at 26880 + 960 k; bar 10 starts at 30240 (an
    // eighth), the quarter after it at 30720.
    assert_eq!(g.round(30300), 30720, "the nearer of 29760 and 30720");
    assert_eq!(g.floor(30300), 29760);
    // The 7/8 span ends at 36960, 3 eighths past 33600's quarter (36480):
    // the line after 36480 is the change itself, not 37440.
    assert_eq!(g.round(36900), 36960);
    assert_eq!(g.round(36600), 36480);
    // From the change on, 4/4 quarters count from 36960.
    assert_eq!(g.round(36960 + 960 + 400), 36960 + 960);
    assert_eq!(g.floor(36960 + 959), 36960);
    // Eighths in 7/8 are on every bar line.
    a.snap = Snap::Eighth;
    let g = a.grid_in();
    for bar in [26880, 30240, 33600] {
        assert_eq!(g.round(bar + 100), bar);
        assert_eq!(g.round(bar - 100), bar);
    }
}

/// A triplet bar is two thirds of the bar where it is: 1920 in 3/4, 2240 in
/// 7/8, counted from each change (follow-up M5 of the MT1 review).
#[test]
fn a_triplet_bar_is_two_thirds_of_the_bar_in_force() {
    let mut a = song(Snap::Bar, true, false, 92.0);
    a.meter = exit_map();
    let g = a.grid_in();
    assert_eq!(g.round(15360 + 1900), 15360 + 1920, "3/4");
    assert_eq!(g.round(15360 + 2 * 2880 + 10), 15360 + 3 * 1920, "every second 3/4 bar line is a line");
    assert_eq!(g.round(26880 + 2200), 26880 + 2240, "7/8");
    assert_eq!(g.round(2560 + 100), 2560, "4/4 before the change: 2560 as before");
}

/// The bypass key: the same grid in the meter, snapping suspended.
#[test]
fn the_key_suspends_the_meter_grid_too() {
    let mut a = song(Snap::Bar, false, false, 92.0);
    a.meter = exit_map();
    assert_eq!(a.grid_held(true).round(18240 + 700), 18240 + 700);
    assert_eq!(a.grid_held(false).round(18240 + 700), 18240);
}

/// A clip dragged with no edge near snaps its first edge to the map's bars.
#[test]
fn a_clip_drag_snaps_to_the_maps_bars() {
    let mut a = song(Snap::Bar, false, false, 92.0);
    a.meter = exit_map();
    assert_eq!(a.snap_shift(&[18240 + 700], &[], false), -700);
    assert_eq!(a.snap_shift(&[26880 + 3360 + 2000], &[], false), 3360 - 2000);
}
