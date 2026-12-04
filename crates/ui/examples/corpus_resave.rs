//! Phase A spec §4 step 3 (T43): opens every project of a list, saves each
//! with this build (format 12) into `<out dir>` as `<n>.cartwave`, and
//! writes `<out dir>/list.txt` (the saved files, in the list's order) for
//! `corpus_hashes`, whose output must then equal the originals' line for
//! line apart from the path.
//!
//! `cargo run --release -p ui --example corpus_resave -- <list.txt> <out dir>`

fn main() {
    let mut args = std::env::args().skip(1);
    let list = args.next().expect("usage: corpus_resave <list.txt> <out dir>");
    let out = std::path::PathBuf::from(args.next().expect("usage: corpus_resave <list.txt> <out dir>"));
    std::fs::create_dir_all(&out).unwrap();
    let mut saved = String::new();
    for (i, line) in std::fs::read_to_string(&list).expect("read the list").lines().map(str::trim).filter(|l| !l.is_empty()).enumerate() {
        let to = out.join(format!("{i:03}.{}", ui::file::EXTENSION));
        match ui::file::load(std::path::Path::new(line)).and_then(|p| ui::file::save(&p, &to)) {
            Ok(()) => saved.push_str(&format!("{}\n", to.display())),
            Err(e) => eprintln!("{line}: {e}"),
        }
    }
    std::fs::write(out.join("list.txt"), saved).unwrap();
}
