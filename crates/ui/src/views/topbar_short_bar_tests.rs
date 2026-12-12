//! MT16 (owner, d-2026-12-10-49): short bars. A double-click in a short bar
//! makes a clip exactly that bar long; LENGTH reads one short bar as 1.0.0
//! and its hover names the bar's own meter ("1 bar (7/8)"); a selection
//! across a change counts whole bars as the ruler shows them, and leftover
//! beats at the length of the bar they're in. 4/4 is unchanged.

use super::{length_help, length_text};
use crate::help_words::DISPLAY_LENGTH;
use crate::state::meter::{Change, MeterMap, Sig};
use crate::state::{Arrangement, TICKS_PER_BAR};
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
    a.grid_opts.adaptive = true;
    // From the short bar's line (the adaptive grid puts it there): the bar.
    assert_eq!(new_clip_len(&a, BAR4), 3360);
    let x = a.view.tick_to_x((BAR4 + 2000) as f64) as f32;
    let start = new_clip_start(&a, x, false);
    assert_eq!((start, start + new_clip_len(&a, start)), (BAR4, CHANGE), "the bar clicked in, to the next bar line");
    // From inside it (a fixed grid, or no grid): it still ends on the next bar line.
    assert_eq!(new_clip_len(&a, BAR4 + 960), 3360 - 960);
    // Bars that aren't short are a whole bar, as before.
    assert_eq!(new_clip_len(&a, CHANGE), 2880);
    assert_eq!(new_clip_len(&a, 960), TICKS_PER_BAR);
}

#[test]
fn a_double_click_in_four_four_is_unchanged() {
    let a = Arrangement::new_project();
    for t in [0, 1, 240, 960, 3839, 3840, 50_000] {
        assert_eq!(new_clip_len(&a, t), TICKS_PER_BAR, "from {t}");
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
    // whole bar; two 4/4 beats and two 3/4 beats are left, and four beats fill
    // a 3/4 bar with one over: 2.1.0.
    assert_eq!(length_text(&m, 11_520 + 1920, 18_240 + 1920), "2.1.0");
    // Two 4/4 beats before the change and one 3/4 beat after: no whole bar
    // on the ruler, but three beats fill the 3/4 bar they end in.
    assert_eq!(length_text(&m, 11_520 + 1920, 15_360 + 960), "1.0.0");
    assert_eq!(length_text(&m, 11_520 + 2880, 15_360 + 960), "0.2.0");
    // Ending on a bar line: the leftover is the first bar's, in its beats.
    assert_eq!(length_text(&m, 11_520 + 1920, 18_240), "1.2.0");
    // Leftover eighths in 7/8: bar 9's last three eighths, bar 10, two eighths of bar 11.
    assert_eq!(length_text(&m, 26_880 + 4 * 480, 26_880 + 2 * 3360 + 2 * 480), "1.5.0");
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
