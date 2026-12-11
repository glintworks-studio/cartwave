//! DC13's listening pack for the owner (moved out of the test suite: it
//! writes files, so it is a tool, not a test; batch 4b review G8). The demo
//! song dry and with a Reverb on Main at three settings (30 s), and a dry
//! noise burst every two seconds through the same settings (12 s), as
//! 16-bit stereo WAVs. The measured properties are `tests/dc13_reverb_tests.rs`.
//!
//! usage: cargo run --release -p ui --example dc13_listening -- <out dir>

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
fn main() {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("usage: cargo run --release -p ui --example dc13_listening -- <out dir>");
        std::process::exit(2);
    };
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
