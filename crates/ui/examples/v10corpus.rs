//! The migration corpus of format 11 (docs/tempo/SPEC.md, "File format"):
//! docs/songs/v10 and docs/tempo/corpus-saved.tsv (what saving every project
//! file of the repository writes), both written by the build before the
//! format, and docs/songs/v11, by the build that brought it. A file that is
//! there is never written again: it is only hashed. Run as an example of
//! crates/ui, from the repository's root:
//!   cargo run --release -p ui --example v10corpus
use std::path::{Path, PathBuf};

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::{export, file, render};

fn secs(p: &file::Project) -> f64 {
    p.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / p.bpm as f64 + 1.0
}

/// FNV-1a of a file's text.
fn fnv(t: &str) -> u64 {
    t.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3))
}

/// Writes `path` unless it is there.
fn write_new(path: &Path, text: &str) {
    if !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        eprintln!("wrote {}", path.display());
    }
}

/// Every project file under `dir`.
fn projects(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            projects(&p, out);
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(file::is_project_extension) {
            out.push(p);
        }
    }
}

/// `p` as the corpus file `name` of format `version`, and its hashes.
fn put(version: u32, name: &str, p: &file::Project) {
    let path = PathBuf::from(format!("docs/songs/v{version}/{name}.cartwave"));
    let text = file::to_string(p);
    if !path.exists() {
        assert!(text.contains(&format!("\"version\": {version}")), "{name}: not this build's to write");
    }
    write_new(&path, &text);
    let q = file::load(&path).unwrap();
    let r = render::hash(&render::render(&q, secs(&q)));
    let (x, ch) = export::render_channels(&q);
    println!("    (\"{name}\", {r:#018x}, {:#018x}, {ch}),", render::hash(&x));
}

fn load(path: &str) -> file::Project {
    file::load(&Path::new("docs/songs").join(path)).unwrap()
}

fn main() {
    let saved = Path::new("docs/tempo/corpus-saved.tsv");
    if !saved.exists() {
        let mut all = Vec::new();
        projects(Path::new("docs"), &mut all);
        all.sort();
        let line = |p: &PathBuf| match file::load(p) {
            Ok(q) => format!("{}\t{:#018x}\n", p.to_string_lossy().replace('\\', "/"), fnv(&file::to_string(&q))),
            Err(e) => format!("{}\terror\t{e}\n", p.display()),
        };
        write_new(saved, &all.iter().map(line).collect::<String>());
    }
    for name in ["demo_band", "v7_studio_demo", "v8_studio_unison_panned", "v9_vrc6_presets"] {
        put(10, name, &load(&format!("v9/{name}.chipdaw")));
    }
    // Format 10's own feature on locked tracks: a channel control with a
    // curve and a jump, Main's gain, and shown lanes.
    let mut p = load("v9/v9_vrc6_presets.chipdaw");
    let id = p.arrangement.lanes[0].id;
    let a = &mut p.arrangement.automation;
    *a.edit(&(AutoOwner::Track(id), "chip.duty".into())) = Envelope::new(vec![Pt::new(0, 0.0), Pt { t: 3840, v: 3.0, c: 0.4 }, Pt::new(3840, 1.0)]);
    *a.edit(&(AutoOwner::Main, "main.gain".into())) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(7680, -12.5)]);
    a.shown.insert(AutoOwner::Track(id), vec!["chip.duty".into(), "macro.volume".into()]);
    a.shown.insert(AutoOwner::Main, vec!["main.gain".into()]);
    put(10, "v10_locked_automation", &p);
    // ...and on studio tracks: gain and pan (stereo).
    let mut p = load("v9/v8_studio_unison_panned.chipdaw");
    let ids: Vec<u32> = p.arrangement.lanes.iter().map(|l| l.id).collect();
    let a = &mut p.arrangement.automation;
    *a.edit(&(AutoOwner::Track(ids[0]), "track.gain".into())) = Envelope::new(vec![Pt::new(0, -70.0), Pt { t: 1920, v: 0.0, c: -0.6 }, Pt::new(7680, -6.0)]);
    if let Some(id) = ids.get(1) {
        *a.edit(&(AutoOwner::Track(*id), "track.pan".into())) = Envelope::new(vec![Pt::new(0, -50.0), Pt::new(7680, 50.0)]);
    }
    put(10, "v10_studio_automation", &p);

    // Format 11: the tempo, with a ramp, curves and a jump, beside the other
    // automation, on locked and on studio tracks. `bpm` isn't the envelope's.
    let tempo = |p: &mut file::Project, pts: &[Pt]| {
        *p.arrangement.automation.edit(&(AutoOwner::Main, ui::tempo::ID.to_string())) = Envelope::new(pts.to_vec());
    };
    let mut p = load("v10/v10_locked_automation.cartwave");
    tempo(&mut p, &[Pt::new(0, 90.0), Pt { t: 7680, v: 180.0, c: 0.6 }, Pt::new(15360, 70.5), Pt::new(15360, 140.0)]);
    p.arrangement.automation.shown.insert(AutoOwner::Main, vec![ui::tempo::ID.into()]);
    put(11, "v11_tempo_locked", &p);
    let mut p = load("v10/v10_studio_automation.cartwave");
    tempo(&mut p, &[Pt { t: 960, v: 200.25, c: -0.7 }, Pt::new(5760, 48.0), Pt::new(5760, 300.0), Pt::new(9600, 120.0)]);
    put(11, "v11_tempo_studio", &p);
}
