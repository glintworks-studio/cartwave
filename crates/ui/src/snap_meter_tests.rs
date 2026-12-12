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

/// Review G1: a note value restarts at each bar line, so every bar line is
/// a snap point. 7/8 at 1/4: bar 10's line (30240, an eighth past a quarter
/// counted from the change) is where a drag lands, and the bar's last cell is
/// an eighth.
#[test]
fn a_note_grid_restarts_at_each_bar_line() {
    let mut a = song(Snap::Quarter, false, false, 92.0);
    a.meter = exit_map();
    let g = a.grid_in();
    assert_eq!(g.round(30240), 30240, "bar 10's line is a snap point");
    assert_eq!(g.round(30300), 30240);
    assert_eq!(g.round(30240 - 100), 30240);
    assert_eq!(g.floor(30300), 30240);
    // Bar 10: 30240, 31200, 32160, 33120, then the eighth to bar 11 at 33600.
    assert_eq!(g.round(33120 + 200), 33120);
    assert_eq!(g.round(33120 + 300), 33600);
    assert_eq!(g.floor(33599), 33120);
    // The 7/8 span ends at 36960: the line after 36480 is the change.
    assert_eq!(g.round(36900), 36960);
    assert_eq!(g.round(36600), 36480);
    // From the change on, 4/4 quarters count from 36960.
    assert_eq!(g.round(36960 + 960 + 400), 36960 + 960);
    assert_eq!(g.floor(36960 + 959), 36960);
    // 3/4 at 1/2: each bar's half line is on its beat 3 (bar 6 from 18240).
    a.snap = Snap::Half;
    let g = a.grid_in();
    assert_eq!(g.round(18240), 18240);
    assert_eq!(g.round(18240 + 1900), 18240 + 1920);
    assert_eq!(g.round(18240 + 2700), 21120, "the bar's last cell is a quarter");
    // A drag onto bar 10's line snaps there.
    a.snap = Snap::Quarter;
    assert_eq!(a.snap_shift(&[30240 + 150], &[], false), -150);
}

/// Every bar line of the exit map is a fixed point of `round` and `floor`
/// at every fixed grid size, straight and triplet.
#[test]
fn every_bar_line_is_a_snap_point_at_every_note_grid() {
    let m = exit_map();
    for snap in Snap::ALL {
        for triplet in [false, true] {
            let mut a = song(snap, triplet, false, 92.0);
            a.meter = m.clone();
            let g = a.grid_in();
            if snap == Snap::Bar && triplet {
                continue; // two thirds of a bar: every second bar line (below)
            }
            for b in m.bars(0, 50000) {
                assert_eq!(g.round(b.start), b.start, "{snap:?} triplet {triplet}: bar {}", b.number);
                assert_eq!(g.floor(b.start), b.start, "{snap:?} triplet {triplet}: bar {}", b.number);
            }
        }
    }
}

/// Review G4: a gesture's least length is the grid where it is: a bar grid
/// with the insert marker in 4/4 still takes a 7/8 bar in the 7/8 part.
#[test]
fn a_grid_step_is_the_bar_where_the_gesture_is() {
    let mut a = song(Snap::Bar, false, false, 92.0);
    a.meter = exit_map();
    let g = a.grid_in();
    assert_eq!(g.ticks_at(0), 3840);
    assert_eq!(g.ticks_at(18240), 2880);
    assert_eq!(g.ticks_at(30240), 3360);
    a.snap = Snap::Quarter;
    assert_eq!(a.grid_in().ticks_at(30240), 960, "a note value is the same everywhere");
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
