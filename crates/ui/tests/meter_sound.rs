//! MT7 (batch 5 spec, "the idea in one line"): a time signature never moves
//! a note, so it never changes the sound or the NES marks. Every corpus song
//! with a seeded random meter map (a random song signature and random
//! changes, on bar lines and mid-bar, so short bars too) renders and checks
//! exactly as it does in 4/4:
//! - the reference render (`render::render`) and the export render with its
//!   channels (`export::render_channels`), compared sample for sample by bit
//!   pattern;
//! - the checker (`check_project`: report, note map, marks) under the song's
//!   target and VRC6, and the lanes' marks (`nes_marks::of`) on both sides;
//! - the checker's song (`project_song`: what the NES export plays);
//! - and the same after the meter project is saved (format 15) and reopened.
//!
//! Not ignored, and kept fast enough for the debug test run: by default it
//! takes the four current-format demo songs (`DEFAULT_SET`) and two more
//! corpus files picked by the seed, each rendered for at most
//! `DEFAULT_SECONDS`, with the map's changes inside that span. The whole
//! corpus, rendered as the corpus check does (up to 60 s), is one
//! environment variable away (release recommended):
//!   MT7_ALL=1 cargo test --release -p ui --test meter_sound -- --nocapture
//! `MT7_SEED=<n>` picks another map (and other extra songs); the seed in use
//! is printed, so a failure can be replayed. `MT7_ONLY=<text>` keeps the
//! corpus files whose path contains it.

use std::path::Path;

use ui::checker::adapter::{check_project, project_song};
use ui::nes_marks;
use ui::parts::Side;
use ui::state::meter::Change;
use ui::state::{MeterMap, Sig, Target, PPQ};
use ui::{export, file, render};

const DEFAULT_SEED: u64 = 0x4d54_3700_2026_1211;
const DEFAULT_SET: [&str; 4] = [
    "docs/songs/v13/demo_band.cartwave",
    "docs/songs/v13/v11_tempo_locked.cartwave",
    "docs/songs/v13/v9_vrc6_presets.cartwave",
    "docs/songs/v13/v7_studio_demo.cartwave",
];
/// Corpus files the seed adds to the default set.
const DEFAULT_EXTRA: usize = 2;
/// The default run's render length (seconds); the full run's is the corpus
/// check's 60.
const DEFAULT_SECONDS: f64 = 20.0;
const DENOMINATORS: [u8; 5] = [1, 2, 4, 8, 16];

/// SplitMix64: a small seeded generator, the same on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn sig(&mut self) -> Sig {
        let num = 1 + self.below(99) as u8;
        let den = DENOMINATORS[self.below(DENOMINATORS.len() as u64) as usize];
        Sig::new(num, den).unwrap()
    }
}

/// Every project file under the repository (`target*` and hidden folders
/// aside), as a path relative to it with `/` separators (as `corpus.rs`).
fn project_files(root: &Path) -> Vec<String> {
    let (mut dirs, mut files) = (vec![root.to_path_buf()], Vec::new());
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy();
            if p.is_dir() {
                if !name.starts_with('.') && !name.starts_with("target") {
                    dirs.push(p);
                }
            } else if p.extension().is_some_and(|x| file::EXTENSIONS.iter().any(|e| x == *e)) {
                let rel = p.strip_prefix(root).unwrap();
                files.push(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"));
            }
        }
    }
    files.sort();
    files
}

/// A random map over `(0, span)`: a song signature other than 4/4 and one to
/// eight changes, about half on a bar line of the map so far and half
/// anywhere (a short bar).
fn random_map(rng: &mut Rng, span: u32) -> MeterMap {
    let mut song = rng.sig();
    while song == Sig::FOUR_FOUR {
        song = rng.sig();
    }
    let mut map = MeterMap::new(song, Vec::new());
    for _ in 0..1 + rng.below(8) {
        let at = 1 + rng.below(span.max(2) as u64 - 1) as u32;
        let tick = if rng.below(2) == 0 { (map.round_to_bar(at as i64).max(1) as u32).min(span.max(2) - 1) } else { at };
        map.insert(Change { tick, sig: rng.sig() });
    }
    map
}

/// What differs between the 4/4 project and the metered one, in words (empty:
/// nothing), and the 4/4 render's hash. Renders are compared sample for
/// sample by bit pattern.
fn differences(rel: &str, base: &file::Project, metered: &file::Project, secs: f64) -> (Vec<String>, u64) {
    let mut bad = Vec::new();
    let bits = |s: &[f32]| s.iter().map(|x| x.to_bits()).collect::<Vec<u32>>();
    let (r0, r1) = (render::render(base, secs), render::render(metered, secs));
    let h0 = render::hash(&r0);
    if bits(&r0) != bits(&r1) {
        let at = r0.iter().zip(&r1).position(|(a, b)| a.to_bits() != b.to_bits());
        bad.push(format!("{rel}: render differs ({} vs {} samples, first at {at:?})", r0.len(), r1.len()));
    }
    let (e0, e1) = (export::render_limited(base, secs), export::render_limited(metered, secs));
    if bits(&e0) != bits(&e1) {
        bad.push(format!("{rel}: export render differs ({} vs {} samples)", e0.len(), e1.len()));
    }
    let (c0, c1) = (export::render_channels(base).1, export::render_channels(metered).1);
    if c0 != c1 {
        bad.push(format!("{rel}: export channels {c0} vs {c1}"));
    }
    if project_song(base) != project_song(metered) {
        bad.push(format!("{rel}: the checker's song differs"));
    }
    let filter = base.filter != chip::filter::FilterMode::Off;
    let mut targets = vec![base.target];
    if base.target != Target::FamicomVrc6 {
        targets.push(Target::FamicomVrc6);
    }
    for t in targets {
        let k0 = check_project(&base.arrangement, t, base.master_db, filter);
        let k1 = check_project(&metered.arrangement, t, metered.master_db, filter);
        if k0 != k1 {
            bad.push(format!("{rel}: checker differs under {t:?}"));
        }
        for side in [Side::Nes, Side::Studio] {
            if nes_marks::of(&base.arrangement, &k0, t, side) != nes_marks::of(&metered.arrangement, &k1, t, side) {
                bad.push(format!("{rel}: lane marks differ under {t:?} on {side:?}"));
            }
        }
    }
    (bad, h0)
}

#[test]
fn a_random_meter_map_never_changes_the_sound_or_the_marks() {
    let t0 = std::time::Instant::now();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let seed = std::env::var("MT7_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_SEED);
    let all = std::env::var("MT7_ALL").is_ok_and(|v| v == "1");
    let only = std::env::var("MT7_ONLY").ok();
    let mut rng = Rng(seed);
    let corpus = project_files(&root);
    let songs: Vec<String> = match (&only, all) {
        (Some(o), _) => corpus.iter().filter(|s| s.contains(o.as_str())).cloned().collect(),
        (None, true) => corpus.clone(),
        (None, false) => {
            let mut s: Vec<String> = DEFAULT_SET.iter().map(|s| s.to_string()).collect();
            while s.len() < DEFAULT_SET.len() + DEFAULT_EXTRA {
                let pick = &corpus[rng.below(corpus.len() as u64) as usize];
                if !s.contains(pick) {
                    s.push(pick.clone());
                }
            }
            s
        }
    };
    assert!(!songs.is_empty(), "no project files match {only:?}");
    let max_secs = if all || only.is_some() { 60.0 } else { DEFAULT_SECONDS };
    let (mut bad, mut changes, mut short) = (Vec::new(), 0, 0);
    for rel in &songs {
        let base = match file::load(&root.join(rel)) {
            Ok(p) => p,
            Err(e) => {
                bad.push(format!("{rel}: {e}"));
                continue;
            }
        };
        assert!(base.arrangement.meter.is_four_four(), "{rel}: a corpus file is in 4/4");
        let song_secs = base.loop_end_ticks as f64 / PPQ as f64 * 60.0 / base.bpm as f64 + 1.0;
        let secs = song_secs.min(max_secs);
        // The changes fall inside what is rendered (and before the song's end,
        // so the meter project saves and reopens).
        let rendered = (secs * base.bpm as f64 / 60.0 * PPQ as f64) as u32;
        let end = export::song_end_ticks(&base).max(base.loop_end_ticks);
        let span = rendered.min(end).max(2);
        let map = random_map(&mut rng, span);
        changes += map.changes().len();
        short += map.short_bars().len();
        let mut metered = base.clone();
        metered.arrangement.meter = map.clone();
        let (diff, h0) = differences(rel, &base, &metered, secs);
        bad.extend(diff);
        // Saved as format 15 and reopened: the same map, the same sound.
        let text = file::to_string(&metered);
        match file::from_str(&text) {
            Ok(reopened) if reopened.arrangement.meter == map => {
                if render::hash(&render::render(&reopened, secs)) != h0 {
                    bad.push(format!("{rel}: the reopened meter project renders differently"));
                }
            }
            Ok(_) => bad.push(format!("{rel}: the reopened project's map differs from {map:?}")),
            Err(e) => bad.push(format!("{rel}: the meter project doesn't reopen: {e} ({map:?})")),
        }
    }
    println!(
        "MT7: seed {seed:#x}, {} songs ({}), up to {max_secs} s each, {changes} changes, {short} short bars, {} differ, {:.1} s",
        songs.len(),
        if all { "all" } else if only.is_some() { "MT7_ONLY" } else { "default set" },
        bad.len(),
        t0.elapsed().as_secs_f64()
    );
    assert!(bad.is_empty(), "seed {seed:#x} (replay with MT7_SEED={seed}):\n{}", bad.join("\n"));
}
