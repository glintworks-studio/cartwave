//! Every project file of the repository (308) against the builds before
//! format 11 (docs/tempo/SPEC.md, "File format"). Ignored: it renders them
//! all.
//!   cargo test --release -p ui --test corpus -- --ignored --nocapture

use std::path::Path;

use ui::{export, file, render};

fn fnv(t: &str) -> u64 {
    t.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// A current file's text (format 12 or 13: the same for these files) as the
/// build before format 11 wrote it: version
/// 10, `profile` for `target`, `lock` for each track's `channel` (phase A
/// spec §4). The pretty-printed layout is the same, so this is exact text.
fn as_v10(v12: &str) -> String {
    let mut out = String::with_capacity(v12.len());
    for line in v12.split_inclusive('\n') {
        let t = line.trim_start();
        let indent = &line[..line.len() - t.len()];
        if line == format!("  \"version\": {},\n", file::VERSION) {
            out.push_str("  \"version\": 10,\n");
        } else if indent == "  " && t.starts_with("\"target\": ") {
            out.push_str(&line.replacen("\"target\"", "\"profile\"", 1));
        } else if indent == "      " && t.starts_with("\"channel\": ") {
            out.push_str(&line.replacen("\"channel\"", "\"lock\"", 1));
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Whether the build before format 12 saved `before_lock` for this file: a
/// version 7–11 file that has one, or a version 1–6 file with a lane whose
/// fader or pan wasn't at 0 dB / centre (`legacy_tracks` made one).
fn had_before_lock(text: &str) -> bool {
    let v: serde_json::Value = serde_json::from_str(text).unwrap();
    if v["version"].as_u64().unwrap_or(0) >= 7 {
        return text.contains("\"before_lock\"");
    }
    v["lanes"].as_array().is_some_and(|lanes| lanes.iter().any(|l| l["pan"].as_i64().is_some_and(|p| p != 0) || l["volume_db"].as_f64().is_some_and(|d| d != 0.0)))
}

/// Load, render and export: the hashes the Batch 5 build recorded
/// (docs/batch5/identity/final/corpus-hashes-b5.tsv, its absolute paths cut
/// to the repository's). What saving writes: the build before format 11
/// (docs/tempo/corpus-saved.tsv), through `as_v10` from format 12. A file
/// whose saved text had `before_lock` saves without it now (format 12 drops
/// it): only those (`had_before_lock`) may differ, and they are counted.
#[test]
#[ignore = "renders 308 files: run with --release --ignored"]
fn every_old_file_loads_renders_and_saves_identically() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let recorded = read("docs/batch5/identity/final/corpus-hashes-b5.tsv");
    let saved = read("docs/tempo/corpus-saved.tsv");
    let saved: std::collections::HashMap<&str, &str> = saved.lines().filter_map(|l| l.split_once('\t')).collect();
    let (mut n, mut bad, mut v11, mut before_lock) = (0, Vec::new(), 0, 0);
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
        assert!(text.contains(&format!("\"version\": {}", file::VERSION)), "{rel}");
        let text = as_v10(&text);
        v11 += text.contains("\"version\": 11") as usize;
        let dropped = had_before_lock(&read(rel));
        before_lock += dropped as usize;
        if saved.get(rel).copied() != Some(format!("{:#018x}", fnv(&text)).as_str()) && !dropped {
            bad.push(format!("{rel}: saved differently"));
        }
        n += 1;
    }
    println!("{n} files loaded, {} differ, {v11} saved as version 11, {before_lock} with a dropped before_lock", bad.len());
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert_eq!((n, saved.len(), v11), (308, 308, 0));
}
