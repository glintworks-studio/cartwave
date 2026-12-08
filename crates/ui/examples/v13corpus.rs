//! Writes the demo songs as format 13 (docs/songs/v13, OW1; the owner,
//! d-2026-12-08-9): every version 12 song in docs/songs/v12 opened and saved
//! by this build's own save path (`file::save`), nothing else changed, with
//! its hashes, which must equal the version 12 files' own
//! (docs/songs/v12/HASHES.txt). The older folders stay as they are: they are
//! the migration corpus (old files open forever).
//!
//! `cargo run --release -p ui --example v13corpus`

use ui::{export, file, render};

fn main() {
    let songs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs");
    let out = songs.join("v13");
    std::fs::create_dir_all(&out).unwrap();
    let mut names: Vec<_> = std::fs::read_dir(songs.join("v12")).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == file::EXTENSION)).collect();
    names.sort();
    for path in names {
        let p = file::load(&path).unwrap();
        let name = path.file_stem().unwrap().to_string_lossy().to_string();
        let to = out.join(format!("{name}.{}", file::EXTENSION));
        file::save(&p, &to).unwrap();
        let q = file::load(&to).unwrap();
        let secs = q.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / q.bpm as f64 + 1.0;
        let r = render::hash(&render::render(&q, secs));
        let (x, ch) = export::render_channels(&q);
        println!("    (\"{name}\", {r:#018x}, {:#018x}, {ch}),", render::hash(&x));
    }
}
