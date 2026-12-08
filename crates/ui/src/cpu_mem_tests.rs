//! The top bar's CPU / MEMORY read-out (SN11; studio-nes.md §7.1): full
//! words, "–" for a value there is none of, and both rows fit the 112 px cell.

use crate::help_words;
use crate::views::gfx::{self, Face};
use crate::views::topbar::{CpuMem, CPU_MEM_W, LABELS, NONE};

#[test]
fn the_rows_read_in_full_words() {
    assert_eq!(LABELS, ["CPU", "MEMORY"]);
    assert_eq!(NONE, "\u{2013}");
    // No output running: no load to show, not "OFF" nor "0%".
    assert_eq!(CpuMem::texts(0, 0, Some(95)), ("\u{2013}".to_string(), "95 MB".to_string()));
    assert_eq!(CpuMem::texts(4, 48_000, Some(1024)), ("4%".to_string(), "1024 MB".to_string()));
    // Memory not known: the same dash.
    assert_eq!(CpuMem::texts(12, 48_000, None).1, "\u{2013}");
    assert_eq!(CPU_MEM_W, 112.0);
    assert_eq!(CPU_MEM_W % 4.0, 0.0, "on the 4 px grid");
}

/// The widest label and a three-digit value (Cartwave uses about 100 MB) keep
/// at least 8 px between them inside the cell (the bar's least gap between
/// two controls), at 100 % and 150 %; a four-digit one still doesn't touch.
#[test]
fn the_longest_row_fits_the_cell() {
    for scale in [1.0f32, 1.5] {
        let f = gfx::font(Face::SemiBold, 11.0 * scale);
        let tr = 0.06 * 11.0 * scale;
        let w = |t: &str| gfx::tracked_width(t, &f, tr) / scale;
        let label = LABELS.iter().map(|l| w(l)).fold(0.0, f32::max);
        let value = ["999 MB", "100%", NONE].iter().map(|v| w(v)).fold(0.0, f32::max);
        let room = CPU_MEM_W - label - value;
        let room4 = CPU_MEM_W - label - w("9999 MB");
        println!("{scale}: label {label:.1} px, value {value:.1} px, {room:.1} px between ({room4:.1} with 9999 MB)");
        assert!(room >= 8.0, "at {scale}: only {room:.1} px between MEMORY and its value");
        assert!(room4 >= 2.0, "at {scale}: MEMORY and a four-digit value touch ({room4:.1} px)");
    }
}

#[test]
fn hover_help_says_what_the_cell_shows_in_plain_words() {
    let h = help_words::CPU_MEM;
    assert!(h.starts_with("CPU: how busy the sound engine is"), "{h}");
    assert!(h.contains("\u{2013}: no sound output is running"), "{h}");
    assert!(h.contains("MEMORY: how much of the computer's memory Cartwave uses"), "{h}");
    assert!(!h.contains("OFF") && !h.contains("MEM:"), "{h}");
}
