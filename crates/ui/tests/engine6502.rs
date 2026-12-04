//! "Editor = export" for the 2A03, its first half (T47; phase A spec §7):
//! corpus projects played by the Rust driver and by our 6502 engine on our
//! 6502 core write the same APU registers with the same values in the same
//! order, frame by frame; only the cycle within the frame differs. And the
//! engine keeps the spec's budget (§6.3) on them.
//!
//! The whole corpus is compared by a runner kept outside this repository.

mod engine6502 {
    pub mod check;
}

use engine6502::check;
use std::path::Path;

/// Corpus projects on the 2A03 alone: the heaviest for the engine (two
/// vibrato leads, a kit, DPCM), the most notes, and a spread of the rest.
const SONGS: [&str; 7] = [
    "docs/songs/v6/layout_0.chipdaw",
    "docs/batch4a/perf/piano_bench.chipdaw",
    "docs/polish2/songs/mockup_rows.chipdaw",
    "docs/batch4a/suites/old/batch3/at27_chopped.chipdaw",
    "docs/batch4a/suites/old/design/dp01_tapped.chipdaw",
    "docs/batch4a/suites/shots/fx_two.chipdaw",
    "docs/batch4a/suites/old/batch3/at22_out.chipdaw",
];

#[test]
fn corpus_songs_write_the_same_registers_every_frame() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut total = (0, 0, 0);
    for rel in SONGS {
        let p = ui::file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let r = check::check(&p, check::frames_of(&p, usize::MAX)).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
        println!("{rel}: {} frames, {} identical, {} writes, {} notes; PLAY avg {} peak {} cycles; INIT {}; song {} bytes", r.frames, r.matched, r.writes, r.note_ons, r.average(), r.peak, r.init, r.song_bytes);
        assert!(r.first_bad.is_none(), "{rel}: first differing frame {:x?}", r.first_bad);
        assert_eq!(r.matched, r.frames);
        assert!(r.note_ons > 0 && r.writes > 0, "{rel} plays notes");
        // Phase A spec §6.3, a 2A03 song: ≤ 1,500 cycles a frame on average, ≤ 3,000 at the peak.
        assert!(r.average() <= 1500 && r.peak <= 3000, "{rel}: average {} peak {}", r.average(), r.peak);
        total = (total.0 + r.frames, total.1 + r.writes, total.2 + r.note_ons);
    }
    println!("{} songs, {} frames, {} writes, {} notes: identical", SONGS.len(), total.0, total.1, total.2);
}

#[test]
fn the_engine_fits_the_size_and_ram_budget() {
    use chip::engine6502::engine;
    // §6.3, a 2A03 song: engine ≤ 2,500 bytes, ≤ 16 bytes of zero page, ≤ 160 of RAM.
    assert!(engine::build().code().len() <= 2500);
    const { assert!(engine::ZP_BYTES <= 16) };
    const { assert!(engine::RAM_BYTES <= 160) };
}

#[test]
fn a_vrc6_song_is_left_for_t48() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let p = ui::file::load(&root.join("docs/songs/v9/v9_vrc6_presets.chipdaw")).unwrap();
    let e = check::check(&p, 60).unwrap_err();
    assert_eq!(e, chip::engine6502::compile::CompileError::Unsupported("VRC6 (T48)"));
}
