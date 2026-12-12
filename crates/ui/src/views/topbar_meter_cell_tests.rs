//! MT5 (batch 5 spec §2.4): the display's METER cell, 48 px after BPM. It
//! shows the signature in force at the playhead; a drag or the wheel on its
//! left number changes the beats in a bar, on its right number the beat's
//! note, and the edit changes the signature in force, never adds a change.

use super::*;
use crate::state::meter::Change;

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

#[test]
fn the_meter_cell_is_after_bpm_and_the_cells_stay_centered() {
    assert_eq!(METER_CELL, BPM_CELL + 1);
    let l = DisplayWell::cell_lefts();
    assert_eq!(l[METER_CELL], l[BPM_CELL] + CELL_W[BPM_CELL] + 1.0 + 2.0 * DIVIDER_MARGIN, "one divider between BPM and METER");
    assert_eq!(l[0], 12.0, "the group sits 12 px in from each side of the 624 px display");
    assert_eq!(DISPLAY_W - (l[METER_CELL] + CELL_W[METER_CELL]), 12.0);
}

/// The owner (d-2026-12-10-53): every value, BPM too, has the same room to
/// its dividers, measured on the longest value each cell is sized for.
#[test]
fn every_value_has_the_same_room_to_its_dividers() {
    let inter = gfx::font(Face::SemiBold, VALUE_PX);
    let mono = gfx::font(Face::MonoSemiBold, MONO_PX);
    let room: Vec<f32> = (1..CELL_W.len())
        .map(|k| {
            let f = if (2..=4).contains(&k) { &mono } else { &inter };
            let w = tabular_width(f, digit_cell(f), LONGEST[k - 1]);
            (CELL_W[k] + 2.0 * DIVIDER_MARGIN - w) * 0.5
        })
        .collect();
    let (lo, hi) = room.iter().fold((f32::MAX, f32::MIN), |(a, b), &r| (a.min(r), b.max(r)));
    assert!(hi - lo <= 1.0, "room to the dividers differs by more than 1 px: {room:?}");
    assert!(lo >= 9.0, "at least 9 px each side: {room:?}");
}

#[test]
fn the_widest_meter_fits_without_shrinking() {
    let inter = gfx::font(Face::SemiBold, VALUE_PX);
    let w = tabular_width(&inter, digit_cell(&inter), "99/16");
    assert!(w <= CELL_W[METER_CELL], "99/16 is {w} px in a {} px cell", CELL_W[METER_CELL]);
    // Tabular digits: every two-digit meter is as wide, so the bar never shifts.
    assert_eq!(tabular_width(&inter, digit_cell(&inter), "12/16"), w);
}

/// The hard ceiling (d-2026-12-10-53): the window's minimum width never
/// passes 1280 px; later keys must compact the bar, not widen it.
#[test]
fn the_minimum_width_stays_under_the_ceiling() {
    use crate::views::barfit;
    let min = (barfit::fixed_w(true) / 4.0).ceil() * 4.0;
    assert!(min <= barfit::MIN_W_CEILING, "the top bar needs {min} px: compact it, the ceiling is {}", barfit::MIN_W_CEILING);
    assert!(crate::MIN_WINDOW_SIZE.0 as f32 <= barfit::MIN_W_CEILING);
}

#[test]
fn hover_names_the_cell_under_the_pointer() {
    let l = DisplayWell::cell_lefts();
    let mid = |k: usize| l[k] + CELL_W[k] * 0.5;
    assert_eq!(DisplayWell::help_at(mid(METER_CELL)), METER_HELP);
    assert_eq!(DisplayWell::help_at(mid(BPM_CELL)), crate::help_words::BPM);
    assert_eq!(DisplayWell::editable_at(mid(METER_CELL)), Some(METER_CELL));
    assert_eq!(DisplayWell::editable_at(mid(BPM_CELL)), Some(BPM_CELL));
    assert_eq!(DisplayWell::editable_at(mid(4)), None, "LENGTH is read-only");
    assert_eq!(DisplayWell::meter_part(l[METER_CELL] + 4.0), MeterPart::Num);
    assert_eq!(DisplayWell::meter_part(l[METER_CELL] + CELL_W[METER_CELL] - 4.0), MeterPart::Den);
}

#[test]
fn steps_stay_inside_live_s_range() {
    assert_eq!(meter_step(sig(4, 4), MeterPart::Num, -1), sig(3, 4));
    assert_eq!(meter_step(sig(4, 4), MeterPart::Den, 1), sig(4, 8), "up: the next shorter note");
    assert_eq!(meter_step(sig(4, 4), MeterPart::Den, -1), sig(4, 2));
    assert_eq!(meter_step(sig(1, 4), MeterPart::Num, -5), sig(1, 4), "never under 1");
    assert_eq!(meter_step(sig(98, 4), MeterPart::Num, 5), sig(99, 4), "never over 99");
    assert_eq!(meter_step(sig(7, 16), MeterPart::Den, 3), sig(7, 16), "never past /16");
    assert_eq!(meter_step(sig(7, 1), MeterPart::Den, -3), sig(7, 1), "never under /1");
}

#[test]
fn a_press_is_a_click_until_the_slop_then_one_step_per_8_px() {
    let s0 = sig(4, 4);
    assert_eq!(meter_scrub(100.0, 102.0, s0, MeterPart::Num, false), None);
    assert_eq!(meter_scrub(100.0, 96.0, s0, MeterPart::Num, false), Some(s0), "past the slop, under a step");
    assert_eq!(meter_scrub(100.0, 84.0, s0, MeterPart::Num, false), Some(sig(6, 4)), "16 px up: +2");
    assert_eq!(meter_scrub(100.0, 108.0, s0, MeterPart::Num, false), Some(sig(3, 4)), "8 px down: -1");
    assert_eq!(meter_scrub(100.0, 92.0, s0, MeterPart::Den, false), Some(sig(4, 8)));
    assert_eq!(meter_scrub(100.0, 100.0, s0, MeterPart::Num, true), Some(s0), "back to the start after a drag");
}

#[test]
fn hover_words_say_the_signature_and_where_it_starts() {
    let mut m = MeterMap::default();
    assert!(meter_help(&m, 0.0).starts_with("METER: the time signature at the playhead (4/4, the song's)"), "{}", meter_help(&m, 0.0));
    m.insert(Change { tick: 4 * 3840, sig: sig(3, 4) });
    let at5 = m.bar_start(5) as f64;
    assert!(meter_help(&m, at5 + 100.0).contains("(3/4, from bar 5)"), "{}", meter_help(&m, at5 + 100.0));
    assert!(meter_help(&m, at5 - 1.0).contains("(4/4, the song's)"));
}
