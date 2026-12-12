//! EE2 and the owner's d-2026-12-10-52 and -56: the engine's header changed
//! order, and the corpus's NSF and editor sound must stay sample for sample
//! what it was. `tests/ee2/nsf_hashes.tsv` holds, per corpus song the NSF
//! export takes, hashes of the rendered audio Cartwave main played before
//! the change (0bf4f915): the NSF's (`nsf::render`, every register write at
//! its cycle) and the editor's own (`export::render`). Audio only: an engine
//! change that doesn't change the sound doesn't touch the file. By default
//! three short songs (two of them VRC6); `EE2_ALL=1` takes every song in the
//! file (the nightly full lane):
//!   EE2_ALL=1 cargo test --release -p ui --test ee2_sample_for_sample -- --nocapture

use std::path::Path;

use chip::synth::Synth;
use ui::{file, nsf};

fn fnv(h: u64, b: &[u8]) -> u64 {
    b.iter().fold(h, |h, &x| (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

const START: u64 = 0xcbf2_9ce4_8422_2325;

/// The hashes as `nsf_hashes.tsv` records them, for the song at `rel`: the
/// NSF's rendered audio, the editor's render, the NSF render's length.
fn hashes(rel: &str) -> [String; 3] {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let p = file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let b = nsf::build(&p).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
    let bytes = nsf::write_nsf(&b.image, &nsf::Meta { title: "t".into(), artist: String::new(), copyright: String::new() });
    let n = (b.frames + 120) * 800;
    let r = nsf::render(&bytes, &mut Synth::new(48_000.0), n, 4096).unwrap();
    let hs = r.samples.iter().fold(START, |h, s| fnv(h, &s.to_bits().to_le_bytes()));
    let he = ui::export::render(&p).iter().fold(START, |h, s| fnv(h, &s.to_bits().to_le_bytes()));
    [format!("{hs:016x}"), format!("{he:016x}"), r.samples.len().to_string()]
}

#[test]
fn nsf_and_editor_sound_sample_for_sample_as_before() {
    let all = std::env::var("EE2_ALL").is_ok_and(|v| v == "1");
    let text = include_str!("ee2/nsf_hashes.tsv");
    let want: Vec<Vec<&str>> = text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| l.split('\t').collect()).collect();
    assert!(want.len() > 300, "the whole corpus is recorded");
    let picked = ["docs/batch4a/suites/b4a/b405_locked.chipdaw", "docs/songs/v9/scale_test.chipdaw", "docs/polish2/songs/mockup_rows.chipdaw"];
    let mut checked = 0;
    for w in want.iter().filter(|w| all || picked.contains(&w[0])) {
        let got = hashes(w[0]);
        let names = ["the NSF's rendered audio", "the editor's render", "the sample count"];
        for k in 0..3 {
            assert_eq!(got[k], w[k + 1], "{}: {} differ from main's", w[0], names[k]);
        }
        checked += 1;
    }
    println!("{checked} songs: the NSF's and the editor's rendered audio as main played them");
    assert_eq!(checked, if all { want.len() } else { picked.len() });
}

/// The corpus files the record leaves out, and why (the owner, d-56): the
/// NSF export takes neither kind, so there is no NSF sound to keep.
const LEFT_OUT: [(&str, &str); 11] = [
    ("docs/batch4a/audio/data_S64M_256/recovery.chipdaw", "a just-music project: no NES voices"),
    ("docs/batch4a/audio/data_S64_256/recovery.chipdaw", "a just-music project: no NES voices"),
    ("docs/batch4a/songs/stress64.chipdaw", "a just-music project: no NES voices"),
    ("docs/batch4a/songs/stress64_main-40.chipdaw", "a just-music project: no NES voices"),
    ("docs/batch4a/suites/old/shell/d01/recovery.chipdaw", "a just-music project: no NES voices"),
    ("docs/songs/v10/v10_locked_automation.cartwave", "the NSF export refuses it: automation on an NES part (T47b)"),
    ("docs/songs/v11/v11_tempo_locked.cartwave", "the NSF export refuses it: automation on an NES part (T47b)"),
    ("docs/songs/v12/v10_locked_automation.cartwave", "the NSF export refuses it: automation on an NES part (T47b)"),
    ("docs/songs/v12/v11_tempo_locked.cartwave", "the NSF export refuses it: automation on an NES part (T47b)"),
    ("docs/songs/v13/v10_locked_automation.cartwave", "the NSF export refuses it: automation on an NES part (T47b)"),
    ("docs/songs/v13/v11_tempo_locked.cartwave", "the NSF export refuses it: automation on an NES part (T47b)"),
];

/// Every project file in the repository is either recorded or left out
/// above, with its reason checked: a new corpus song goes through the
/// corpus approval path into the record, or into this list.
#[test]
fn every_corpus_song_is_recorded_or_left_out_with_a_reason() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let listed: Vec<&str> = include_str!("ee2/nsf_hashes.tsv").lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| l.split('\t').next().unwrap()).collect();
    let mut stack = vec![root.join("docs")];
    let mut files = Vec::new();
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "chipdaw" || x == "cartwave") {
                files.push(p.strip_prefix(&root).unwrap().display().to_string().replace('\\', "/"));
            }
        }
    }
    files.sort();
    for f in &files {
        if listed.contains(&f.as_str()) {
            continue;
        }
        let (_, why) = LEFT_OUT.iter().find(|x| x.0 == f).unwrap_or_else(|| panic!("{f}: neither recorded nor left out"));
        let p = file::load(&root.join(f)).unwrap();
        if why.starts_with("a just-music") {
            assert_eq!(p.target, ui::target::Target::None, "{f}");
        } else {
            assert!(nsf::build(&p).is_err(), "{f}: the NSF export takes it");
        }
    }
    assert_eq!(files.len(), listed.len() + LEFT_OUT.len(), "the record and the list cover the corpus once");
    println!("{} corpus files: {} recorded, {} left out", files.len(), listed.len(), LEFT_OUT.len());
}
