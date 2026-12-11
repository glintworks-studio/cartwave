//! XP4 (batch 7, export polish): every project file of the repository (the
//! corpus) exported at each loudness target of the export dialog, read back
//! from the WAV it wrote and measured (EBU R128 integrated loudness and true
//! peak, `game_export::measure_ch`):
//!   Game −16 LUFS, Streaming −14 LUFS, Broadcast −23 LUFS, each with a
//!   −1 dBTP ceiling.
//! Each must land within 0.5 LU of its target with a true peak at or under
//! −1.0 dBTP, on the song (the Song range: start to the last clip plus the
//! release tail) and across the loop (the Loop range: the loop played over
//! and over, so the peak at the seam where it wraps counts, and the single
//! file, intro then loop, for the peak at the join). A console project is
//! exported from both sides of the Studio | NES switch, as the dialog can
//! (`side::audio_export`); a project with no console from Studio only.
//!
//! Live's Export Audio/Video has no loudness target: its Normalize option is
//! one gain that brings the highest sample peak to full scale. This is ours.
//!
//! A silent song (no integrated loudness) has nothing to normalize and is
//! counted, not failed. Ignored: it renders every project file six times.
//! Every line it prints starting `XP4\t` is a table row (song, side, target,
//! range, LUFS, LU off target, true peak, verdict).
//!   cargo test --release -p ui --test loudness_targets -- --ignored --nocapture
//! `XP4_ONLY=<text>` keeps the files whose path contains it; `XP4_THREADS=<n>`
//! sets the workers (default: half the cores, at most 8).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use ui::file;
use ui::parts::Side;
use ui::side;
use ui::target::Target;
use ui::game_export::{self as gx, Control, Loudness, Options, Range, Stems};

const CEILING_DBTP: f64 = -1.0;
const TARGETS: [(&str, f64); 3] = [("Game", -16.0), ("Streaming", -14.0), ("Broadcast", -23.0)];
const LU_TOLERANCE: f64 = 0.5;
/// The loop is measured played over and over for at least this long (and at
/// least twice), so a short loop still has gated blocks and its seam counts.
const LOOP_SECONDS: f64 = 10.0;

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

/// The exported WAV as samples in -1..1 and its loop (frames).
fn read_back(path: &Path) -> (Vec<f32>, Option<(usize, usize)>) {
    let (x, _, bits, lp) = gx::read_wav(&std::fs::read(path).unwrap()).unwrap();
    let scale = 1.0 / (1u32 << (bits - 1)) as f32;
    (x.into_iter().map(|v| v as f32 * scale).collect(), lp)
}

/// One measurement: (LUFS, true peak dBTP); LUFS is -inf when silent.
struct Row {
    lufs: f64,
    tp: f64,
}

/// Exports `p` once at `lufs` over `range` into `dir` (single WAV only) and
/// measures what it wrote: for the song, the file; for the loop, the loop
/// played over and over (LUFS and true peak) and the whole file (true peak
/// at the intro's join).
fn export_and_measure(p: &file::Project, range: Range, lufs: f64, dir: &Path) -> Result<Row, String> {
    let o = Options {
        range,
        single: true,
        split: false,
        json: false,
        stems: Stems::None,
        loudness: Loudness::Lufs { lufs, ceiling_dbtp: CEILING_DBTP },
        ..Options::default()
    };
    let report = gx::export(p, &o, dir, "x", &Control::default())?;
    let layout = report.layout.ok_or("no layout")?;
    let ch = layout.channels.max(1);
    let (x, lp) = read_back(&dir.join("x.wav"));
    let k = ch as usize;
    let (whole_lufs, whole_tp, _) = gx::measure_ch(&x, o.rate, ch)?;
    match range {
        Range::Loop => {
            let (a, b) = lp.ok_or("the loop export has no smpl loop")?;
            let one = &x[a * k..b * k];
            let frames = (b - a).max(1);
            let reps = ((LOOP_SECONDS * o.rate as f64 / frames as f64).ceil() as usize).max(2);
            let played: Vec<f32> = one.iter().copied().cycle().take(one.len() * reps).collect();
            let (l, tp, _) = gx::measure_ch(&played, o.rate, ch)?;
            Ok(Row { lufs: l, tp: tp.max(whole_tp) })
        }
        _ => Ok(Row { lufs: whole_lufs, tp: whole_tp }),
    }
}

/// One export's result: (song index, side, target index, range, measurement).
type Export = (usize, &'static str, usize, &'static str, Result<Row, String>);

#[test]
#[ignore = "fails until XP1: the loudness stage is one gain (game_export::loudness_gain_ch), cut short by the -1 dBTP ceiling, so loud-peaked songs miss the LUFS target; XP1's true-peak limiter makes it pass. Run: cargo test --release -p ui --test loudness_targets -- --ignored --nocapture"]
fn every_corpus_song_meets_each_loudness_target() {
    let t0 = std::time::Instant::now();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let only = std::env::var("XP4_ONLY").unwrap_or_default();
    let songs: Vec<String> = project_files(&root).into_iter().filter(|s| s.contains(&only)).collect();
    assert!(!songs.is_empty(), "no project files match {only:?}");
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    let threads = std::env::var("XP4_THREADS").ok().and_then(|t| t.parse().ok()).unwrap_or((cores / 2).clamp(1, 8));
    let tmp = std::env::temp_dir().join(format!("cartwave-xp4-{}", std::process::id()));
    let next = AtomicUsize::new(0);
    let rows: Mutex<Vec<Export>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for w in 0..threads {
            let (songs, root, tmp, next, rows) = (&songs, &root, &tmp, &next, &rows);
            s.spawn(move || {
                let dir: PathBuf = tmp.join(w.to_string());
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(rel) = songs.get(i) else { break };
                    let p = match file::load(&root.join(rel)) {
                        Ok(p) => p,
                        Err(e) => {
                            rows.lock().unwrap().push((i, "-", 0, "load", Err(e)));
                            continue;
                        }
                    };
                    let sides: &[(&str, Side)] = if p.target == Target::None { &[("studio", Side::Studio)] } else { &[("nes", Side::Nes), ("studio", Side::Studio)] };
                    for &(sname, sd) in sides {
                        let q = side::project_on(&p, sd);
                        for (t, &(_, lufs)) in TARGETS.iter().enumerate() {
                            for (name, range) in [("song", Range::Song), ("loop", Range::Loop)] {
                                let r = export_and_measure(&q, range, lufs, &dir);
                                rows.lock().unwrap().push((i, sname, t, name, r));
                            }
                        }
                    }
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&tmp);
    let mut rows = rows.into_inner().unwrap();
    rows.sort_by(|a, b| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)));
    let (mut misses, mut silent, mut errors, mut met) = (Vec::new(), 0usize, 0usize, 0usize);
    println!("XP4\tsong\tside\ttarget\trange\tLUFS\tLU off\tdBTP\tverdict");
    for (i, sd, t, range, r) in &rows {
        let (tname, want) = TARGETS[*t];
        let label = format!("{tname} {want:.0}");
        let song = format!("{}\t{sd}", songs[*i]);
        match r {
            Err(e) => {
                errors += 1;
                println!("XP4\t{song}\t{label}\t{range}\t\t\t\terror: {e}");
                misses.push(format!("{song} {label} {range}: {e}"));
            }
            Ok(m) if !m.lufs.is_finite() => {
                silent += 1;
                println!("XP4\t{song}\t{label}\t{range}\t-inf\t\t{:.2}\tsilent", m.tp);
            }
            Ok(m) => {
                let off = m.lufs - want;
                let mut why = Vec::new();
                if off.abs() > LU_TOLERANCE {
                    why.push(format!("{off:+.2} LU"));
                }
                if m.tp > CEILING_DBTP {
                    why.push(format!("true peak {:+.2} dBTP", m.tp));
                }
                let verdict = if why.is_empty() { "ok".to_string() } else { format!("MISS {}", why.join(", ")) };
                println!("XP4\t{song}\t{label}\t{range}\t{:.2}\t{off:+.2}\t{:.2}\t{verdict}", m.lufs, m.tp);
                if why.is_empty() {
                    met += 1;
                } else {
                    misses.push(format!("{song} {label} {range}: {}", why.join(", ")));
                }
            }
        }
    }
    println!(
        "{} files, {} exports: {met} on target, {} missed, {silent} silent, {errors} errors, {threads} workers, {:.0} s",
        songs.len(),
        rows.len(),
        misses.len() - errors,
        t0.elapsed().as_secs_f64()
    );
    assert!(misses.is_empty(), "{} exports off target:\n{}", misses.len(), misses.join("\n"));
}
