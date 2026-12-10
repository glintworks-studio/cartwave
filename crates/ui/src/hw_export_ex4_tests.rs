//! EX4: the export card counts and lists a song too busy to finish a frame
//! (the export's own S-03 mark), in the fix list's too-busy words, once.
//! Made-up cycle counts: no corpus song comes near a whole frame.

use super::*;
use crate::checker::{CpuProfile, Song, FRAME_CYCLES};

fn report(cycles: Vec<u32>) -> checker::Report {
    let mut s = Song::new(checker::Target::Nes2A03);
    s.cpu = Some(CpuProfile { cycles_per_frame: cycles });
    checker::check(&s)
}

#[test]
fn a_frame_overflow_is_counted_and_listed_in_the_too_busy_words() {
    let r = report(vec![1_000, FRAME_CYCLES + 1_220]);
    let mut lines = Vec::new();
    assert_eq!(mark_lines(&r, None, &mut lines), 1);
    assert!(lines[0].starts_with("1 thing sounds different on the NES"), "{lines:?}");
    let want = format!("S-03: {} The engine needs 31000 cycles on its busiest frame; a frame has {FRAME_CYCLES}.", crate::fixes::TOO_BUSY);
    assert_eq!(lines[1], want);
    assert!(!r.strict_refuses(), "listed, never refused");
}

#[test]
fn the_cartridge_row_is_not_counted_twice_with_a_frame_overflow() {
    let r = report(vec![FRAME_CYCLES + 1]);
    let busy = checker::rom_over_budget(&[FRAME_CYCLES + 1], false);
    assert!(busy.is_some());
    let mut lines = Vec::new();
    assert_eq!(mark_lines(&r, busy, &mut lines), 1, "{lines:?}");
    assert_eq!(lines.iter().filter(|l| l.starts_with("S-03:")).count(), 1, "{lines:?}");
}

#[test]
fn no_mark_reads_ready() {
    let mut lines = Vec::new();
    assert_eq!(mark_lines(&report(vec![1_000]), None, &mut lines), 0);
    assert_eq!(lines, vec![READY.to_string()]);
}
