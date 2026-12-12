//! EE2 and the owner's d-2026-12-10-52: the engine's header changed order,
//! and the corpus's NSF, ROM and editor output must stay sample for sample
//! what it was. `tests/ee2/nsf_hashes.tsv` holds, per corpus song, hashes
//! of what Cartwave main played before the change (0bf4f915): the NSF's
//! rendered samples, its register writes with their cycles, the ROM's
//! cycles per frame and the editor's own render. This test plays them again
//! and compares. By default three short songs (two of them VRC6);
//! `EE2_ALL=1` takes every song in the file (the nightly full lane):
//!   EE2_ALL=1 cargo test --release -p ui --test ee2_sample_for_sample -- --nocapture

use std::path::Path;

use chip::synth::Synth;
use ui::{file, nsf};

fn fnv(h: u64, b: &[u8]) -> u64 {
    b.iter().fold(h, |h, &x| (h ^ x as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

const START: u64 = 0xcbf2_9ce4_8422_2325;

/// The hashes as `nsf_hashes.tsv` records them, for the song at `rel`.
fn hashes(rel: &str) -> [String; 5] {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let p = file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let b = nsf::build(&p).unwrap_or_else(|e| panic!("{rel}: {e:?}"));
    let bytes = nsf::write_nsf(&b.image, &nsf::Meta { title: "t".into(), artist: String::new(), copyright: String::new() });
    let n = (b.frames + 120) * 800;
    let r = nsf::render(&bytes, &mut Synth::new(48_000.0), n, 4096).unwrap();
    let hs = r.samples.iter().fold(START, |h, s| fnv(h, &s.to_bits().to_le_bytes()));
    let mut hw = START;
    for fr in &r.frames {
        for &(c, a, v) in fr {
            hw = fnv(fnv(fnv(hw, &c.to_le_bytes()), &a.to_le_bytes()), &[v]);
        }
        hw = fnv(hw, b"|");
    }
    let rom = match ui::rom::build(&p).ok().and_then(|rb| ui::rom::cpu_profile(&rb).ok()) {
        Some((cyc, init)) => format!("{:016x}", cyc.iter().fold(fnv(START, &init.to_le_bytes()), |h, c| fnv(h, &c.to_le_bytes()))),
        None => "-".into(),
    };
    let he = ui::export::render(&p).iter().fold(START, |h, s| fnv(h, &s.to_bits().to_le_bytes()));
    [format!("{hs:016x}"), format!("{hw:016x}"), rom, format!("{he:016x}"), r.samples.len().to_string()]
}

#[test]
fn nsf_rom_and_editor_play_sample_for_sample_as_before() {
    let all = std::env::var("EE2_ALL").is_ok_and(|v| v == "1");
    let text = include_str!("ee2/nsf_hashes.tsv");
    let want: Vec<Vec<&str>> = text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| l.split('\t').collect()).collect();
    assert!(want.len() > 300, "the whole corpus is recorded");
    let picked = ["docs/batch4a/suites/b4a/b405_locked.chipdaw", "docs/songs/v9/scale_test.chipdaw", "docs/polish2/songs/mockup_rows.chipdaw"];
    let mut checked = 0;
    for w in want.iter().filter(|w| all || picked.contains(&w[0])) {
        let got = hashes(w[0]);
        let names = ["the NSF's samples", "the NSF's writes and their cycles", "the ROM's cycles per frame", "the editor's render", "the sample count"];
        for k in 0..5 {
            assert_eq!(got[k], w[k + 1], "{}: {} differ from main's", w[0], names[k]);
        }
        checked += 1;
    }
    println!("{checked} songs: NSF samples, writes and cycles, ROM cycles and editor render as main played them");
    assert_eq!(checked, if all { want.len() } else { picked.len() });
}
