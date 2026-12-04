//! Writes the version 12 corpus (docs/songs/v12, T43): every version 10 and
//! 11 corpus file opened and saved by this build (the hardware target and
//! channels, phase A spec §4), with its hashes, which must equal the
//! version 10 and 11 files' own (docs/songs/v10 and v11, HASHES.txt).
//!
//! `cargo run --release -p ui --example v12corpus`

use ui::{export, file, render};

fn main() {
    let songs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs");
    let out = songs.join("v12");
    std::fs::create_dir_all(&out).unwrap();
    for dir in ["v10", "v11"] {
        let mut names: Vec<_> = std::fs::read_dir(songs.join(dir)).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == file::EXTENSION)).collect();
        names.sort();
        for path in names {
            let p = file::load(&path).unwrap();
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            file::save(&p, &out.join(format!("{name}.{}", file::EXTENSION))).unwrap();
            let q = file::load(&out.join(format!("{name}.{}", file::EXTENSION))).unwrap();
            let secs = q.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / q.bpm as f64 + 1.0;
            let r = render::hash(&render::render(&q, secs));
            let (x, ch) = export::render_channels(&q);
            println!("    (\"{name}\", {r:#018x}, {:#018x}, {ch}),", render::hash(&x));
        }
    }
}
