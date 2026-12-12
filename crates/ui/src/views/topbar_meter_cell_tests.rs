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
fn the_meter_cell_is_48_px_after_bpm_and_the_cells_stay_centred() {
    assert_eq!(CELL_W[METER_CELL], 48.0);
    assert_eq!(METER_CELL, BPM_CELL + 1);
    let l = DisplayWell::cell_lefts();
    assert_eq!(l[METER_CELL], l[BPM_CELL] + CELL_W[BPM_CELL] + 1.0 + 2.0 * DIVIDER_MARGIN, "one divider between BPM and METER");
    assert_eq!(l[0], 17.0, "the group sits 17 px in from each side of the 624 px display");
    assert_eq!(DISPLAY_W - (l[METER_CELL] + CELL_W[METER_CELL]), 17.0);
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
