//! MT3 (batch 5 spec §2.4): POSITION, START and LENGTH read the meter map.
//! Bars count on through changes; a change mid-bar leaves a short bar that
//! keeps its own number; 4/4 reads as it always did.

use super::{length_text, position_text};
use crate::state::meter::{Change, MeterMap, Sig};
use crate::state::{PPQ, TICKS_PER_BAR};

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

/// The spec's exit map: 4/4 → 3/4 (bar 5) → 7/8 (bar 9) → 4/4 (bar 12).
fn exit_map() -> MeterMap {
    MeterMap::new(sig(4, 4), vec![Change { tick: 15_360, sig: sig(3, 4) }, Change { tick: 26_880, sig: sig(7, 8) }, Change { tick: 36_960, sig: sig(4, 4) }])
}

/// 4/4 with a 3/4 change at 4.3.1: bar 4 is two beats, bar 5 starts at the change.
fn mid_bar_map() -> MeterMap {
    MeterMap::new(sig(4, 4), vec![Change { tick: 13_440, sig: sig(3, 4) }])
}

/// The texts before the meter map, for the 4/4 comparison.
fn old_position(t: u32) -> String {
    format!("{}.{}.{}", t / TICKS_PER_BAR + 1, (t % TICKS_PER_BAR) / PPQ + 1, (t % PPQ) / (PPQ / 4) + 1)
}
fn old_length(t: u32) -> String {
    format!("{}.{}.{}", t / TICKS_PER_BAR, (t % TICKS_PER_BAR) / PPQ, (t % PPQ) / (PPQ / 4))
}

#[test]
fn four_four_reads_as_before() {
    let m = MeterMap::default();
    for t in (0..40 * TICKS_PER_BAR).step_by(37) {
        assert_eq!(position_text(&m, t as f64), old_position(t), "position at {t}");
    }
    for start in [0, 1, 240, 960, 2000, 3839, 3840, 50_000] {
        for len in (0..20 * TICKS_PER_BAR).step_by(113) {
            assert_eq!(length_text(&m, start, start + len), old_length(len), "length {len} from {start}");
        }
    }
    // A whole song's length from inside a bar stays exact (and cheap).
    let end = crate::state::MAX_SONG_TICKS;
    assert_eq!(length_text(&m, 100, end), old_length(end - 100));
    assert_eq!(position_text(&m, -50.0), "1.1.1", "before the start reads the start");
}

#[test]
fn position_counts_on_through_changes() {
    let m = exit_map();
    let cases = [
        (0, "1.1.1"),
        (15_359, "4.4.4"),
        (15_360, "5.1.1"),
        (15_360 + 960 + 480, "5.2.3"),
        (15_360 + 2880 - 1, "5.3.4"),
        (15_360 + 2880, "6.1.1"),
        (26_880 - 1, "8.3.4"),
        (26_880, "9.1.1"),
        // 7/8: eighth-note beats, two sixteenths each.
        (26_880 + 480 + 240, "9.2.2"),
        (26_880 + 3360 - 1, "9.7.2"),
        (26_880 + 3360, "10.1.1"),
        (36_960 - 1, "11.7.2"),
        (36_960, "12.1.1"),
        (36_960 + 3840 + 960, "13.2.1"),
    ];
    for (t, want) in cases {
        assert_eq!(position_text(&m, t as f64), want, "at tick {t}");
    }
}

#[test]
fn position_in_halves_and_sixteenths() {
    // /2: the beat is a half note, its third field runs 1-8.
    let m = MeterMap::new(sig(3, 2), vec![]);
    assert_eq!(position_text(&m, 1920.0 + 720.0), "1.2.4");
    assert_eq!(position_text(&m, 1920.0 * 2.0 - 1.0), "1.2.8");
    assert_eq!(position_text(&m, 5760.0), "2.1.1");
    // /16: the beat is a sixteenth, the third field is always 1.
    let m = MeterMap::new(sig(5, 16), vec![]);
    assert_eq!(position_text(&m, 240.0 + 120.0), "1.2.1");
    assert_eq!(position_text(&m, 1199.0), "1.5.1");
    assert_eq!(position_text(&m, 1200.0), "2.1.1");
}

#[test]
fn a_mid_bar_change_leaves_a_short_bar_with_its_own_number() {
    let m = mid_bar_map();
    assert_eq!(position_text(&m, 11_520.0), "4.1.1");
    assert_eq!(position_text(&m, 13_439.0), "4.2.4", "bar 4 ends after two beats");
    assert_eq!(position_text(&m, 13_440.0), "5.1.1", "bar 5 starts at the change");
    assert_eq!(position_text(&m, 13_440.0 + 2880.0), "6.1.1");
}

#[test]
fn start_and_length_count_from_the_start() {
    let m = exit_map();
    // START is the position text of the selection's start.
    assert_eq!(position_text(&m, 15_360.0), "5.1.1");
    let cases = [
        // The spec's example: a 2-bar selection from bar 5 in 3/4.
        (15_360, 15_360 + 2 * 2880, "2.0.0"),
        // Bar 3 to bar 7, across the 4/4 → 3/4 change.
        (7680, 15_360 + 2 * 2880, "4.0.0"),
        // Bar 8 to one beat into bar 10, across 3/4 → 7/8.
        (15_360 + 3 * 2880, 26_880 + 3360 + 480, "2.1.0"),
        // Inside one 7/8 bar: eighths and sixteenths.
        (26_880, 26_880 + 3 * 480 + 240, "0.3.1"),
        // From inside a 3/4 bar: a bar is 2880 ticks there.
        (15_360 + 960, 15_360 + 960 + 2880 + 960, "1.1.0"),
        (0, 0, "0.0.0"),
    ];
    for (a, b, want) in cases {
        assert_eq!(length_text(&m, a, b), want, "{a}..{b}");
    }
}

#[test]
fn length_over_a_short_bar() {
    let m = mid_bar_map();
    assert_eq!(length_text(&m, 11_520, 13_440), "1.0.0", "the short bar is one bar");
    assert_eq!(length_text(&m, 11_520, 13_440 + 2880), "2.0.0");
    assert_eq!(length_text(&m, 11_520, 11_520 + 960), "0.1.0");
    // From inside bar 4 (4/4) past the change (owner, d-2026-12-10-49, which
    // replaces MT3's reading "bars of the 4/4 in force there"): whole bars as
    // the ruler shows them, leftover beats in the bar they're in. One 4/4 beat
    // and two 3/4 beats fill the 3/4 bar they end in.
    assert_eq!(length_text(&m, 11_520 + 960, 13_440 + 1920), "1.0.0");
    assert_eq!(length_text(&m, 11_520 + 960, 13_440 + 2880), "1.1.0", "bar 5, and bar 4's last beat");
    assert_eq!(length_text(&m, 11_520 + 960, 13_440 + 2880 + 1200), "1.2.1", "then the 3/4 bar's beats");
}
