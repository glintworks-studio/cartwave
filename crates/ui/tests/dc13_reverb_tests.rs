//! DC13, the Reverb on a real song: on Main, after the whole mix, at its
//! defaults, the demo song comes out finite and reverberated, and at Mix 0 %
//! bit for bit as without it.
//! The loudness stays the same at any Mix (d-2026-12-10-36).
//!   cargo test -p ui --test dc13_reverb_tests -- --nocapture
//! The owner's listening pack is `examples/dc13_listening.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::fx::{reverb, Chain, Device, DeviceCtl, FxKind};
use ui::file::{self, Project};
use ui::offline::{self, Mix, Span, Start, Stop};
use ui::render::SAMPLE_RATE;

/// The song: the corpus's loudest that is music (DC11's choice), stereo.
const LISTEN: &str = "docs/songs/v13/v7_studio_demo.cartwave";

/// Listening settings: (name, [(param, value)]).
const SETTINGS: &[(&str, &[(usize, f32)])] = &[
    ("default", &[]),
    ("small-room", &[(reverb::SIZE, 15.0), (reverb::DECAY, 0.6), (reverb::PREDELAY, 5.0), (reverb::DAMPING, 30.0), (reverb::MIX, 25.0)]),
    ("hall", &[(reverb::SIZE, 100.0), (reverb::DECAY, 6.0), (reverb::PREDELAY, 40.0), (reverb::DAMPING, 60.0), (reverb::MIX, 40.0)]),
];

/// The loudness test's length (s).
const LOUDNESS_SECS: f64 = 30.0;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(rel: &str) -> Project {
    file::load(&root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn ctl(set: &[(usize, f32)]) -> Arc<DeviceCtl> {
    let c = Arc::new(DeviceCtl::new(FxKind::Reverb));
    for &(i, v) in set {
        c.set_param(i, v);
    }
    c
}

/// `secs` of `p` from the start, stereo interleaved, Main at 0 dB, with a
/// Reverb on Main at `set` if given.
fn render(p: &Project, secs: f64, set: Option<&[(usize, f32)]>) -> Vec<f32> {
    let mut p = p.clone();
    p.master_db = 0.0;
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(&p, SAMPLE_RATE, &heard, false);
    if let Some(set) = set {
        let rate = SAMPLE_RATE as f64;
        m.set_main_fx(Some(Box::new(Chain::new(vec![Device::new(1, FxKind::Reverb, ctl(set), rate)], rate))));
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

/// Integrated loudness (LUFS) of stereo interleaved `x`.
fn lufs(x: &[f32]) -> f64 {
    let mut m = ebur128::EbuR128::new(2, SAMPLE_RATE, ebur128::Mode::I).unwrap();
    m.add_frames_f32(x).unwrap();
    m.loudness_global().unwrap()
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

/// Quick: two seconds of the song, a Reverb on Main at its defaults: the
/// sound changes, stays finite and within 3 dB of the dry peak; at Mix 0 %
/// it is the dry render bit for bit.
#[test]
fn the_demo_song_through_a_reverb_on_main() {
    let p = load(LISTEN);
    let dry = render(&p, 2.0, Some(&[(reverb::MIX, 0.0)]));
    let none = render(&p, 2.0, None);
    assert_eq!(bits(&dry), bits(&none), "Mix 0 %: the dry song, bit for bit");
    let wet = render(&p, 2.0, Some(&[]));
    assert_ne!(bits(&wet), bits(&dry));
    assert!(wet.iter().all(|v| v.is_finite()));
    println!("DC13 song: dry peak {:.2} dB rms {:.2} dB; default reverb peak {:.2} dB rms {:.2} dB", db(peak(&dry)), db(rms(&dry)), db(peak(&wet)), db(rms(&wet)));
    assert!(peak(&wet) <= peak(&dry) * 1.413, "within 3 dB of the dry peak");
}

/// Equal loudness on the song (d-2026-12-10-36): the demo song's first
/// `LOUDNESS_SECS` with a Reverb on Main at each listening setting, at Mix 0,
/// 50 and 100 %: the integrated loudness stays within 1 LU of the dry song.
/// Not ignored (batch 4b review G8): 30 s ten times takes a few seconds in
/// the normal suite (the engine is built optimized there too).
#[test]
fn the_song_keeps_its_loudness_at_any_mix() {
    let p = load(LISTEN);
    let dry = lufs(&render(&p, LOUDNESS_SECS, None));
    for (tag, set) in SETTINGS {
        let mut row = Vec::new();
        for mix in [0.0f32, 50.0, 100.0] {
            let mut s: Vec<(usize, f32)> = set.iter().copied().filter(|&(i, _)| i != reverb::MIX).collect();
            s.push((reverb::MIX, mix));
            row.push(lufs(&render(&p, LOUDNESS_SECS, Some(&s))) - dry);
        }
        println!("DC13 song loudness, {tag}: dry {dry:.2} LUFS; mix 0/50/100 % → {:+.2} / {:+.2} / {:+.2} LU", row[0], row[1], row[2]);
        assert!(row.iter().all(|d| d.abs() <= 1.0), "{tag}: {row:?}");
    }
}
