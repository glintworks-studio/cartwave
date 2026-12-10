//! EX3 (EX2's gap, the owner's d-2026-12-10-8; the hub's follow-up): the
//! export dialog's NES music file card (NSF, NSFe) counts the too-busy row
//! only when the file itself is too busy, by its own peak; the cartridge card
//! and the banner count the cartridge's. Never blocking an export.
//!
//! `at04` (corpus): the cartridge needs 3,124 of 3,000 cycles on its busiest
//! frame (RB1), the NSF 2,927 (it fits); three parts have no free voice.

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
fn at04s_music_file_fits_so_its_card_counts_only_the_parts() {
    let p = at04();
    let (n, rows) = banner(&p);
    assert_eq!(n, 4, "three parts with no free voice and the too-busy row: {rows:#?}");
    let rom = hw_export::check(&p, Target::Rom, false);
    assert_eq!(rom.marks, 4, "the cartridge card counts the cartridge's row: {:#?}", rom.lines);
    assert!(rom.lines.iter().any(|l| l.contains(fixes::TOO_BUSY)), "{:#?}", rom.lines);
    for target in [Target::Nsf, Target::Nsfe] {
        let (c, st) = card(&p, target, false);
        assert!(c.lines.iter().any(|l| l.contains("peak 2927 cycles")), "{target:?}: the file's own peak: {:#?}", c.lines);
        assert_eq!(c.marks, 3, "{target:?}: the file fits, only the three parts: {:#?}", c.lines);
        assert_eq!((st.tone, st.head.as_str()), (Tone::Marks, "Three things sound different on the NES."), "{target:?}");
        assert!(!c.lines.iter().any(|l| l.contains(fixes::TOO_BUSY)), "{target:?}: {:#?}", c.lines);
    }
}

#[test]
fn a_fitting_music_file_with_only_the_cartridge_row_is_ready_and_exports() {
    // at04 without its three VRC6 tracks: the banner's only row is the
    // cartridge's too-busy row; the NSF itself fits, so its card is Ready,
    // and nothing stops either export.
    let mut p = at04();
    p.arrangement.clips.retain(|c: &Arc<ui::state::Clip>| c.lane < 5);
    p.arrangement.lanes.truncate(5);
    let (n, rows) = banner(&p);
    assert!(n == 1 && rows.len() == 1 && rows[0].key == (PROJECT, Kind::TooBusy), "only the too-busy row: {rows:#?}");
    for strict in [false, true] {
        assert_eq!(hw_export::check(&p, Target::Rom, strict).marks, 1, "the cartridge card, Don't export {strict}");
        for target in [Target::Nsf, Target::Nsfe] {
            let (c, _) = card(&p, target, strict);
            assert_eq!((c.refused.as_deref(), c.marks), (None, 0), "{target:?} Don't export {strict}: {:#?}", c.lines);
            assert!(c.lines.iter().any(|l| l == hw_export::READY), "{target:?} Don't export {strict}: {:#?}", c.lines);
            let x = hw_export::export(&p, target, strict, &hw_export::meta_for("at04")).unwrap_or_else(|e| panic!("{target:?} Don't export {strict}: refused: {e}"));
            assert_eq!(&x.bytes[..4], if target == Target::Nsf { b"NESM" } else { b"NSFE" }, "{target:?}");
        }
    }
}
