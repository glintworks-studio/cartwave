//! "Editor = export", bit for bit (T52; phase A spec §7, part 1).
//!
//! For a corpus project with a hardware target: export the NSF as the
//! export dialog does (`nsf::export`, Warn, the checker's song from the
//! project adapter), load the file's bytes into our NSF player on our 6502
//! core and play it on our console (`nsf::render`: INIT, PLAY at every
//! frame tick, each write at its cycle), and compare with the editor's
//! console as the export plays the song (the offline mixdown's player with
//! the engine installed, `offline::console_engine`):
//!
//! - the samples, bit for bit (`f32::to_bits`), over the frames the file
//!   was compiled for (the song and its tail; with the loop on, the intro
//!   and two passes);
//! - each frame's register writes (register, value, order) against the
//!   editor's driver, and their times: the writes' count, their cycles
//!   after the tick summed, the latest, the busiest frame and the
//!   histogram, against the editor's engine (`ConsoleStats`).
//!
//! Both sides are the console's chip output (the Main track and the studio
//! tracks are not in the file: K-10). The output filter is the listener's,
//! the same on both. A console track's fader (K-08, a Mark) is the editor's
//! and not the file's: such a project is compared with its console faders
//! at 0 dB and listed.
//!
//! Projects that can't export are listed with the reason: no hardware
//! target, the compiler refuses the song, over 32 KB. Strict's marks are
//! listed too (Warn exports those projects; they are compared).
//!
//! The default run compares a representative set ([`REPRESENTATIVE`]); the
//! whole corpus (every `.chipdaw` and `.cartwave` under `docs/`):
//!   cargo test --release -p ui --test editor_is_export -- --ignored --nocapture

use std::path::{Path, PathBuf};

use chip::engine6502::console::{ConsoleStats, HIST_STEP, HIST_STEPS};
use chip::engine6502::frame_cycle;
use chip::synth::Synth;
use ui::checker;
use ui::file::{self, Project};
use ui::nsf::{self, Format, Meta, Mode, Refused};
use ui::offline::{self, Span, Start, Stop};

const RATE: u32 = 48_000;
/// The WAV export's block.
const BLOCK: usize = 4096;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn meta() -> Meta {
    Meta { title: "Corpus song".into(), artist: "Cartwave".into(), copyright: "2026".into() }
}

/// Every project file under `docs/` (the corpus: all of the repository's),
/// relative to the repository, sorted.
fn corpus() -> Vec<String> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if matches!(p.extension().and_then(|x| x.to_str()), Some("chipdaw" | "cartwave")) {
                out.push(p);
            }
        }
    }
    let root = root();
    let mut v = Vec::new();
    walk(&root.join("docs"), &mut v);
    let mut v: Vec<String> = v.iter().map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/")).collect();
    v.sort();
    v
}

/// What happened to one project.
#[derive(Debug)]
enum Outcome {
    /// It doesn't load (a finding of its own).
    Load(String),
    NoTarget,
    /// The compiler refuses the song (no export in either mode).
    Refused(String),
    /// Over 32 KB (no export in either mode): bytes over.
    TooBig(usize),
    Compared(Compared),
}

#[derive(Debug)]
struct Compared {
    frames: usize,
    samples: usize,
    looped: bool,
    /// The first sample that differs (bit for bit), if any.
    first_sample: Option<usize>,
    /// The first frame whose writes (register, value, order) differ from
    /// the editor's driver, if any.
    first_frame: Option<usize>,
    /// The write times against the editor's engine; `None`: the same.
    timing: Option<String>,
    /// Frame ticks the editor played the driver's writes (not the engine's).
    editor_driver_frames: u64,
    /// No console notes: the editor's engine isn't installed.
    no_notes: bool,
    /// Console faders not at 0 dB (K-08): compared at 0 dB.
    k08: bool,
    /// Strict's marks (rule ids), if Strict refuses.
    strict: Vec<String>,
}

impl Compared {
    fn identical(&self) -> bool {
        self.first_sample.is_none() && self.first_frame.is_none() && self.timing.is_none()
    }
}

/// The export's start: with the loop on, the whole song, then from its end
/// back to the loop's start (`nsf::loop_end_of`, EX2); else one pass past the end.
fn start_for(p: &Project) -> Start {
    if p.loop_on && p.loop_start_ticks < p.loop_end_ticks {
        Start { loop_start: Some(p.loop_start_ticks as f64), loop_end: Some(ui::nsf::loop_end_of(p) as f64), seek: None }
    } else {
        Start { loop_end: Some(ui::NO_LOOP_TICKS), ..Default::default() }
    }
}

/// The write-time statistics of `frames`, as `ConsoleStats` counts them.
fn stats_of(frames: &[Vec<(u32, u16, u8)>]) -> ConsoleStats {
    let mut s = ConsoleStats::default();
    for f in frames {
        s.peak_writes = s.peak_writes.max(f.len() as u32);
        for &(off, _, _) in f {
            s.max_offset = s.max_offset.max(off);
            s.writes += 1;
            s.offset_sum += off as u64;
            s.hist[((off / HIST_STEP) as usize).min(HIST_STEPS - 1)] += 1;
        }
    }
    s
}

fn compare(rel: &str) -> Outcome {
    let p = match file::load(&root().join(rel)) {
        Ok(p) => p,
        Err(e) => return Outcome::Load(e.to_string()),
    };
    if p.target == ui::target::Target::None {
        return Outcome::NoTarget;
    }
    let b = match nsf::build(&p) {
        Ok(b) => b,
        Err(Refused::Unsupported(w)) => return Outcome::Refused(w.to_string()),
        Err(e) => return Outcome::Refused(format!("{e:?}")),
    };
    if b.over > 0 {
        return Outcome::TooBig(b.over);
    }
    // The file, as the export dialog writes it (Warn), and Strict's marks.
    let x = match nsf::export(&p, &meta(), Format::Nsf, Mode::Warn, checker::adapter::project_song(&p)) {
        Ok(x) => x,
        Err(e) => return Outcome::Refused(format!("export: {e:?}")),
    };
    assert_eq!(x.bytes, nsf::write_nsf(&b.image, &meta()), "{rel}: the export is the build's image");
    let strict = if x.report.strict_refuses() { x.marks.iter().map(|f| format!("{:?}", f.rule)).collect() } else { Vec::new() };

    // The samples covering the compiled frames' ticks (the last tick's
    // writes need not land before the end).
    let samples = (frame_cycle(b.frames.saturating_sub(1)) as f64 / chip::tables::CPU_HZ_NTSC * RATE as f64) as usize;

    // The editor: the console as the export plays it, through the engine.
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(&p, RATE, &heard, true);
    let k08 = p.arrangement.gains(p.target).iter().any(|&g| g != 1.0);
    if k08 {
        m.player.synth.set_gains([1.0; 8]);
    }
    start_for(&p).play(&mut m.player);
    assert_eq!(m.player.next_tick_cycle(), 0, "{rel}: the first tick is at cycle 0, as the file's frame 0");
    let installed = offline::console_engine(&p, &mut m, &snap, samples, None);
    let no_notes = snap.view().lanes.iter().all(|l| l.is_empty());
    assert_eq!(installed, !no_notes, "{rel}: the engine plays every song with console notes");
    let editor = offline::render(&mut offline::Console(&mut m.player, &snap), Span { frames: samples, block: BLOCK, channels: 1, stop: Stop::Never });
    let est = m.player.console.as_ref().map(|c| c.stats);

    // The file, on our console.
    let mut synth = Synth::new(RATE as f64);
    synth.set_filter(p.filter);
    let r = nsf::render(&x.bytes, &mut synth, samples, BLOCK).unwrap_or_else(|e| panic!("{rel}: the file doesn't play: {e}"));

    let first_sample = editor.iter().zip(&r.samples).position(|(a, b)| a.to_bits() != b.to_bits());
    let first_frame = r.frames.iter().zip(&b.driver).position(|(f, d)| f.iter().map(|w| (w.1, w.2)).ne(d.iter().copied()));
    let timing = est.and_then(|e| {
        let f = stats_of(&r.frames);
        let key = |s: &ConsoleStats| (s.writes, s.offset_sum, s.max_offset, s.peak_writes, s.hist);
        (key(&e) != key(&f)).then(|| {
            format!("editor {} writes, offsets sum {}, latest {}, busiest {}; file {}, {}, {}, {}", e.writes, e.offset_sum, e.max_offset, e.peak_writes, f.writes, f.offset_sum, f.max_offset, f.peak_writes)
        })
    });
    Outcome::Compared(Compared {
        frames: r.frames.len(),
        samples,
        looped: b.loop_from.is_some(),
        first_sample,
        first_frame,
        timing,
        editor_driver_frames: est.map_or(0, |e| e.driver_frames),
        no_notes,
        k08,
        strict,
    })
}

/// Compares `songs`, prints one line each and a summary; fails on any
/// difference or any project that can't be compared for a reason not
/// listed above (a load error, the file not playing).
fn sweep(songs: &[String]) {
    let t0 = std::time::Instant::now();
    let (mut compared, mut identical, mut cant, mut differ) = (0, 0, Vec::new(), Vec::new());
    let mut no_target = 0;
    for rel in songs {
        let t = std::time::Instant::now();
        let o = compare(rel);
        let ms = t.elapsed().as_millis();
        match &o {
            Outcome::Compared(c) => {
                compared += 1;
                let mut notes = Vec::new();
                if c.looped {
                    notes.push("looped".to_string());
                }
                if c.no_notes {
                    notes.push("no console notes".into());
                }
                if c.k08 {
                    notes.push("K-08 faders, compared at 0 dB".into());
                }
                if c.editor_driver_frames > 0 {
                    notes.push(format!("editor: {} driver frames", c.editor_driver_frames));
                }
                if !c.strict.is_empty() {
                    notes.push(format!("Strict refuses: {}", c.strict.join(" ")));
                }
                if c.identical() {
                    identical += 1;
                    println!("SAME\t{rel}\t{} frames\t{} samples\t{ms} ms\t{}", c.frames, c.samples, notes.join("; "));
                } else {
                    println!("DIFF\t{rel}\t{} frames\t{} samples\t{ms} ms\tfirst sample {:?}, first frame {:?}, timing {:?}\t{}", c.frames, c.samples, c.first_sample, c.first_frame, c.timing, notes.join("; "));
                    differ.push(rel.clone());
                }
            }
            Outcome::NoTarget => {
                no_target += 1;
                println!("NO-TARGET\t{rel}");
            }
            Outcome::Refused(w) => {
                println!("REFUSED\t{rel}\t{w}");
                cant.push(format!("{rel}: {w}"));
            }
            Outcome::TooBig(over) => {
                println!("TOO-BIG\t{rel}\t{over} bytes over");
                cant.push(format!("{rel}: {over} bytes over 32 KB"));
            }
            Outcome::Load(e) => {
                println!("LOAD\t{rel}\t{e}");
                differ.push(format!("{rel}: doesn't load: {e}"));
            }
        }
    }
    println!(
        "{} projects: {compared} compared, {identical} identical, {} differ; {no_target} without a hardware target; {} can't export; {:.1} s",
        songs.len(),
        differ.len(),
        cant.len(),
        t0.elapsed().as_secs_f64()
    );
    assert!(differ.is_empty(), "differ:\n{}", differ.join("\n"));
}

/// Two 2A03 and two VRC6 songs, one with DPCM samples, one looped with its
/// data spilling around the samples (D-03), one locked old file: the kinds
/// the corpus holds, in the time `cargo test` has.
const REPRESENTATIVE: [&str; 6] = [
    "docs/songs/v6/layout_0.chipdaw",
    "docs/batch4a/perf/piano_bench.chipdaw",
    "docs/batch4a/suites/old/design/dp01_tapped.chipdaw",
    "docs/songs/v6/layout_3.chipdaw",
    "docs/songs/v9/scale_test.chipdaw",
    "docs/batch4a/suites/b4a/b405_locked.chipdaw",
];

#[test]
fn representative_projects_play_the_same_samples_through_the_nsf() {
    sweep(&REPRESENTATIVE.map(String::from));
}

#[test]
#[ignore = "the whole corpus: run with --release --ignored"]
fn every_corpus_project_plays_the_same_samples_through_the_nsf() {
    let all = corpus();
    assert!(all.len() >= 300, "{} project files", all.len());
    sweep(&all);
}
