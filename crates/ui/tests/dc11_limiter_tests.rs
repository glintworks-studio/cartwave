//! DC11, the Limiter on real songs: on Main, after the whole mix (where the
//! manual's 29.24 says it belongs), the corpus's loudest songs never come
//! out above its ceiling, at gentle and at brutal settings.
//!   cargo test -p ui --test dc11_limiter_tests -- --nocapture
//! Every test runs in the normal suite, sized for the debug gate. The survey
//! ranks every project file by loudness (how the songs below were chosen);
//! `DC11_WAV_DIR=<dir>` with `listening_pair` writes the before/after WAV
//! pair (without it, that test does nothing).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::fx::{limiter, Chain, Device, DeviceCtl, FxKind};
use ui::file::{self, Project};
use ui::offline::{self, Mix, Span, Start, Stop};
use ui::render::SAMPLE_RATE;

/// The loudest songs of the corpus by RMS over their first 30 s, at their
/// own Main level (the survey below, at 30 s; copies of one song in several
/// format folders counted once): −6.5, −16.2, −17.6, −17.8, −18.2 and
/// −18.3 dB RMS. The last is panned (stereo).
const LOUDEST: &[&str] = &[
    "docs/batch4a/songs/stress64.chipdaw",
    "docs/songs/scale_test.chipdaw",
    "docs/songs/v9/v9_studio_presets.chipdaw",
    "docs/songs/v8/v8_studio_unison.chipdaw",
    "docs/songs/v13/v7_studio_demo.cartwave",
    "docs/songs/v8/v8_studio_unison_panned.chipdaw",
];
/// The listening pair's song: the loudest that is music, not a stress test.
const LISTEN: &str = "docs/songs/v13/v7_studio_demo.cartwave";
/// Seconds of each loud song the corpus test renders.
const CORPUS_SECS: f64 = 10.0;
/// Seconds of each project file the survey renders by default.
const SURVEY_SECS: f64 = 1.0;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `secs` of `p` from the start, stereo interleaved, Main at 0 dB (so the
/// Limiter's output is what comes out), with a Limiter on Main if given
/// (ceiling dB, gain dB, release ms).
fn render(p: &Project, secs: f64, lim: Option<(f32, f32, f32)>) -> Vec<f32> {
    let mut p = p.clone();
    p.master_db = 0.0;
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(&p, SAMPLE_RATE, &heard, false);
    if let Some((c, g, r)) = lim {
        let ctl = Arc::new(DeviceCtl::new(FxKind::Limiter));
        ctl.set_param(limiter::CEILING, c);
        ctl.set_param(limiter::GAIN, g);
        ctl.set_param(limiter::RELEASE, r);
        let rate = SAMPLE_RATE as f64;
        m.set_main_fx(Some(Box::new(Chain::new(vec![Device::new(1, FxKind::Limiter, ctl, rate)], rate))));
    }
    Start { loop_end: Some(p.loop_end_ticks as f64), ..Default::default() }.play(&mut m.player);
    let frames = (secs * SAMPLE_RATE as f64) as usize;
    offline::console_engine(&p, &mut m, &snap, frames, None);
    offline::render(&mut Mix(&mut m, &snap), Span { frames, block: 512, channels: 2, stop: Stop::Never })
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0f32, |m, v| m.max(v.abs()))
}

fn rms(x: &[f32]) -> f32 {
    ((x.iter().map(|v| (*v as f64) * (*v as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt()) as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-12).log10()
}

fn load(rel: &str) -> Project {
    file::load(&root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The ticket's corpus test: each of the loudest songs through a Limiter on
/// Main at four settings, from the default to +24 dB into −12 dB with the
/// fastest release: no sample above the ceiling. `CORPUS_SECS` of each song
/// (first built at 20 s, ignored; cut so the debug gate runs it).
#[test]
fn loudest_songs_never_go_above_the_ceiling() {
    assert!(!LOUDEST.is_empty());
    let settings = [(-1.0, 0.0, 100.0), (-6.0, 12.0, 10.0), (0.0, 24.0, 1000.0), (-12.0, 24.0, 10.0)];
    for rel in LOUDEST {
        let p = load(rel);
        let dry = render(&p, CORPUS_SECS, None);
        for (c, g, r) in settings {
            let wet = render(&p, CORPUS_SECS, Some((c, g, r)));
            let ceil = chip::auto::db_to_gain(c);
            let pk = peak(&wet);
            println!("{rel}: dry peak {:.2} dB, rms {:.2} dB → ceiling {c} dB, gain {g} dB, release {r} ms: peak {:.4} dB ({pk}), rms {:.2} dB", db(peak(&dry)), db(rms(&dry)), db(pk), db(rms(&wet)));
            assert!(pk <= ceil, "{rel}: peak {pk} over the ceiling {ceil} ({c} dB)");
            assert!(wet.iter().all(|v| v.is_finite()));
        }
    }
}

/// Quick: the loudest song's first two seconds, slammed.
#[test]
fn the_loudest_song_slammed_stays_under() {
    let Some(rel) = LOUDEST.first() else { return };
    let p = load(rel);
    let wet = render(&p, 2.0, Some((-3.0, 24.0, 10.0)));
    assert!(peak(&wet) <= chip::auto::db_to_gain(-3.0));
}

/// Every project file, ranked by RMS over its first `SURVEY_SECS` (at its
/// own Main level, as it plays), one copy per song name: how `LOUDEST` was
/// chosen (at 30 s, with `DC11_SURVEY_SECS=30`). It checks that every song in `LOUDEST` is still
/// a project file that loads, so the list can't go stale.
#[test]
fn survey_loudest() {
    let secs = std::env::var("DC11_SURVEY_SECS").ok().and_then(|s| s.parse().ok()).unwrap_or(SURVEY_SECS);
    let root = root();
    let mut rows = Vec::new();
    let mut dirs = vec![root.clone()];
    let mut files = Vec::new();
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() {
                if !name.starts_with('.') && !name.starts_with("target") {
                    dirs.push(p);
                }
            } else if p.extension().is_some_and(|x| file::EXTENSIONS.iter().any(|e| x == *e)) {
                files.push(p);
            }
        }
    }
    // One copy of each song (the same name in several format folders is one
    // song): `LOUDEST`'s own paths first, then the rest in path order.
    files.sort();
    let mut order: Vec<PathBuf> = LOUDEST.iter().map(|r| root.join(r)).collect();
    order.extend(files);
    let mut seen = std::collections::HashSet::new();
    for f in order {
        if !seen.insert(f.file_stem().unwrap().to_os_string()) {
            continue;
        }
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let Ok(p) = file::load(&f) else { continue };
        let x = ui::render::render(&p, secs);
        rows.push((rms(&x), peak(&x), rel));
    }
    for want in LOUDEST {
        assert!(rows.iter().any(|r| r.2 == *want), "{want}: not a project file that loads");
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (r, p, rel) in rows.iter().take(20) {
        println!("{:7.2} dB rms {:7.2} dB peak  {rel}", db(*r), db(*p));
    }
}

/// The listening pair: the loudest song as it is, and with the Limiter on
/// Main, as `<dir>/<name>-before.wav` / `-after.wav` (16-bit stereo). Without
/// `DC11_WAV_DIR` it writes nothing and returns at once.
#[test]
fn listening_pair() {
    let Ok(dir) = std::env::var("DC11_WAV_DIR") else { return };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let rel = LISTEN;
    let p = load(rel);
    let secs = 30.0;
    let name = Path::new(rel).file_stem().unwrap().to_string_lossy().to_string();
    let before = render(&p, secs, None);
    ui::export::write_wav_ch(&before, 2, &dir.join(format!("{name}-before.wav"))).unwrap();
    for (tag, s) in [("after-default", (-1.0, 0.0, 100.0)), ("after-plus6", (-1.0, 6.0, 100.0)), ("after-hard", (-1.0, 12.0, 10.0))] {
        let x = render(&p, secs, Some(s));
        println!("{tag}: peak {:.3} dB rms {:.2} dB (before: peak {:.3} dB rms {:.2} dB)", db(peak(&x)), db(rms(&x)), db(peak(&before)), db(rms(&before)));
        ui::export::write_wav_ch(&x, 2, &dir.join(format!("{name}-{tag}.wav"))).unwrap();
    }
}
