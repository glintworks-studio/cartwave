//! EX3 (EX2's gap, the owner's d-2026-12-10-8): the export dialog's NES music
//! file card (NSF and NSFe) counts the too-busy row as the banner and the
//! cartridge card do, lists it in the row's words, and never stops an export
//! for it, even with More options set to Don't export.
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

/// The NES music file card's status for `target` (NSF or NSFe), with "If
/// something can't play" set to `strict`.
fn card(p: &Project, target: Target, strict: bool) -> (hw_export::Check, ui::views::export_dialog::Status) {
    let mut d = ExportDialog::new(false);
    d.pick(Pick::Choice(Choice::NesMusic), None);
    d.nsfe = target == Target::Nsfe;
    d.pick(Pick::DontExport(strict), None);
    assert_eq!((d.target(), d.strict()), (Some(target), strict));
    let c = hw_export::check(p, target, strict);
    d.check = Some(c.clone());
    (c, d.status())
}

#[test]
fn the_music_file_card_counts_what_the_banner_counts() {
    let p = at04();
    let (n, rows) = banner(&p);
    assert_eq!(n, 4, "three parts with no free voice and the too-busy row: {rows:#?}");
    for target in [Target::Nsf, Target::Nsfe] {
        let (c, st) = card(&p, target, false);
        assert_eq!(c.marks, n, "{target:?}: the card's count is the banner's: {:#?}", c.lines);
        assert_eq!((st.tone, st.head.as_str()), (Tone::Marks, "Four things sound different on the NES."), "{target:?}");
        assert!(c.lines.iter().any(|l| l.contains(fixes::TOO_BUSY)), "{target:?}: the details list it: {:#?}", c.lines);
        assert!(!c.lines.iter().any(|l| l == hw_export::READY), "{target:?}");
        // The cartridge card says the same.
        assert_eq!(hw_export::check(&p, Target::Rom, false).marks, c.marks, "{target:?} and the ROM agree");
    }
}

#[test]
fn too_busy_alone_never_stops_a_music_file() {
    // at04 without its three VRC6 tracks: the too-busy row is all that is left.
    let mut p = at04();
    p.arrangement.clips.retain(|c: &Arc<ui::state::Clip>| c.lane < 5);
    p.arrangement.lanes.truncate(5);
    let (n, rows) = banner(&p);
    assert!(n == 1 && rows.len() == 1 && rows[0].key == (PROJECT, Kind::TooBusy), "only the too-busy row: {rows:#?}");
    for target in [Target::Nsf, Target::Nsfe] {
        for strict in [false, true] {
            let (c, st) = card(&p, target, strict);
            assert_eq!((c.refused.as_deref(), c.marks), (None, 1), "{target:?} Don't export {strict}: {:#?}", c.lines);
            assert_eq!((st.tone, st.head.as_str()), (Tone::Marks, "One thing sounds different on the NES."), "{target:?} Don't export {strict}");
            let x = hw_export::export(&p, target, strict, &hw_export::meta_for("at04")).unwrap_or_else(|e| panic!("{target:?} Don't export {strict}: refused: {e}"));
            assert_eq!(&x.bytes[..4], if target == Target::Nsf { b"NESM" } else { b"NSFE" }, "{target:?}");
        }
    }
}

#[test]
fn a_song_within_budget_is_still_ready() {
    // The first lane alone is well within budget: no row, no mark, Ready.
    let mut p = at04();
    p.arrangement.clips.retain(|c: &Arc<ui::state::Clip>| c.lane == 0);
    p.arrangement.lanes.truncate(1);
    assert_eq!(banner(&p).0, 0, "{:#?}", banner(&p).1);
    for target in [Target::Nsf, Target::Nsfe, Target::Rom] {
        let c = hw_export::check(&p, target, false);
        assert!(c.marks == 0 && c.lines.iter().any(|l| l == hw_export::READY), "{target:?}: {:#?}", c.lines);
    }
}
