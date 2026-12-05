//! "Editor = export" for the 2A03 and the VRC6, its first half (T47, T48;
//! phase A spec §7): corpus projects played by the Rust driver and by our
//! 6502 engine on our 6502 core write the same APU (and VRC6) registers
//! with the same values in the same order, frame by frame; only the cycle
//! within the frame differs. And the engine's cost per frame against the
//! spec's budget (§6.3) on them.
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
        println!("{rel}: {} frames, {} identical, {} writes, {} notes; PLAY avg {} peak {} cycles ({} of DMC stalls); INIT {}; song {} bytes", r.frames, r.matched, r.writes, r.note_ons, r.average(), r.peak, r.stall, r.init, r.song_bytes);
        assert!(r.first_bad.is_none(), "{rel}: first differing frame {:x?}", r.first_bad);
        assert_eq!(r.matched, r.frames);
        assert!(r.note_ons > 0 && r.writes > 0, "{rel} plays notes");
        // Phase A spec §6.3, a 2A03 song: ≤ 1,500 cycles a frame on average, ≤ 3,000 at the peak.
        assert!(r.average() <= 1500 && r.peak <= 3000, "{rel}: average {} peak {}", r.average(), r.peak);
        total = (total.0 + r.frames, total.1 + r.writes, total.2 + r.note_ons);
    }
    println!("{} songs, {} frames, {} writes, {} notes: identical", SONGS.len(), total.0, total.1, total.2);
}

/// Corpus projects with the VRC6: every channel busy with vibrato and
/// macros, every channel sliding with pitch macros, all eight lanes
/// starting together, per-note volumes on every channel, a small one; and
/// the presets with a pitch macro and vibrato (T59: envelopes) on every
/// channel, and in a band.
const VRC6_SONGS: [&str; 7] = [
    "docs/songs/v6/layout_3.chipdaw",
    "docs/songs/v6/layout_4.chipdaw",
    "docs/songs/v9/scale_test.chipdaw",
    "docs/songs/v6/raw_volumes.chipdaw",
    "docs/batch4a/suites/b4a/b405_locked.chipdaw",
    "docs/songs/v9/v9_vrc6_presets.chipdaw",
    "docs/songs/v9/demo_band.chipdaw",
];

/// Phase A spec §6.3, a VRC6 song: ≤ 3,000 cycles a frame on average and
/// ≤ 6,000 at the peak (the DMC's DMA stalls included, spec S-03), as set by
/// the CEO on 2026-12-04. The earlier targets (≤ 2,000, ≤ 4,000) are for the
/// final QA sweep; the songs over them are held at what was measured (T49's
/// flush included), so they can't get worse unseen. (song, average, peak)
const VRC6_OVER: [(&str, u64, u32); 5] = [
    // Every channel at work in one frame.
    ("docs/songs/v6/layout_3.chipdaw", 2266, 5552),
    // Every channel sliding (from envelopes since T59).
    ("docs/songs/v6/layout_4.chipdaw", 2980, 5661),
    // All eight lanes start in frame 0.
    ("docs/songs/v9/scale_test.chipdaw", 2000, 4222),
    ("docs/songs/v9/v9_vrc6_presets.chipdaw", 2409, 5253),
    ("docs/songs/v9/demo_band.chipdaw", 2318, 5201),
];

#[test]
fn vrc6_corpus_songs_write_the_same_registers_every_frame() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut total = (0, 0, 0);
    for rel in VRC6_SONGS {
        let p = ui::file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let r = check::check(&p, check::frames_of(&p, usize::MAX)).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
        println!("{rel}: {} frames, {} identical, {} writes, {} notes; PLAY avg {} peak {} cycles ({} of DMC stalls); INIT {}; song {} bytes", r.frames, r.matched, r.writes, r.note_ons, r.average(), r.peak, r.stall, r.init, r.song_bytes);
        assert!(r.vrc6, "{rel} is compiled for the VRC6 build");
        // §6.3, + VRC6: engine ≤ 3,600 (owner, 2026-12-04) bytes, ≤ 200 bytes of RAM.
        assert!(r.code_bytes <= 3600 && r.ram_bytes <= 200, "{rel}: engine {} bytes, RAM {}", r.code_bytes, r.ram_bytes);
        assert!(r.first_bad.is_none(), "{rel}: first differing frame {:x?}", r.first_bad);
        assert_eq!(r.matched, r.frames);
        assert!(r.note_ons > 0 && r.writes > 0, "{rel} plays notes");
        assert!(r.average() <= 3000 && r.peak <= 6000, "{rel}: average {} peak {}", r.average(), r.peak);
        let (avg, peak) = VRC6_OVER.iter().find(|o| o.0 == rel).map_or((2000, 4000), |o| (o.1, o.2));
        assert!(r.average() <= avg && r.peak <= peak, "{rel}: average {} peak {}", r.average(), r.peak);
        total = (total.0 + r.frames, total.1 + r.writes, total.2 + r.note_ons);
    }
    println!("{} songs, {} frames, {} writes, {} notes: identical", VRC6_SONGS.len(), total.0, total.1, total.2);
}

#[test]
fn the_engine_fits_the_size_and_ram_budget() {
    use chip::engine6502::engine;
    // §6.3, a 2A03 song: engine ≤ 3,000 bytes (as amended on 2026-12-04), ≤ 16
    // bytes of zero page, ≤ 160 of RAM.
    assert!(engine::build().code().len() <= 3000);
    const { assert!(engine::ZP_BYTES <= 16) };
    const { assert!(engine::RAM_BYTES <= 160) };
    // + VRC6: ≤ 3,600 bytes, ≤ 16 zero page, ≤ 200 RAM.
    assert!(engine::build_for(true).code().len() <= 3600);
    const { assert!(engine::RAM_BYTES_VRC6 <= 200) };
}
