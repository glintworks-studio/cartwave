//! MT16 (owner, d-2026-12-10-49): short bars. A double-click in a short bar
//! makes a clip exactly that bar long; LENGTH reads one short bar as 1.0.0
//! and its hover names the bar's own meter ("1 bar (7/8)"); a selection
//! across a change counts whole bars as the ruler shows them, and leftover
//! beats at the length of the bar they're in. 4/4 is unchanged.

use super::{length_help, length_text};
use crate::help_words::DISPLAY_LENGTH;
use crate::state::meter::{Change, MeterMap, Sig};
use crate::state::{Arrangement, Snap, TICKS_PER_BAR};
use crate::views::arrangement::{new_clip_len, new_clip_start};

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

/// 4/4 with a 3/4 change seven eighths into bar 4: bar 4 is 3360 ticks, a
/// 7/8 bar's length, and bar 5 starts at the change.
const BAR4: u32 = 3 * TICKS_PER_BAR;
const CHANGE: u32 = BAR4 + 3360;
fn seven_eighths_map() -> MeterMap {
    MeterMap::new(sig(4, 4), vec![Change { tick: CHANGE, sig: sig(3, 4) }])
}

/// The spec's exit map: 4/4 → 3/4 (bar 5) → 7/8 (bar 9) → 4/4 (bar 12).
fn exit_map() -> MeterMap {
    MeterMap::new(sig(4, 4), vec![Change { tick: 15_360, sig: sig(3, 4) }, Change { tick: 26_880, sig: sig(7, 8) }, Change { tick: 36_960, sig: sig(4, 4) }])
}

#[test]
fn a_double_click_in_a_short_bar_makes_that_bar() {
    let mut a = Arrangement::new_project();
    a.meter = seven_eighths_map();
    let x = a.view.tick_to_x((BAR4 + 2000) as f64) as f32;
    // The bar clicked in, line to line, whatever the grid (d-2026-12-10-60).
    for (adaptive, snap) in [(true, Snap::Bar), (false, Snap::Bar), (false, Snap::Eighth), (false, Snap::ThirtySecond)] {
        a.grid_opts.adaptive = adaptive;
        a.snap = snap;
        let start = new_clip_start(&a, x);
        assert_eq!((start, start + new_clip_len(&a, start)), (BAR4, CHANGE), "adaptive {adaptive}, {snap:?}");
    }
    // The bar after the change is a whole 3/4 bar.
    let x = a.view.tick_to_x((CHANGE + 100) as f64) as f32;
    let start = new_clip_start(&a, x);
    assert_eq!((start, new_clip_len(&a, start)), (CHANGE, 2880));
}

/// What changed for 4/4 (d-2026-12-10-60): a double-click with a fixed grid
/// used to start the clip on that grid's line at or before the pointer, and
/// with the bypass key at the pointer, so the clip could straddle a bar line.
/// Now it is the bar clicked in, line to line, in every case. With the grid
/// following the zoom (the default) nothing changed: it was the bar already.
#[test]
fn a_double_click_in_four_four_makes_the_whole_bar() {
    let mut a = Arrangement::new_project();
    for (adaptive, snap) in [(true, Snap::Bar), (false, Snap::Bar), (false, Snap::Half), (false, Snap::Eighth), (false, Snap::ThirtySecond)] {
        a.grid_opts.adaptive = adaptive;
        a.snap = snap;
        for t in [0, 1, 240, 1000, 3839, 3840, 2 * TICKS_PER_BAR + 2999] {
            let x = a.view.tick_to_x(t as f64) as f32;
            let start = new_clip_start(&a, x);
            let bar = t / TICKS_PER_BAR * TICKS_PER_BAR;
            // The pointer's x round-trips to within a tick of `t`.
            assert!(start == bar || (t % TICKS_PER_BAR == 0 && start + TICKS_PER_BAR == bar), "start {start} for {t}, {snap:?}");
            assert_eq!(new_clip_len(&a, start), TICKS_PER_BAR, "from {t}, {snap:?}");
        }
    }
}

#[test]
fn one_short_bar_reads_one_bar_and_names_its_meter() {
    let m = seven_eighths_map();
    assert_eq!(length_text(&m, BAR4, CHANGE), "1.0.0");
    let help = length_help(&m, Some((BAR4, CHANGE)));
    assert!(help.contains("1 bar (7/8)"), "{help}");
    // A short bar cut after two beats of 4/4 is a 2/4 bar.
    let m = MeterMap::new(sig(4, 4), vec![Change { tick: 13_440, sig: sig(3, 4) }]);
    assert!(length_help(&m, Some((11_520, 13_440))).contains("1 bar (2/4)"));
}

#[test]
fn a_four_four_bar_and_a_three_four_bar_are_two_bars() {
    let m = exit_map();
    // Bar 4 (4/4) and bar 5 (3/4): 2.0.0, not 1.3.0.
    assert_eq!(length_text(&m, 11_520, 18_240), "2.0.0");
    let help = length_help(&m, Some((11_520, 18_240)));
    assert!(help.contains("1 bar (4/4) + 1 bar (3/4)"), "{help}");
    // Bars 7-10 across 3/4 → 7/8, plus a beat of bar 11 (an eighth there).
    assert_eq!(length_text(&m, 21_120, 26_880 + 2 * 3360 + 480), "4.1.0");
}

#[test]
fn leftover_beats_count_in_the_bar_they_are_in() {
    let m = exit_map();
    // From beat 3 of bar 4 (4/4) to beat 3 of bar 6 (3/4): bar 5 is the one
    // whole bar; two 4/4 beats and two 3/4 beats are left over, and across a
    // change they just add up, never into a bar (d-2026-12-10-60): 1.4.0.
    assert_eq!(length_text(&m, 11_520 + 1920, 18_240 + 1920), "1.4.0");
    // The owner's example: two 4/4 beats and one 3/4 beat read 0.3.0.
    assert_eq!(length_text(&m, 11_520 + 1920, 15_360 + 960), "0.3.0");
    assert_eq!(length_text(&m, 11_520 + 2880, 15_360 + 960), "0.2.0");
    // Sixteenths add up too, and carry into a beat of the end's signature.
    assert_eq!(length_text(&m, 15_360 - 480, 15_360 + 240), "0.0.3");
    assert_eq!(length_text(&m, 15_360 - 720, 15_360 + 240), "0.1.0");
    // Ending on a bar line: the leftover is the first bar's, in its beats.
    assert_eq!(length_text(&m, 11_520 + 1920, 18_240), "1.2.0");
    // In one meter the leftover still makes a bar when it fills one (3/4):
    // a beat of bar 5, bars 6-7, two beats of bar 8.
    assert_eq!(length_text(&m, 15_360 + 1920, 24_000 + 1920), "3.0.0");
    assert_eq!(length_text(&m, 15_360 + 1920, 24_000 + 2400), "3.0.2");
    // Leftover eighths in 7/8: bar 9's last three eighths, bar 10, two eighths of bar 11.
    assert_eq!(length_text(&m, 26_880 + 4 * 480, 26_880 + 2 * 3360 + 2 * 480), "1.5.0");
}

/// Across 6/8 and 4/4 (d-2026-12-10-60): whole bars as the ruler shows them;
/// leftover eighths of 6/8 and quarters of 4/4 add up as beats.
#[test]
fn across_six_eight_and_four_four() {
    // 6/8 (2880-tick bars, eighth beats), 4/4 from bar 3 (tick 5760).
    let m = MeterMap::new(sig(6, 8), vec![Change { tick: 5760, sig: sig(4, 4) }]);
    assert_eq!(length_text(&m, 0, 5760 + TICKS_PER_BAR), "3.0.0", "two 6/8 bars and a 4/4 bar");
    assert_eq!(length_text(&m, 2880, 5760 + TICKS_PER_BAR), "2.0.0");
    // Two eighths of bar 2, bar 3, one quarter of bar 4.
    assert_eq!(length_text(&m, 2880 + 1920, 5760 + TICKS_PER_BAR + 960), "1.3.0");
    // Five eighths before the change and three quarters after: 0.8.0, no bar.
    assert_eq!(length_text(&m, 2880 + 480, 5760 + 2880), "0.8.0");
    // A sixteenth each side: two sixteenths of the 4/4 quarter.
    assert_eq!(length_text(&m, 5760 - 240, 5760 + 240), "0.0.2");
    // And the other way: 4/4, then 6/8 from bar 3 (tick 7680).
    let m = MeterMap::new(sig(4, 4), vec![Change { tick: 7680, sig: sig(6, 8) }]);
    assert_eq!(length_text(&m, 3840, 7680 + 2880), "2.0.0");
    assert_eq!(length_text(&m, 7680 - 960, 7680 + 960), "0.3.0", "a quarter and two eighths");
    assert_eq!(length_text(&m, 7680 - 1920, 7680 + 2880 + 480), "1.3.0", "two quarters, bar 3, an eighth");
}

/// Within one meter nothing changes (d-2026-12-10-60): LENGTH is the plain
/// division it always was, in 4/4 (from every 61st start over two bars, every
/// 97th length over nine), in 6/8 alone, and inside the 4/4 span that ends a
/// song with changes.
#[test]
fn one_meter_reads_exactly_as_before() {
    let old = |len: u32, bar: u32, beat: u32| format!("{}.{}.{}", len / bar, len % bar / beat, len % beat / 240);
    let four = MeterMap::default();
    let six = MeterMap::new(sig(6, 8), vec![]);
    let tail = exit_map(); // 4/4 again from 36960.
    for start in (0..2 * TICKS_PER_BAR).step_by(61) {
        for len in (0..9 * TICKS_PER_BAR).step_by(97) {
            assert_eq!(length_text(&four, start, start + len), old(len, 3840, 960), "4/4: {len} from {start}");
            assert_eq!(length_text(&six, start, start + len), old(len, 2880, 480), "6/8: {len} from {start}");
            assert_eq!(length_text(&tail, 36_960 + start, 36_960 + start + len), old(len, 3840, 960), "exit map's last 4/4: {len} from {start}");
        }
    }
}

#[test]
fn four_four_hover_is_unchanged() {
    let m = MeterMap::default();
    assert_eq!(length_help(&m, Some((0, 2 * TICKS_PER_BAR))), DISPLAY_LENGTH);
    assert_eq!(length_help(&m, None), DISPLAY_LENGTH);
    // No selection: the plain words, changes or not.
    assert_eq!(length_help(&exit_map(), None), DISPLAY_LENGTH);
}

/// The longest hover (four runs of many bars, then "…") fits the status bar
/// of the narrowest window, like every other line (WN-10, CB-16).
#[test]
fn the_longest_hover_fits_the_status_bar() {
    use crate::views::gfx::{self, Face};
    // Runs of 100 bars each in 15/16, 13/16, 11/16, 9/16, 7/16, cut short at the end.
    let lens = [15u32, 13, 11, 9, 7];
    let mut at = 0;
    let mut changes = vec![];
    for n in lens {
        changes.push(Change { tick: at, sig: sig(n as u8, 16) });
        at += 100 * n * 240;
    }
    changes.push(Change { tick: at + 100, sig: sig(4, 4) });
    let m = MeterMap::new(sig(15, 16), changes);
    let help = length_help(&m, Some((0, at + 100)));
    assert!(help.starts_with("LENGTH: 100 bars (15/16) + 100 bars (13/16)") && help.contains('\u{2026}'), "{help}");
    let room = crate::views::statusbar::help_room(crate::MIN_WINDOW_SIZE.0 as f32);
    let w = gfx::text_width(&gfx::font(Face::Medium, crate::views::statusbar::TEXT_PX), &help);
    assert!(w <= room, "{w:.0} > {room:.0}: {help}");
}
