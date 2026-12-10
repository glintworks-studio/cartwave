//! EX2 (the owner's d-2026-12-10-8): the ROM too-busy row reads "Very busy at
//! its busiest moment: it may slow down on a real NES." It is counted in the
//! fix list and the banner, the export dialog's cartridge card counts it the
//! same way, and it never stops an export, even with More options set to
//! Don't export (RB1's finding 2: the card said "Ready" while the banner
//! counted it).
//!
//! `at04` (corpus): the cartridge needs 3,124 of 3,000 cycles on its busiest
//! frame (RB1), and three parts have no free voice.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ui::checker::adapter::check_project;
use ui::file::{self, Project};
use ui::fixes::{self, Kind, PROJECT};
use ui::hw_export::{self, Target};
use ui::nes_marks;
use ui::parts::Side;
use ui::rom_cpu;
use ui::views::export_dialog::{Choice, ExportDialog, Pick, Tone};

fn at04() -> Project {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/batch4a/suites/old/shell/at04.chipdaw");
    file::load(&path).unwrap()
}

/// The banner's count as the app makes it: the live check with the ROM's mark.
fn banner(p: &Project) -> (usize, Vec<fixes::Row>) {
    let c = rom_cpu::with(&check_project(&p.arrangement, p.target, p.master_db, false), rom_cpu::measure(p).as_ref());
    (nes_marks::of(&p.arrangement, &c, p.target, Side::Nes).rows, fixes::rows(&p.arrangement, &c))
}

/// The cartridge card's status, with "If something can't play" set to `strict`.
fn card(p: &Project, strict: bool) -> (hw_export::Check, ui::views::export_dialog::Status) {
    let mut d = ExportDialog::new(false);
    d.pick(Pick::Choice(Choice::Cartridge), None);
    d.pick(Pick::DontExport(strict), None);
    assert_eq!((d.target(), d.strict()), (Some(Target::Rom), strict));
    let c = hw_export::check(p, Target::Rom, strict);
    d.check = Some(c.clone());
    (c, d.status())
}

#[test]
fn the_row_reads_the_owners_words() {
    assert_eq!(fixes::TOO_BUSY, "Very busy at its busiest moment: it may slow down on a real NES.");
    let (_, rows) = banner(&at04());
    let r = rows.iter().find(|r| r.key == (PROJECT, Kind::TooBusy)).expect("at04's too-busy row");
    assert_eq!(r.says, fixes::TOO_BUSY);
}

#[test]
fn the_cartridge_card_counts_what_the_banner_counts() {
    let p = at04();
    let (n, rows) = banner(&p);
    assert_eq!(n, 4, "three parts with no free voice and the too-busy row: {rows:#?}");
    let (c, st) = card(&p, false);
    assert_eq!(c.marks, n, "the card's count is the banner's: {:#?}", c.lines);
    assert_eq!(st.tone, Tone::Marks);
    assert_eq!(st.head, "Four things sound different on the NES.");
    assert!(c.lines.iter().any(|l| l.contains(fixes::TOO_BUSY)), "the details list it: {:#?}", c.lines);
    // Ready only when nothing is counted.
    assert!(!c.lines.iter().any(|l| l == hw_export::READY));
}

#[test]
fn too_busy_alone_never_stops_an_export() {
    // at04 without its three VRC6 tracks (the last three; a 2A03 song has
    // no voice for them): the too-busy row is all that is left.
    let mut p = at04();
    let silent: Vec<usize> = banner(&p).1.iter().filter(|r| r.key.1 == Kind::NoVoice).filter_map(|r| r.lane).collect();
    assert_eq!(silent, [5, 6, 7]);
    p.arrangement.clips.retain(|c: &Arc<ui::state::Clip>| c.lane < 5);
    p.arrangement.lanes.truncate(5);
    let (n, rows) = banner(&p);
    assert!(n == 1 && rows.len() == 1 && rows[0].key == (PROJECT, Kind::TooBusy), "only the too-busy row: {rows:#?}");
    for strict in [false, true] {
        let (c, st) = card(&p, strict);
        assert_eq!((c.refused.as_deref(), c.marks), (None, 1), "Don't export {strict}: {:#?}", c.lines);
        assert_eq!((st.tone, st.head.as_str()), (Tone::Marks, "One thing sounds different on the NES."), "Don't export {strict}");
        let x = hw_export::export(&p, Target::Rom, strict, &hw_export::meta_for("at04")).unwrap_or_else(|e| panic!("Don't export {strict}: refused: {e}"));
        assert_eq!(&x.bytes[..4], b"NES\x1A");
    }
}

#[test]
fn the_music_file_card_lists_it_too() {
    // EX3: the NSF card counts and lists the banner's too-busy row as well
    // (was: the NSF card didn't, EX2's gap; see ex3_nsf_too_busy_tests).
    let p = at04();
    let c = hw_export::check(&p, Target::Nsf, false);
    assert!(c.lines.iter().any(|l| l.contains(fixes::TOO_BUSY)), "{:#?}", c.lines);
}
