//! The engine (silent: no song) on a real output, asked for a rate, then for
//! 48 kHz, then for the rate again; prints what each stream runs at.
//!
//!   cargo run --release -p engine --example rate_fallback -- [RATE] [DEVICE]
//!
//! A RATE no hardware has (12345) forces the fallback on any output whose
//! driver refuses it. (WASAPI converts, so there the stream opens at RATE.)

use engine::{Engine, EngineConfig};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

fn main() {
    let mut args = std::env::args().skip(1);
    let rate = args.next().and_then(|r| r.parse().ok()).unwrap_or(12_345);
    let device_name = args.next();
    let cfg = |sample_rate| EngineConfig { sample_rate, buffer_frames: Some(512), device_name: device_name.clone() };
    let mut e = Engine::start(cfg(rate));
    let report = |e: &Engine, asked: u32| {
        std::thread::sleep(Duration::from_millis(1500));
        let (f, t) = (e.shared().frames.load(Relaxed), e.now_ns());
        std::thread::sleep(Duration::from_secs(2));
        let hz = (e.shared().frames.load(Relaxed) - f) as f64 * 1e9 / (e.now_ns() - t) as f64;
        println!(
            "asked {asked}: running {}, engine {} Hz, measured {hz:.0} frames/s, {} | {} underruns",
            e.shared().stream_running.load(Relaxed),
            e.sample_rate(),
            e.device_info(),
            e.shared().underruns()
        );
    };
    report(&e, rate);
    for r in [48_000, rate] {
        e.reconfigure(cfg(r));
        report(&e, r);
    }
}
