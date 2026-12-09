//! The corpus CPU check, played through the loop (approved in Run 20 from
//! SN9b's proposal). `engine6502.rs` measures the engine's cost per frame on
//! a linear frame stream: the song's loop jump (`EV_LOOP`, `compile_loop`)
//! never runs there, and the export's own profile (`nsf::export`) stops on
//! the frame that jumps back. Here the same corpus songs are exported as an
//! NSF and played as a player plays them: INIT once, then PLAY for the
//! compiled frames and on past the jump for one more full pass and two
//! frames, so the jump runs twice and the frames after it run too. Every
//! frame, the wrap frames included, stays within the spec's budget (phase A
//! spec §6.3: 3,000 cycles for a 2A03 song, 6,000 with the VRC6).

use std::path::Path;
use ui::nsf;

/// The corpus check's songs (`engine6502.rs`, `SONGS` and `VRC6_SONGS`);
/// `at27_chopped` and `dp01_tapped` have the corpus's costliest 2A03 wraps,
/// `scale_test` its costliest VRC6 wrap (SN9b).
const SONGS: [&str; 14] = [
    "docs/songs/v6/layout_0.chipdaw",
    "docs/batch4a/perf/piano_bench.chipdaw",
    "docs/polish2/songs/mockup_rows.chipdaw",
    "docs/batch4a/suites/old/batch3/at27_chopped.chipdaw",
    "docs/batch4a/suites/old/design/dp01_tapped.chipdaw",
    "docs/batch4a/suites/shots/fx_two.chipdaw",
    "docs/batch4a/suites/old/batch3/at22_out.chipdaw",
    "docs/songs/v6/layout_3.chipdaw",
    "docs/songs/v6/layout_4.chipdaw",
    "docs/songs/v9/scale_test.chipdaw",
    "docs/songs/v6/raw_volumes.chipdaw",
    "docs/batch4a/suites/b4a/b405_locked.chipdaw",
    "docs/songs/v9/v9_vrc6_presets.chipdaw",
    "docs/songs/v9/demo_band.chipdaw",
];

/// PLAY's cycles per frame of `p`'s NSF, played on past the loop jump.
/// Returns (cycles per frame, compiled frames, the loop's first frame, VRC6).
fn played(p: &ui::file::Project) -> (Vec<u32>, usize, usize, bool) {
    let built = nsf::build(p).unwrap_or_else(|e| panic!("refused: {e:?}"));
    let lf = built.loop_from.expect("the song loops");
    let bytes = nsf::write_nsf(&built.image, &ui::hw_export::meta_for("wrap"));
    let mut pl = nsf::Player::load(&bytes).expect("the NSF loads");
    pl.init().expect("INIT runs");
    let n = built.frames + (built.frames - lf) + 2;
    let v = (0..n).map(|_| pl.play().expect("PLAY runs")).collect();
    (v, built.frames, lf, built.image.vrc6)
}

#[test]
fn corpus_songs_stay_within_the_cpu_budget_through_the_loop_wrap() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for rel in SONGS {
        let p = ui::file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let (v, n, lf, vrc6) = played(&p);
        // The jump ran: after the last compiled frame the file plays as from
        // the loop's first frame, so the pass after it costs what the loop's
        // did, to within the DMC's DMA stalls (they land at another cycle of
        // the frame): measured, the songs without DMC stalls repeat exactly
        // and the rest within 6 cycles a frame.
        let off = (0..n - lf).map(|k| v[n + k].abs_diff(v[lf + k])).max().unwrap_or(0);
        assert!(off <= 8, "{rel}: the pass after the jump differs from the loop's by {off} cycles on a frame");
        let budget = if vrc6 { 6000 } else { 3000 };
        let (at, peak) = v.iter().enumerate().fold((0, 0), |m, (i, &c)| if c > m.1 { (i, c) } else { m });
        // The wrap frames: the one that jumps back (n - 1), a loop length on (the second jump) and the frames after each.
        let wrap = [n - 1, n, 2 * n - lf - 1, 2 * n - lf].map(|i| v[i]);
        println!("{rel}: {} frames played ({n} compiled, loop from {lf}), peak {peak} at frame {at}, wrap frames {wrap:?}, the pass after the jump within {off} cycles; budget {budget}", v.len());
        assert!(peak <= budget, "{rel}: {peak} cycles at frame {at} (compiled {n}, loop from {lf}) over the budget {budget}");
    }
}
