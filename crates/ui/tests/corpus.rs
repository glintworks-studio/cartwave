//! Every project file of the repository (308) against the builds before
//! format 11 (docs/tempo/SPEC.md, "File format"). Ignored: it renders them
//! all.
//!   cargo test --release -p ui --test corpus -- --ignored --nocapture

use std::path::Path;

use ui::{export, file, render};

fn fnv(t: &str) -> u64 {
    t.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Load, render and export: the hashes the Batch 5 build recorded
/// (docs/batch5/identity/final/corpus-hashes-b5.tsv, its absolute paths cut
/// to the repository's). What saving writes: the build before format 11
/// (docs/tempo/corpus-saved.tsv).
#[test]
#[ignore = "renders 308 files: run with --release --ignored"]
fn every_old_file_loads_renders_and_saves_identically() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let recorded = read("docs/batch5/identity/final/corpus-hashes-b5.tsv");
    let saved = read("docs/tempo/corpus-saved.tsv");
    let saved: std::collections::HashMap<&str, &str> = saved.lines().filter_map(|l| l.split_once('\t')).collect();
    let (mut n, mut bad, mut v11) = (0, Vec::new(), 0);
    for line in recorded.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let rel = &f[0][f[0].find("/docs/").expect("a path in docs") + 1..];
        let p = match file::load(&root.join(rel)) {
            Ok(p) => p,
            Err(e) => {
                bad.push(format!("{rel}: {e}"));
                continue;
            }
        };
        let secs = p.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / p.bpm as f64 + 1.0;
        let r = render::hash(&render::render(&p, secs.min(60.0)));
        let (x, ch) = export::render_channels(&p);
        let got = [format!("{r:#018x}"), format!("{:#018x}", render::hash(&x)), ch.to_string()];
        if got[..] != f[1..4] {
            bad.push(format!("{rel}: {got:?}, recorded {:?}", &f[1..4]));
        }
        let text = file::to_string(&p);
        v11 += text.contains("\"version\": 11") as usize;
        if saved.get(rel).copied() != Some(format!("{:#018x}", fnv(&text)).as_str()) {
            bad.push(format!("{rel}: saved differently"));
        }
        n += 1;
    }
    println!("{n} files loaded, {} differ, {v11} saved as version 11", bad.len());
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert_eq!((n, saved.len(), v11), (308, 308, 0));
}
