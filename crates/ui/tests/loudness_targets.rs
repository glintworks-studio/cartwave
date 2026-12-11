//! XP4 (batch 7, export polish): every project file of the repository (the
//! corpus) exported at each loudness target of the export dialog, read back
//! from the WAV it wrote and measured (EBU R128 integrated loudness and true
//! peak, `game_export::measure_played`):
//!   Game −16 LUFS, Streaming −14 LUFS, Broadcast −23 LUFS, each with a
//!   −1 dBTP ceiling.
//! Each must land within 0.5 LU of its target with a true peak at or under
//! −1.0 dBTP, or be "capped" (owner, d-2026-12-10-44): the limiter at its
//! most (`loudness::MAX_LIMIT_DB`) and no further, short of the target by
//! more than the tolerance, measuring what the export says it reached, and
//! the export's result line saying the target wasn't reached. On the song
//! (the Song range: start to the last clip plus the release tail) and
//! across the loop (the Loop range: the loop played over
//! and over, so the peak at the seam where it wraps counts, and the single
//! file, intro then loop, for the peak at the join). A console project is
//! exported from both sides of the Studio | NES switch, as the dialog can
//! (`side::audio_export`); a project with no console from Studio only.
//!
//! Live's Export Audio/Video has no loudness target: its Normalize option is
//! one gain that brings the highest sample peak to full scale. This is ours.
//!
//! A silent song (no integrated loudness) has nothing to normalize. The
//! silent song and side pairs of the default set are pinned (`SILENT`): a
//! render that goes silent fails. The true peak is read by two meters with
//! different interpolators: ebur128's (`measure_played`, calibrated against
//! known signals in `tests/loudness_calibration.rs`) and the limiter's own
//! 4x detector (`loudness::true_peak_db`); both must read -1.0 dBTP or under.
//!
//! Not ignored (owner, d-2026-12-10-31), and kept fast enough for the debug
//! test run: by default it exports four of the current format's demo songs
//! (`DEFAULT_SET`) and the loop that sat right at the tolerance before XP1
//! (`LOOP_EDGE`). The whole corpus (332 files, about 4,000 exports; release
//! only) is one environment variable away:
//!   XP4_ALL=1 cargo test --release -p ui --test loudness_targets -- --nocapture
//! Every line it prints starting `XP4\t` is a table row (song, side, target,
//! range, LUFS, LU off target, true peak, verdict). `XP4_ONLY=<text>` keeps
//! the corpus files whose path contains it; `XP4_THREADS=<n>` sets the
//! workers (default: half the cores, at most 8).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use ui::file;
use ui::parts::Side;
use ui::side;
use ui::target::Target;
use ui::game_export::{self as gx, Control, Loudness, Options, Range, Stems};
use ui::loudness;

const CEILING_DBTP: f64 = -1.0;
const TARGETS: [(&str, f64); 3] = [("Game", -16.0), ("Streaming", -14.0), ("Broadcast", -23.0)];
const LU_TOLERANCE: f64 = 0.5;
/// The loop is measured played over and over for at least this long (and at
/// least twice), so a short loop still has gated blocks and its seam counts.
const LOOP_SECONDS: f64 = 10.0;
/// The default set's songs (the current format's demo songs, `docs/songs/v13/`):
/// the band (both sides), the song that needs the most limiting (its Studio
/// side: 6.0 to 6.5 dB at -14 without the cap), the VRC6 song whose loop
/// missed before XP1, and a Studio-only song (silent on the NES side).
const DEFAULT_SET: [&str; 4] = [
    "docs/songs/v13/demo_band.cartwave",
    "docs/songs/v13/v11_tempo_locked.cartwave",
    "docs/songs/v13/v9_vrc6_presets.cartwave",
    "docs/songs/v13/v7_studio_demo.cartwave",
];
/// XP4's finding 1: a loop whose gain, measured on intro and first pass,
/// left the loop at +0.50 LU (XP1 measures the loop itself).
const LOOP_EDGE: &str = "docs/batch4a/suites/b4a/b407w_unlock.chipdaw";
/// The default set's silent song and side pairs: songs with no console
/// part, on the NES side, which plays only the parts with a console voice
/// (d-2026-12-08-21). Any other silent export fails.
/// The default set's exports the limiter's cap holds short of the target
/// (`loudness::MAX_LIMIT_DB`, owner d-2026-12-10-44): the song that needs
/// the most limiting, at Game and Streaming, on the Studio side only. Its
/// spikes come from Main's fader envelope (a `main.gain` automation), which
/// the Studio side plays; the NES side bypasses the whole of Main
/// (d-2026-12-10-39 (4), XP3), so there it reaches the target with no
/// limiting at all. Any other capped export fails, and so does one of these
/// reaching its target.
const CAPPED: [&str; 4] = [
    "docs/songs/v13/v11_tempo_locked.cartwave studio Game loop",
    "docs/songs/v13/v11_tempo_locked.cartwave studio Game song",
    "docs/songs/v13/v11_tempo_locked.cartwave studio Streaming loop",
    "docs/songs/v13/v11_tempo_locked.cartwave studio Streaming song",
];
const SILENT: [&str; 2] = ["docs/batch4a/suites/b4a/b407w_unlock.chipdaw nes", "docs/songs/v13/v7_studio_demo.cartwave nes"];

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

/// The exported WAV as samples in -1..1 and its loop (frames). Scaled as
/// `game_export::quantize` wrote it (full scale = 2^(bits-1) - 1).
fn read_back(path: &Path) -> (Vec<f32>, Option<(usize, usize)>) {
    let (x, _, bits, lp) = gx::read_wav(&std::fs::read(path).unwrap()).unwrap();
    let scale = 1.0 / ((1u32 << (bits - 1)) - 1) as f32;
    (x.into_iter().map(|v| v as f32 * scale).collect(), lp)
}

/// One measurement: (LUFS, true peak dBTP); LUFS is -inf when silent.
struct Row {
    lufs: f64,
    tp: f64,
    /// What the export said it did (None: silent, nothing to level).
    level: Option<loudness::Outcome>,
    /// The export's result line says the target wasn't reached.
    says_short: bool,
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
    let level = report.level;
    let says_short = report.notes.iter().any(|n| n.contains(&format!(", not {lufs:.1}: more would squash the drums")));
    let (x, lp) = read_back(&dir.join("x.wav"));
    let k = ch as usize;
    match range {
        Range::Loop => {
            let (a, b) = lp.ok_or("the loop export has no smpl loop")?;
            let one = &x[a * k..b * k];
            let frames = (b - a).max(1);
            let reps = ((LOOP_SECONDS * o.rate as f64 / frames as f64).ceil() as usize).max(2);
            let played: Vec<f32> = one.iter().copied().cycle().take(one.len() * reps).collect();
            let l = loudness::integrated(&played, o.rate, ch)?;
            // The true peak of the file as it plays (intro, loop, loop: the
            // join and the seam), by both meters.
            let mut file = x.clone();
            file.extend_from_slice(one);
            file.extend_from_slice(one);
            let (_, tp, _) = gx::measure_played(&file, o.rate, ch)?;
            let own = loudness::true_peak_db(&x, ch, Some((a, b)));
            Ok(Row { lufs: l, tp: tp.max(own), level, says_short })
        }
        _ => {
            let (l, tp, _) = gx::measure_played(&x, o.rate, ch)?;
            Ok(Row { lufs: l, tp: tp.max(loudness::true_peak_db(&x, ch, None)), level, says_short })
        }
    }
}

/// One export's result: (song index, side, target index, range, measurement).
type Export = (usize, &'static str, usize, &'static str, Result<Row, String>);

#[test]
fn corpus_songs_meet_each_loudness_target() {
    let t0 = std::time::Instant::now();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let only = std::env::var("XP4_ONLY").ok();
    let all = std::env::var("XP4_ALL").is_ok_and(|v| v == "1");
    let default_set = only.is_none() && !all;
    let songs: Vec<String> = project_files(&root)
        .into_iter()
        .filter(|s| match &only {
            Some(o) => s.contains(o.as_str()),
            None => all || DEFAULT_SET.contains(&s.as_str()) || s == LOOP_EDGE,
        })
        .collect();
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
                // One task per song, side, target and range, so a long song
                // doesn't hold one worker while the others wait.
                loop {
                    let task = next.fetch_add(1, Ordering::Relaxed);
                    let per_song = 2 * TARGETS.len() * 2;
                    let (i, rest) = (task / per_song, task % per_song);
                    let (k, t, r) = (rest / (TARGETS.len() * 2), rest / 2 % TARGETS.len(), rest % 2);
                    let Some(rel) = songs.get(i) else { break };
                    let p = match file::load(&root.join(rel)) {
                        Ok(p) => p,
                        Err(e) => {
                            if rest == 0 {
                                rows.lock().unwrap().push((i, "-", 0, "load", Err(e)));
                            }
                            continue;
                        }
                    };
                    // A project with no console is exported from Studio only.
                    let (sname, sd) = if k == 0 { ("studio", Side::Studio) } else { ("nes", Side::Nes) };
                    if sd == Side::Nes && p.target == Target::None {
                        continue;
                    }
                    let q = side::project_on(&p, sd);
                    let (name, range) = if r == 0 { ("song", Range::Song) } else { ("loop", Range::Loop) };
                    let res = export_and_measure(&q, range, TARGETS[t].1, &dir);
                    rows.lock().unwrap().push((i, sname, t, name, res));
                }
            });
        }
    });
    let _ = std::fs::remove_dir_all(&tmp);
    let mut rows = rows.into_inner().unwrap();
    rows.sort_by(|a, b| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)));
    let (mut misses, mut silent, mut errors, mut met, mut capped) = (Vec::new(), 0usize, 0usize, 0usize, 0usize);
    let mut capped_rows = std::collections::BTreeSet::new();
    let mut silent_pairs = std::collections::BTreeSet::new();
    println!("XP4\tsong\tside\ttarget\trange\tLUFS\tLU off\tdBTP\tlimited dB\tverdict");
    for (i, sd, t, range, r) in &rows {
        let (tname, want) = TARGETS[*t];
        let label = format!("{tname} {want:.0}");
        let song = format!("{}\t{sd}", songs[*i]);
        match r {
            Err(e) => {
                errors += 1;
                println!("XP4\t{song}\t{label}\t{range}\t\t\t\t\terror: {e}");
                misses.push(format!("{song} {label} {range}: {e}"));
            }
            Ok(m) if !m.lufs.is_finite() => {
                silent += 1;
                silent_pairs.insert(format!("{} {sd}", songs[*i]));
                println!("XP4\t{song}\t{label}\t{range}\t-inf\t\t{:.2}\t\tsilent", m.tp);
            }
            Ok(m) => {
                let off = m.lufs - want;
                let lv = m.level;
                let is_capped = lv.is_some_and(|l| l.capped);
                let limited = lv.map_or(0.0, |l| l.limited_db);
                let mut why = Vec::new();
                if is_capped {
                    // Capped (owner, d-2026-12-10-44): short of the target,
                    // the limiter at its most and no further, the file as
                    // loud as the export says, and the result line says so.
                    let claimed = lv.map_or(f64::NAN, |l| l.lufs);
                    if off > -LU_TOLERANCE {
                        why.push(format!("capped but {off:+.2} LU: within the tolerance"));
                    }
                    if limited > loudness::MAX_LIMIT_DB + 0.05 {
                        why.push(format!("limited {limited:.2} dB, over the cap"));
                    }
                    if (m.lufs - claimed).abs() > 0.1 {
                        why.push(format!("says {claimed:.2} LUFS, measures {:.2}", m.lufs));
                    }
                    if !m.says_short {
                        why.push("the result line doesn't say the target wasn't reached".into());
                    }
                } else if off.abs() > LU_TOLERANCE {
                    why.push(format!("{off:+.2} LU"));
                }
                if m.tp > CEILING_DBTP {
                    why.push(format!("true peak {:+.2} dBTP", m.tp));
                }
                let verdict = match (why.is_empty(), is_capped) {
                    (true, false) => "ok".to_string(),
                    (true, true) => "capped".to_string(),
                    _ => format!("MISS {}", why.join(", ")),
                };
                println!("XP4\t{song}\t{label}\t{range}\t{:.2}\t{off:+.2}\t{:.2}\t{limited:.2}\t{verdict}", m.lufs, m.tp);
                if !why.is_empty() {
                    misses.push(format!("{song} {label} {range}: {}", why.join(", ")));
                } else if is_capped {
                    capped += 1;
                    capped_rows.insert(format!("{} {sd} {tname} {range}", songs[*i]));
                } else {
                    met += 1;
                }
            }
        }
    }
    println!(
        "{} files, {} exports: {met} on target, {capped} capped, {} missed, {silent} silent, {errors} errors, {threads} workers, {:.0} s",
        songs.len(),
        rows.len(),
        misses.len() - errors,
        t0.elapsed().as_secs_f64()
    );
    assert!(misses.is_empty(), "{} exports off target:\n{}", misses.len(), misses.join("\n"));
    assert!(met > 0, "no export measured: every one silent");
    if default_set {
        let pinned: std::collections::BTreeSet<String> = SILENT.iter().map(|s| s.to_string()).collect();
        assert_eq!(silent_pairs, pinned, "the silent song and side pairs changed");
        assert_eq!(silent, SILENT.len() * TARGETS.len() * 2, "every target and range of a silent pair is silent");
        let pinned: std::collections::BTreeSet<String> = CAPPED.iter().map(|s| s.to_string()).collect();
        assert_eq!(capped_rows, pinned, "the exports the limiter's cap holds back changed");
    }
}
