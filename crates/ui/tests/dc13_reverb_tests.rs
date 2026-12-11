//! DC13, the Reverb on a real song: on Main, after the whole mix, at its
//! defaults, the demo song comes out finite and reverberated, and at Mix 0 %
//! bit for bit as without it.
//!   cargo test --release -p ui --test dc13_reverb_tests -- --include-ignored --nocapture
//! `DC13_WAV_DIR=<dir>` with the ignored `listening_pack` writes the WAVs
//! the owner listens to (the song dry and at three settings, and a
//! noise-burst pattern through the same settings).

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

/// Equal loudness on the song (d-2026-12-10-36): 30 s of the demo song with
/// a Reverb on Main at each listening setting, at Mix 0, 50 and 100 %: the
/// integrated loudness, as the report gives it.
#[test]
#[ignore = "renders 30 s of the song 10 times: run with --release --include-ignored"]
fn the_song_keeps_its_loudness_at_any_mix() {
    let p = load(LISTEN);
    let dry = lufs(&render(&p, 30.0, None));
    for (tag, set) in SETTINGS {
        let mut row = Vec::new();
        for mix in [0.0f32, 50.0, 100.0] {
            let mut s: Vec<(usize, f32)> = set.iter().copied().filter(|&(i, _)| i != reverb::MIX).collect();
            s.push((reverb::MIX, mix));
            row.push(lufs(&render(&p, 30.0, Some(&s))) - dry);
        }
        println!("DC13 song loudness, {tag}: dry {dry:.2} LUFS; mix 0/50/100 % → {:+.2} / {:+.2} / {:+.2} LU", row[0], row[1], row[2]);
        assert!(row.iter().all(|d| d.abs() <= 1.0), "{tag}: {row:?}");
    }
}

/// A dry noise burst every two seconds (a snare-like hit), stereo.
fn bursts(secs: f64) -> (Vec<f32>, Vec<f32>) {
    let n = (secs * SAMPLE_RATE as f64) as usize;
    let mut x = 0x5eed_u32;
    let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
    let every = 2 * SAMPLE_RATE as usize;
    for i in 0..n {
        let k = i % every;
        if k < 4_000 {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let v = ((x >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0) * 0.5 * (1.0 - k as f32 / 4_000.0).powi(3);
            l[i] = v;
            r[i] = v;
        }
    }
    (l, r)
}

/// The listening pack: the song dry and through each setting (30 s), and
/// the bursts dry and through each setting (12 s), as 16-bit stereo WAVs.
#[test]
#[ignore = "writes WAV files: set DC13_WAV_DIR"]
fn listening_pack() {
    let Ok(dir) = std::env::var("DC13_WAV_DIR") else { return };
    let dir = PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = load(LISTEN);
    let name = Path::new(LISTEN).file_stem().unwrap().to_string_lossy().to_string();
    let dry = render(&p, 30.0, None);
    println!("song dry: peak {:.2} dB rms {:.2} dB", db(peak(&dry)), db(rms(&dry)));
    ui::export::write_wav_ch(&dry, 2, &dir.join(format!("{name}-dry.wav"))).unwrap();
    for (tag, set) in SETTINGS {
        let x = render(&p, 30.0, Some(set));
        println!("song {tag}: peak {:.2} dB rms {:.2} dB", db(peak(&x)), db(rms(&x)));
        ui::export::write_wav_ch(&x, 2, &dir.join(format!("{name}-{tag}.wav"))).unwrap();
    }
    let (l0, r0) = bursts(12.0);
    let inter = |l: &[f32], r: &[f32]| l.iter().zip(r).flat_map(|(a, b)| [*a, *b]).collect::<Vec<f32>>();
    ui::export::write_wav_ch(&inter(&l0, &r0), 2, &dir.join("bursts-dry.wav")).unwrap();
    let rate = SAMPLE_RATE as f64;
    for (tag, set) in SETTINGS {
        let mut ch = Chain::new(vec![Device::new(1, FxKind::Reverb, ctl(set), rate)], rate);
        let (mut l, mut r) = (l0.clone(), r0.clone());
        for (k, (a, b)) in l.chunks_mut(512).zip(r.chunks_mut(512)).enumerate() {
            ch.process(a, b, (k * 512) as u64, 0.0);
        }
        let x = inter(&l, &r);
        println!("bursts {tag}: peak {:.2} dB rms {:.2} dB", db(peak(&x)), db(rms(&x)));
        ui::export::write_wav_ch(&x, 2, &dir.join(format!("bursts-{tag}.wav"))).unwrap();
    }
}
