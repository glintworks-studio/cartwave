//! OW1 (the owner, d-2026-12-08-9): the demo songs as format 13
//! (docs/songs/v13, from docs/songs/v12 by examples/v13corpus.rs). Each is
//! exactly what this build saves for its version 12 song, renders and
//! exports the same, and saves as itself again. The version 12 files stay:
//! they are the migration corpus (and FI-17's song from an older Cartwave).

use ui::{export, file, render};

fn songs() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs")
}

fn names() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(songs().join("v12"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == file::EXTENSION))
        .map(|p| p.file_stem().unwrap().to_string_lossy().to_string())
        .collect();
    v.sort();
    v
}

fn text(dir: &str, name: &str) -> String {
    std::fs::read_to_string(songs().join(dir).join(format!("{name}.{}", file::EXTENSION))).unwrap()
}

fn hashes(p: &file::Project) -> (u64, u64, u16) {
    let secs = p.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / p.bpm as f64 + 1.0;
    let (x, ch) = export::render_channels(p);
    (render::hash(&render::render(p, secs)), render::hash(&x), ch)
}

#[test]
fn every_demo_song_has_a_format_13_copy_saved_by_the_app() {
    let names = names();
    assert_eq!(names.len(), 8, "{names:?}");
    let mut bad = Vec::new();
    for name in &names {
        let old = file::from_str(&text("v12", name)).unwrap();
        let new = text("v13", name);
        assert!(new.contains(&format!("\"version\": {}", file::VERSION_ORIGINALS)), "{name} is a version 13 file");
        if file::to_string(&old) != new {
            bad.push(format!("{name}: not what this build saves for the version 12 song"));
        }
        let p = file::from_str(&new).unwrap();
        if file::to_string(&p) != new {
            bad.push(format!("{name}: saved differently after a reload"));
        }
        let (a, b) = (hashes(&old), hashes(&p));
        println!("{name}: v12 {:#018x} {:#018x} {}, v13 {:#018x} {:#018x} {}", a.0, a.1, a.2, b.0, b.1, b.2);
        if a != b {
            bad.push(format!("{name}: renders {b:x?}, its version 12 song {a:x?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn a_format_13_demo_song_opens_without_asking_for_save_as() {
    for name in names() {
        let (_, v) = file::load_with_version(&songs().join("v13").join(format!("{name}.{}", file::EXTENSION))).unwrap();
        assert!(!file::asks_save_as(v), "{name}: version {v}");
        assert!(file::asks_save_as(file::VERSION_TARGET), "a version 12 song still asks");
    }
}
