//! Measures the Main level of offline renders against an earlier build (B8,
//! docs/batch5/b8-rebaseline.md).
//!
//! `cargo run --release -p ui --example main_level -- dump <dir>` in the
//! earlier build writes its renders (raw f32) and the hashes of every project
//! file under `docs/` to `<dir>`; `-- compare <dir> [wavs]` in the later build
//! prints Markdown tables of the null tests and of what changed, and with
//! `wavs` writes short before/after WAVs there. `-- rebuild` rebuilds the
//! re-baselined values from the renders at 0 dB.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::game_export::{self as gx, Range};
use ui::state::{db_to_gain, PPQ, TICKS_PER_BAR};
use ui::{export, file, render};

fn docs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")
}

/// What the Main does in a measured render.
#[derive(Clone, Copy)]
enum Main {
    Fader(f32),
    /// An envelope holding this value, with the fader elsewhere.
    Held(f32, f32),
    /// An envelope rising from one value to another over two bars, with the
    /// fader elsewhere.
    Rise(f32, f32, f32),
}

const MAINS: &[(&str, Main)] = &[
    ("fader-0", Main::Fader(0.0)),
    ("fader-6", Main::Fader(-6.0)),
    ("fader-12", Main::Fader(-12.0)),
    ("fader-inf", Main::Fader(f32::NEG_INFINITY)),
    ("env-held-6", Main::Held(-6.0, 0.0)),
    ("env-held-6-fader-12", Main::Held(-6.0, -12.0)),
    ("env-rise-12-0", Main::Rise(-12.0, 0.0, 0.0)),
    ("env-rise-12-0-fader-inf", Main::Rise(-12.0, 0.0, f32::NEG_INFINITY)),
];

fn set(p: &file::Project, m: Main) -> file::Project {
    let mut p = p.clone();
    let env = |p: &mut file::Project, pts| *p.arrangement.automation.edit(&(AutoOwner::Main, "main.gain".into())) = Envelope::new(pts);
    match m {
        Main::Fader(db) => p.master_db = db,
        Main::Held(db, fader) => {
            p.master_db = fader;
            env(&mut p, vec![Pt::new(0, db), Pt::new(64 * TICKS_PER_BAR, db)]);
        }
        Main::Rise(a, b, fader) => {
            p.master_db = fader;
            env(&mut p, vec![Pt::new(0, a), Pt::new(2 * TICKS_PER_BAR, b)]);
        }
    }
    p
}

/// The songs measured: mono (locked tracks), and a panned studio song.
fn songs() -> Vec<(&'static str, file::Project)> {
    ["songs/scale_test.chipdaw", "songs/v8/v8_studio_unison_panned.chipdaw"]
        .into_iter()
        .zip(["mono", "stereo"])
        .map(|(f, name)| {
            let mut p = file::load(&docs().join(f)).unwrap();
            p.loop_start_ticks = 0;
            p.master_db = 0.0;
            p.arrangement.automation = Default::default();
            (name, p)
        })
        .collect()
}

/// (path, samples, channels, rate)
fn renders(p: &file::Project) -> Vec<(&'static str, Vec<f32>, usize, u32)> {
    let (wav, ch) = export::render_channels(p);
    let (game, l) = gx::render(p, 44_100, 0, Range::Song, 1, None).unwrap();
    vec![
        ("render", render::render(p, 4.0), 1, 48_000),
        ("export", wav, ch as usize, 48_000),
        ("game", game, l.channels as usize, 44_100),
    ]
}

fn project_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            project_files(&p, out);
        } else if p.extension().is_some_and(|x| x == file::EXTENSION || x == file::LEGACY_EXTENSION) {
            out.push(p);
        }
    }
}

/// Every project file under `docs/`: (Main dB, Main envelope, hashes).
fn corpus() -> BTreeMap<String, (f32, bool, [u64; 3])> {
    let mut files = Vec::new();
    project_files(&docs(), &mut files);
    files
        .into_iter()
        .map(|f| {
            let name = f.strip_prefix(docs()).unwrap().to_string_lossy().replace('\\', "/");
            let p = file::load(&f).unwrap_or_else(|e| panic!("{name}: {e}"));
            let env = p.arrangement.automation.envs.keys().any(|k| k.0 == AutoOwner::Main && k.1 == "main.gain");
            let secs = p.loop_end_ticks as f64 / PPQ as f64 * 60.0 / p.bpm as f64 + 1.0;
            let game = gx::render(&p, 44_100, 0, Range::Song, 1, None).map(|g| render::hash(&g.0)).unwrap_or(0);
            let h = [render::hash(&render::render(&p, secs.min(60.0))), render::hash(&export::render_channels(&p).0), game];
            (name, (p.master_db, env, h))
        })
        .collect()
}

fn bytes(x: &[f32]) -> Vec<u8> {
    x.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn floats(b: &[u8]) -> Vec<f32> {
    b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect()
}

/// The largest |x - y| as dBFS (`exact`: every sample equal).
fn residual(x: &[f32], y: &[f32]) -> String {
    let m = x.iter().zip(y).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    if m == 0.0 { "exact".into() } else { format!("{:.1} dBFS", 20.0 * m.log10()) }
}

/// The first and last frames at which two renders differ.
fn span(x: &[f32], y: &[f32], ch: usize) -> String {
    let d: Vec<usize> = (0..x.len()).filter(|&i| x[i].to_bits() != y[i].to_bits()).map(|i| i / ch).collect();
    match (d.first(), d.last()) {
        (Some(a), Some(b)) => format!("{a}..={b}"),
        _ => "none".into(),
    }
}

fn dump(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for (song, p) in songs() {
        for &(name, m) in MAINS {
            for (path, x, _, _) in renders(&set(&p, m)) {
                std::fs::write(dir.join(format!("{song}.{name}.{path}.f32")), bytes(&x)).unwrap();
            }
        }
    }
    let text: String = corpus().iter().map(|(f, (db, env, h))| format!("{f}\t{db}\t{env}\t{:016x}\t{:016x}\t{:016x}\n", h[0], h[1], h[2])).collect();
    std::fs::write(dir.join("corpus.tsv"), &text).unwrap();
    println!("{} project files, {} renders", text.lines().count(), songs().len() * MAINS.len() * 3);
}

fn compare(dir: &Path, wavs: Option<&Path>) {
    println!("## Null tests\n\n`residual`: the largest |render - gain x unity render|, the gain being the Main level (for an envelope: what the envelope is at that moment; the rise is checked below). `changed`: the first and last frames that differ from the earlier build.\n");
    println!("| song | Main | path | residual, earlier build | residual, this build | changed | at 0 dB identical |\n|---|---|---|---|---|---|---|");
    for (song, p) in songs() {
        let unity = renders(&p);
        for &(name, m) in MAINS {
            let held = match m {
                Main::Fader(db) => Some(db_to_gain(db)),
                Main::Held(db, _) => Some(chip::auto::db_to_gain(db)),
                Main::Rise(..) => None,
            };
            for ((path, u, ch, rate), (_, x, _, _)) in unity.iter().zip(renders(&set(&p, m))) {
                let old = floats(&std::fs::read(dir.join(format!("{song}.{name}.{path}.f32"))).unwrap());
                assert_eq!(old.len(), x.len(), "{song} {name} {path}");
                assert!(u.iter().any(|v| v.abs() > 1e-3), "{song} {path} is silent");
                let (a, b) = match held {
                    Some(g) => {
                        let want: Vec<f32> = u.iter().map(|v| v * g).collect();
                        (residual(&old, &want), residual(&x, &want))
                    }
                    None => ("see below".into(), "see below".into()),
                };
                let same = if matches!(m, Main::Fader(0.0)) { if old == x { "yes" } else { "NO" } } else { "-" };
                println!("| {song} | {name} | {path} | {a} | {b} | {} | {same} |", span(&old, &x, *ch));
                if let Main::Rise(from, to, _) = m {
                    rise(&old, &x, u, *ch, *rate, p.bpm as f64, from, to, &format!("{song} {name} {path}"));
                }
                if let (Some(w), "export", Main::Fader(f)) = (wavs, *path, m) {
                    if f != 0.0 {
                        std::fs::create_dir_all(w).unwrap();
                        let n = (*rate as usize / 2).min(x.len() / ch) * ch;
                        export::write_wav_ch(&old[..n], *ch as u16, &w.join(format!("{song}_{name}_before.wav"))).unwrap();
                        export::write_wav_ch(&x[..n], *ch as u16, &w.join(format!("{song}_{name}_after.wav"))).unwrap();
                    }
                }
            }
        }
    }
    let old: BTreeMap<String, String> = std::fs::read_to_string(dir.join("corpus.tsv"))
        .unwrap()
        .lines()
        .map(|l| l.split_once('\t').map(|(a, b)| (a.into(), b.into())).unwrap())
        .collect();
    let now = corpus();
    let (mut unity, mut unity_same) = (0, 0);
    let mut changed = Vec::new();
    for (f, (db, env, h)) in &now {
        let was: Vec<&str> = old[f].split('\t').collect();
        let same = was[2..5] == h.map(|v| format!("{v:016x}")).each_ref().map(|s| s.as_str());
        if *db == 0.0 && !env {
            unity += 1;
            unity_same += same as usize;
        }
        if !same {
            changed.push(format!("| {f} | {db} | {env} | {} | {} | {} |", was[2], was[3], was[4]));
            changed.push(format!("| ^ now | | | {:016x} | {:016x} | {:016x} |", h[0], h[1], h[2]));
        }
    }
    println!("\n## Project files\n\n{} files; {unity} with the Main at 0 dB and no Main envelope, {unity_same} of them identical (render, export, game export).\n", now.len());
    println!("| file | Main dB | Main envelope | render | export | game export |\n|---|---|---|---|---|---|");
    for l in changed {
        println!("{l}");
    }
}

/// A rising envelope: the gain heard (render / unity) against the drawn line.
/// The gain steps at each frame tick and ramps over a quarter frame, so it
/// lags the line by at most about 21 ms.
#[allow(clippy::too_many_arguments)]
fn rise(old: &[f32], x: &[f32], u: &[f32], ch: usize, rate: u32, bpm: f64, from: f32, to: f32, what: &str) {
    let line = |i: usize| {
        let t = (i / ch) as f64 / rate as f64 * bpm / 60.0 * PPQ as f64;
        from + (to - from) * (t / (2 * TICKS_PER_BAR) as f64).min(1.0) as f32
    };
    let dev = |y: &[f32], r: std::ops::Range<usize>| {
        r.filter(|&i| u[i].abs() > 0.01 && y[i] != 0.0)
            .map(|i| (20.0 * (y[i] / u[i]).abs().log10() - line(i)).abs())
            .fold(0f32, f32::max)
    };
    let ramp = (rate / 240) as usize * ch;
    let g0 = chip::auto::db_to_gain(from);
    let n = x.len().min(rate as usize * 2 * ch);
    let start = (0..ramp).all(|i| (u[i] * g0).to_bits() == x[i].to_bits());
    println!(
        "| | ^ rise | {what} | first ramp off the line by {:.3} dB, after it {:.3} dB | {:.3} dB, {:.3} dB; first ramp exactly {from} dB: {start} | after it identical to the earlier build: {} | - |",
        dev(old, 0..ramp),
        dev(old, ramp..n),
        dev(x, 0..ramp),
        dev(x, ramp..n),
        old[ramp..] == x[ramp..]
    );
}

/// The re-baselined values, taken apart: the song's render at 0 dB, times the
/// Main gain throughout, is this build's; the same with only the first
/// block's gain ramped from 0 dB is the earlier build's.
fn rebuild() {
    println!("\n## The five values rebuilt from the render at 0 dB\n");
    println!("| value | Main | first block | with the ramp from 0 dB (earlier) | with the gain throughout | this build | frames that change |\n|---|---|---|---|---|---|---|");
    for (dir, v) in [("v7", "7 -> 8"), ("v8", "8 -> 9")] {
        let p = file::load(&docs().join(format!("songs/{dir}/v7_studio_showcase.chipdaw"))).unwrap();
        let secs = p.loop_end_ticks as f64 / PPQ as f64 * 60.0 / p.bpm as f64 + 1.0;
        let secs = secs.min(60.0);
        let mut u = p.clone();
        u.master_db = 0.0;
        rebuilt(&format!("{v} render"), &p, &render::render(&p, secs), &render::render(&u, secs), 1, 512);
        rebuilt(&format!("{v} export"), &p, &export::render(&p), &export::render(&u), 1, 4096);
        if dir == "v7" {
            let pan = |p: &mut file::Project| {
                for (l, pan) in p.arrangement.lanes.iter_mut().zip([-30i8, 30, 0, 15, -10, -45, 45, 5]) {
                    l.pan = pan;
                }
            };
            let (mut p, mut u) = (p.clone(), u.clone());
            pan(&mut p);
            pan(&mut u);
            rebuilt("stereo golden", &p, &export::render_channels(&p).0, &export::render_channels(&u).0, 2, 4096);
        }
    }
}

fn rebuilt(what: &str, p: &file::Project, x: &[f32], u: &[f32], ch: usize, block: usize) {
    let g = db_to_gain(p.master_db);
    let flat: Vec<f32> = u.iter().map(|v| v * g).collect();
    let ramp: Vec<f32> = u
        .iter()
        .enumerate()
        .map(|(i, v)| if i / ch < block { v * (1.0 + (g - 1.0) * (i / ch + 1) as f32 / block as f32) } else { v * g })
        .collect();
    println!(
        "| {what} | {} dB | {block} | {:#018x} | {:#018x} | {:#018x} | {} of {} |",
        p.master_db,
        render::hash(&ramp),
        render::hash(&flat),
        render::hash(x),
        span(&ramp, x, ch),
        x.len() / ch
    );
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    match (a.get(1).map(String::as_str), a.get(2)) {
        (Some("dump"), Some(d)) => dump(Path::new(d)),
        (Some("rebuild"), _) => rebuild(),
        (Some("compare"), Some(d)) => compare(Path::new(d), a.get(3).map(Path::new)),
        _ => panic!("usage: main_level dump <dir> | compare <dir> [wavs] | rebuild"),
    }
}
