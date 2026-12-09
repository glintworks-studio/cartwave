//! RB1 (the owner's d-2026-12-09b-4): a song whose cartridge (ROM) goes over
//! the engine's CPU budget on a frame is something that sounds different on
//! the NES. The fix list has a row for it, in words with no cycle counts
//! (d-2026-12-08-6), and the banner counts it. The measure is the export's
//! own (`rom::cpu_profile`), run off the UI thread (`rom_cpu::Watch`).
//!
//! `at04` (corpus): 3,124 of 3,000 cycles on frame 793 as a ROM (SN9b); `at10`
//! (corpus): an ordinary 2A03 song of the same length, within budget.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ui::checker::adapter::check_project;
use ui::checker::{self, Rule, Severity};
use ui::file::{self, Project};
use ui::fixes::{self, Kind, PROJECT};
use ui::nes_marks;
use ui::parts::Side;
use ui::rom_cpu;

fn song(rel: &str) -> Project {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel);
    file::load(&path).unwrap_or_else(|e| panic!("{rel} loads: {e}"))
}

fn at04() -> Project {
    song("docs/batch4a/suites/old/shell/at04.chipdaw")
}

fn at10() -> Project {
    song("docs/batch4a/suites/old/batch3/at10.chipdaw")
}

/// The fix list's rows and the banner's count for `p` with the ROM's mark.
fn rows_and_banner(p: &Project, mark: Option<&checker::Finding>) -> (Vec<fixes::Row>, usize) {
    let c = rom_cpu::with(&check_project(&p.arrangement, p.target, p.master_db, false), mark);
    let rows = fixes::rows(&p.arrangement, &c);
    let banner = nes_marks::of(&p.arrangement, &c, p.target, Side::Nes).rows;
    (rows, banner)
}

#[test]
fn at04s_cartridge_over_budget_is_a_row_the_banner_counts() {
    let p = at04();
    let t = Instant::now();
    let mark = rom_cpu::measure(&p).expect("at04's ROM is over its CPU budget");
    eprintln!("at04 measured in {:?}", t.elapsed());
    assert_eq!((mark.rule, mark.severity), (Rule::S03, Severity::Mark));
    // The count is the checker's, in its details: SN9b's 3,124 of 3,000 at frame 793.
    assert!(mark.message.contains("3124 cycles") && mark.message.contains("frame 793") && mark.message.contains("budget is 3000"), "{}", mark.message);

    let (without, banner0) = rows_and_banner(&p, None);
    let (rows, banner) = rows_and_banner(&p, Some(&mark));
    assert_eq!(rows.len(), without.len() + 1, "one more row: {rows:#?}");
    assert_eq!(banner, banner0 + 1, "the banner counts it");
    assert_eq!(banner, rows.len());
    let r = rows.iter().find(|r| r.key == (PROJECT, Kind::TooBusy)).expect("the too-busy row");
    assert_eq!(r.says, fixes::TOO_BUSY);
    assert!(r.choices.is_empty(), "nothing to apply: {:?}", r.choices);
    // One plain sentence: no cycle counts, no numbers, no checker IDs.
    for w in r.words() {
        assert!(!w.chars().any(|c| c.is_ascii_digit()), "a number on screen: {w:?}");
        assert!(!w.contains("cycle") && !w.contains("S-03"), "{w:?}");
    }
    assert!(r.says.ends_with('.') && r.says.matches('.').count() == 1, "one sentence: {:?}", r.says);
    // The Studio side shows nothing.
    let c = rom_cpu::with(&check_project(&p.arrangement, p.target, p.master_db, false), Some(&mark));
    assert_eq!(nes_marks::of(&p.arrangement, &c, p.target, Side::Studio).rows, 0);
}

#[test]
fn an_ordinary_song_within_budget_has_no_row() {
    let p = at10();
    assert_eq!(rom_cpu::measure(&p), None, "at10's ROM is within budget");
    let (rows, _) = rows_and_banner(&p, None);
    assert!(!rows.iter().any(|r| r.key.1 == Kind::TooBusy), "{rows:#?}");
}

#[test]
fn the_budget_is_the_peak_per_chip() {
    assert_eq!(checker::rom_over_budget(&[2900, 3000, 2999], false), None, "3,000 is within");
    let f = checker::rom_over_budget(&[2900, 3001, 3001], false).expect("over by one");
    assert!(f.message.contains("frame 1"), "the first busiest frame: {}", f.message);
    assert_eq!(checker::rom_over_budget(&[5999, 6000], true), None, "VRC6: 6,000");
    assert!(checker::rom_over_budget(&[6001], true).is_some());
    assert_eq!(checker::rom_over_budget(&[], false), None);
}

/// The app's side: the measure runs on a worker when the song's key changes,
/// once per key, never while an edit is in progress; a song with no ROM
/// clears the mark.
#[test]
fn the_watch_measures_off_the_ui_thread_once_per_song() {
    let mut w = rom_cpu::Watch::default();
    // An edit in progress: nothing starts.
    assert!(!w.needs(1, true));
    assert_eq!(w.runs(), 0);
    assert!(w.needs(1, false));
    assert_eq!(w.start(1, Some(at04())), None, "the answer comes later");
    assert_eq!(w.runs(), 1);
    assert!(w.pending());
    // While it runs, nothing else starts.
    assert!(!w.needs(2, false));
    let t = Instant::now();
    let got = loop {
        if let Some(r) = w.poll() {
            break r;
        }
        assert!(t.elapsed() < Duration::from_secs(120), "the measure never came back");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(got.is_some_and(|f| f.rule == Rule::S03));
    assert!(w.result().is_some());
    // The song changed to 2 meanwhile: it is measured next; the same key isn't again.
    assert!(w.needs(2, false));
    assert_eq!(w.start(2, None), Some(None), "no ROM: the mark goes");
    assert!(!w.needs(2, false));
    assert_eq!(w.runs(), 1);
    assert!(!w.pending());
}
