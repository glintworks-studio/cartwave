//! Every project file of the repository against its recorded hashes: the
//! 308 of Batch 5 against the builds before format 11 (docs/tempo/SPEC.md,
//! "File format"), and the songs saved since (docs/songs/corpus-since-b5.tsv).
//! A project file listed in neither fails with its name. Ignored: it renders
//! them all.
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

/// Every project file under the repository (`target*` and hidden folders
/// aside), as a path relative to it with `/` separators.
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

/// Load, render and export: the hashes the Batch 5 build recorded
/// (docs/batch5/identity/final/corpus-hashes-b5.tsv, its absolute paths cut
/// to the repository's), and for the songs saved since, the hashes the gates'
/// corpus check recorded (docs/songs/corpus-since-b5.tsv). What saving
/// writes: the build before format 11 (docs/tempo/corpus-saved.tsv), and for
/// the songs since, main's build (the tsv's last column), both through
/// `as_v10` from the current format. A file whose saved text had
/// `before_lock` saves without it now (format 12 drops it): only those
/// (`had_before_lock`) may differ, and they are counted. Every project file
/// in the repository must be in one of the two lists.
#[test]
#[ignore = "renders every project file: run with --release --ignored"]
fn every_old_file_loads_renders_and_saves_identically() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let (b5, since, saved_b5) = (read("docs/batch5/identity/final/corpus-hashes-b5.tsv"), read("docs/songs/corpus-since-b5.tsv"), read("docs/tempo/corpus-saved.tsv"));
    let mut saved: std::collections::HashMap<&str, &str> = saved_b5.lines().filter_map(|l| l.split_once('\t')).collect();
    let n_saved_b5 = saved.len();
    // (path, [render, export, channels])
    let mut recorded: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in b5.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        recorded.push((&f[0][f[0].find("/docs/").expect("a path in docs") + 1..], f[1..4].to_vec()));
    }
    let n_b5 = recorded.len();
    for line in since.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let f: Vec<&str> = line.split('\t').collect();
        assert_eq!(f.len(), 5, "docs/songs/corpus-since-b5.tsv: {line}");
        recorded.push((f[0], f[1..4].to_vec()));
        assert!(saved.insert(f[0], f[4]).is_none(), "{} is listed twice", f[0]);
    }
    let (mut n, mut bad, mut v11, mut before_lock) = (0, Vec::new(), 0, 0);
    let listed: std::collections::HashSet<&str> = recorded.iter().map(|(rel, _)| *rel).collect();
    for rel in project_files(&root) {
        if !listed.contains(rel.as_str()) {
            bad.push(format!("{rel}: no recorded hashes (add it to docs/songs/corpus-since-b5.tsv)"));
        }
    }
    for (rel, want) in &recorded {
        let rel = *rel;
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
        if got[..] != want[..] {
            bad.push(format!("{rel}: {got:?}, recorded {want:?}"));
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
    println!("{n} files loaded ({n_b5} of Batch 5, {} since), {} differ, {v11} saved as version 11, {before_lock} with a dropped before_lock", recorded.len() - n_b5, bad.len());
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert_eq!((n_b5, n_saved_b5, v11), (308, 308, 0));
    assert_eq!((n, saved.len()), (recorded.len(), recorded.len()));
}
