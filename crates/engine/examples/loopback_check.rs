//! The output path measured through an interface's loopback input: what the
//! engine hands the device, recorded back, nulled against the engine's own
//! copy and against an offline render. Test instrumentation, not a feature.
//!
//!   cargo run --release -p engine --example loopback_check -- list
//!   ... -- set-rate DEVICE RATE      the device's clock (as an app opening it at RATE does)
//!   ... -- probe DEVICE              a tone out, every input's level back (finds loopback)
//!   ... -- tones DEVICE RATE         steady tones played at RATE: level, SINAD, image
//!   ... -- ask DEVICE RATE           the engine asked for RATE: what the stream runs at
//!   ... -- song DEVICE ASK OUT TAG CH [console]
//!   ... -- file DEVICE OUT TAG CH
//!   any of them: --in CAPTURE_DEVICE (WASAPI: the interface's "Loopback")
//!
//! `song`: the onset song (a held A3, then short notes at uneven times up to
//! 19 s; the tests' `rate::tests::STARTS`) through the engine asked for ASK
//! Hz, recorded from input channels CH and CH+1. Reports the rate, the held
//! note's pitch, every onset against the rate-scaled 48 kHz render, and the
//! null of the recording against the engine's copy (`Shared::tap`) and of that
//! copy against the offline render.
//!
//! `file`: a test signal made here, the same on every machine at a given rate
//! (clicks, a log sine sweep, a song excerpt rendered offline), played to the
//! device at its own rate the way the engine's stream is opened, and nulled.
//! Writes the signal, the recording and a summary to OUT.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use engine::chip;
use engine::command::Command;
use engine::core::Core;
use engine::testkit::OutputTap;
use engine::{ClipInput, Engine, EngineConfig, Rack, Shared, SongSnapshot, StudioLane, StudioTrack, TrackCtl};
use std::fmt::Write as _;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    // `--in NAME`: the device recorded from. CoreAudio has one device with
    // inputs and outputs; WASAPI lists an interface's loopback as its own
    // capture endpoint. Default: the output device itself.
    let input = a.iter().position(|s| s == "--in").map(|i| {
        let n = a.get(i + 1).cloned().unwrap_or_else(|| usage());
        a.drain(i..i + 2);
        n
    });
    let arg = |i: usize| a.get(i).cloned().unwrap_or_else(|| usage());
    let inp = |i: usize| input.clone().unwrap_or_else(|| arg(i));
    match a.first().map(String::as_str) {
        Some("list") => list(),
        Some("set-rate") => set_rate(&arg(1), arg(2).parse().unwrap()),
        Some("probe") => probe(&arg(1), &inp(1)),
        Some("tones") => tones(&arg(1), &inp(1), arg(2).parse().unwrap()),
        Some("ask") => ask(&arg(1), arg(2).parse().unwrap()),
        Some("song") => song(&arg(1), &inp(1), arg(2).parse().unwrap(), &arg(3), &arg(4), arg(5).parse().unwrap(), a.get(6).is_some_and(|s| s == "console")),
        Some("file") => file(&arg(1), &inp(1), &arg(2), &arg(3), arg(4).parse().unwrap()),
        _ => usage(),
    }
}

fn usage() -> ! {
    eprintln!("see the header of examples/loopback_check.rs");
    std::process::exit(2)
}

// ───────────── devices ─────────────

fn name(d: &cpal::Device) -> String {
    d.description().map(|x| x.name().to_string()).unwrap_or_else(|_| "?".into())
}

fn device(n: &str) -> cpal::Device {
    cpal::default_host()
        .devices()
        .unwrap()
        .find(|d| name(d) == n)
        .unwrap_or_else(|| panic!("no device named {n}"))
}

/// The rate the device's clock runs at now.
fn device_rate(d: &cpal::Device) -> u32 {
    d.default_output_config().map(|c| c.sample_rate()).unwrap_or(0)
}

fn list() {
    let host = cpal::default_host();
    let def = host.default_output_device().map(|d| name(&d));
    for d in host.devices().unwrap() {
        println!("{}{}", name(&d), if def.as_deref() == Some(&name(&d)) { "  (default output)" } else { "" });
        if let Ok(c) = d.default_output_config() {
            println!("  output now: {} Hz, {} ch, {:?}", c.sample_rate(), c.channels(), c.sample_format());
        }
        if let Ok(c) = d.default_input_config() {
            println!("  input now:  {} Hz, {} ch, {:?}", c.sample_rate(), c.channels(), c.sample_format());
        }
        let fmt = |it: Box<dyn Iterator<Item = cpal::SupportedStreamConfigRange>>| {
            let mut s: Vec<String> = it.map(|r| format!("{}ch {}-{} {:?}", r.channels(), r.min_sample_rate(), r.max_sample_rate(), r.sample_format())).collect();
            s.dedup();
            s.join(", ")
        };
        if let Ok(it) = d.supported_output_configs() {
            println!("  output ranges: {}", fmt(Box::new(it)));
        }
        if let Ok(it) = d.supported_input_configs() {
            println!("  input ranges:  {}", fmt(Box::new(it)));
        }
    }
}

/// Opens a silent output stream at `rate` for 300 ms: CoreAudio's backend
/// sets the device's nominal rate (kAudioDevicePropertyNominalSampleRate),
/// which stays after the stream closes, as the OS's own audio settings would.
fn set_rate(n: &str, rate: u32) {
    let d = device(n);
    let before = device_rate(&d);
    let ch = d.default_output_config().unwrap().channels();
    let cfg = cpal::StreamConfig { channels: ch, sample_rate: rate, buffer_size: cpal::BufferSize::Default };
    let s = d.build_output_stream(cfg, |x: &mut [f32], _: &cpal::OutputCallbackInfo| x.fill(0.0), |e| eprintln!("{e}"), None).unwrap();
    s.play().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop(s);
    std::thread::sleep(Duration::from_millis(300));
    println!("{n}: {before} Hz -> {} Hz (asked {rate})", device_rate(&device(n)));
}

// ───────────── capture ─────────────

struct Capture {
    _s: cpal::Stream,
    data: Arc<Mutex<Vec<f32>>>,
    ch: usize,
    rate: u32,
    /// When the first captured frame entered the device, and the input
    /// latency cpal reported (callback - capture) for that buffer.
    first: Arc<Mutex<Option<(Instant, Duration)>>>,
}

impl Capture {
    fn start(d: &cpal::Device, secs: f64) -> Capture {
        let c = d.default_input_config().unwrap();
        let (ch, rate) = (c.channels() as usize, c.sample_rate());
        let data = Arc::new(Mutex::new(Vec::with_capacity((secs * rate as f64) as usize * ch)));
        let first = Arc::new(Mutex::new(None));
        let (d2, f2) = (data.clone(), first.clone());
        let cfg = cpal::StreamConfig { channels: ch as u16, sample_rate: rate, buffer_size: cpal::BufferSize::Default };
        let s = d
            .build_input_stream(
                cfg,
                move |x: &[f32], info: &cpal::InputCallbackInfo| {
                    let now = Instant::now();
                    let ts = info.timestamp();
                    let lat = ts.callback.duration_since(ts.capture);
                    if let Ok(mut f) = f2.lock() {
                        f.get_or_insert((now.checked_sub(lat).unwrap_or(now), lat));
                    }
                    if let Ok(mut v) = d2.lock() {
                        v.extend_from_slice(x);
                    }
                },
                |e| eprintln!("capture: {e}"),
                None,
            )
            .unwrap();
        s.play().unwrap();
        Capture { _s: s, data, ch, rate, first }
    }

    /// Channel `k` so far.
    fn channel(&self, k: usize) -> Vec<f32> {
        self.data.lock().unwrap().iter().skip(k).step_by(self.ch).copied().collect()
    }
}

fn probe(n: &str, input: &str) {
    let d = device(n);
    let rate = device_rate(&d);
    let cap = Capture::start(&device(input), 3.0);
    let ch = d.default_output_config().unwrap().channels() as usize;
    let cfg = cpal::StreamConfig { channels: ch as u16, sample_rate: rate, buffer_size: cpal::BufferSize::Default };
    let mut i = 0u64;
    // 1 kHz on the left, 1.5 kHz on the right, -20 dBFS.
    let s = d
        .build_output_stream(
            cfg,
            move |x: &mut [f32], _: &cpal::OutputCallbackInfo| {
                for f in x.chunks_mut(ch) {
                    let t = i as f64 / rate as f64;
                    for (k, v) in f.iter_mut().enumerate() {
                        let hz = if k == 0 { 1000.0 } else { 1500.0 };
                        *v = (0.1 * (std::f64::consts::TAU * hz * t).sin()) as f32;
                    }
                    i += 1;
                }
            },
            |e| eprintln!("{e}"),
            None,
        )
        .unwrap();
    s.play().unwrap();
    std::thread::sleep(Duration::from_secs(2));
    drop(s);
    println!("{n}: {rate} Hz, {} inputs ({input}, {} Hz), {ch} outputs; tone 1 kHz left, 1.5 kHz right, -20 dBFS", cap.ch, cap.rate);
    for k in 0..cap.ch {
        let x = cap.channel(k);
        let zeros = x.iter().filter(|v| v.to_bits() == 0).count();
        println!("  input {}: {} frames captured ({:.2} s), {zeros} of them exactly zero", k + 1, x.len(), x.len() as f64 / cap.rate as f64);
        let x = &x[x.len() / 4..x.len() * 3 / 4];
        let r = cap.rate as f64;
        println!(
            "  input {}: rms {:.1} dBFS, 1 kHz {:.1} dBFS, 1.5 kHz {:.1} dBFS",
            k + 1,
            db(rms(x)),
            db(tone(x, 1000.0, r)),
            db(tone(x, 1500.0, r))
        );
    }
}

/// Steady tones played at `rate` (the device's, or another one the OS
/// converts), recorded: per channel, the tone's level, SINAD (everything but
/// the tone, against the tone) and the level where an upsampler's first image
/// lands. 997 Hz left, 17,997 Hz right, -6 dBFS.
fn tones(n: &str, input: &str, rate: u32) {
    let d = device(n);
    let dev_rate = device_rate(&d);
    let cap = Capture::start(&device(input), 4.0);
    std::thread::sleep(Duration::from_millis(300));
    let ch = d.default_output_config().unwrap().channels() as usize;
    let cfg = cpal::StreamConfig { channels: ch as u16, sample_rate: rate, buffer_size: cpal::BufferSize::Default };
    const HZ: [f64; 2] = [997.0, 17_997.0];
    let mut i = 0u64;
    let s = d
        .build_output_stream(
            cfg,
            move |x: &mut [f32], _: &cpal::OutputCallbackInfo| {
                for f in x.chunks_mut(ch) {
                    let t = i as f64 / rate as f64;
                    for (k, v) in f.iter_mut().enumerate() {
                        *v = (0.5 * (std::f64::consts::TAU * HZ[k.min(1)] * t).sin()) as f32;
                    }
                    i += 1;
                }
            },
            |e| eprintln!("{e}"),
            None,
        )
        .unwrap();
    s.play().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    drop(s);
    let cr = cap.rate as f64;
    println!("{n} at {dev_rate} Hz, played at {rate} Hz; recorded from {input} at {} Hz; tones -6 dBFS", cap.rate);
    for (k, hz) in HZ.iter().enumerate() {
        let x = cap.channel(k);
        // One second from the middle of the tone.
        let x = &x[(1.5 * cr) as usize..(2.5 * cr) as usize];
        // The tone fitted by least squares at its frequency, then taken off.
        let w = std::f64::consts::TAU * hz / cr;
        let (mut cc, mut ss, mut cs, mut xc, mut xs) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (j, &v) in x.iter().enumerate() {
            let (c, s) = ((w * j as f64).cos(), (w * j as f64).sin());
            cc += c * c;
            ss += s * s;
            cs += c * s;
            xc += v as f64 * c;
            xs += v as f64 * s;
        }
        let det = cc * ss - cs * cs;
        let (a, b) = ((xc * ss - xs * cs) / det, (xs * cc - xc * cs) / det);
        let rest: Vec<f32> = x.iter().enumerate().map(|(j, &v)| (v as f64 - a * (w * j as f64).cos() - b * (w * j as f64).sin()) as f32).collect();
        let tone_rms = (a * a + b * b).sqrt() / std::f64::consts::SQRT_2;
        // An upsampler from `rate`: the first image at rate - hz, folded at
        // the capture's Nyquist frequency.
        let img = rate as f64 - hz;
        let img = if img > cr / 2.0 { cr - img } else { img };
        let img_note = if rate == cap.rate { String::new() } else { format!(", at {img:.0} Hz (the first image of {rate} Hz) {:.1} dBFS", db(tone(x, img, cr))) };
        println!(
            "  {} Hz: tone {:.2} dBFS rms; the rest {:.1} dBFS rms (SINAD {:.1} dB){img_note}; peak {:.2} dBFS",
            hz,
            db(tone_rms),
            db(rms(&rest)),
            db(tone_rms) - db(rms(&rest)),
            db(peak(x))
        );
    }
}

// ───────────── the engine ─────────────

fn ask(n: &str, rate: u32) {
    let d = device(n);
    let before = device_rate(&d);
    let e = Engine::start(EngineConfig { sample_rate: rate, buffer_frames: None, device_name: Some(n.into()) });
    std::thread::sleep(Duration::from_millis(1500));
    let (f, t) = (e.shared().frames.load(Relaxed), e.now_ns());
    std::thread::sleep(Duration::from_secs(2));
    let hz = (e.shared().frames.load(Relaxed) - f) as f64 * 1e9 / (e.now_ns() - t) as f64;
    println!(
        "{n} at {before} Hz, the engine asked for {rate}: stream {} Hz, measured {hz:.0} frames/s, \"{}\"; device now {} Hz",
        e.sample_rate(),
        e.device_info(),
        device_rate(&device(n))
    );
    drop(e);
    println!("after the engine stopped: device {} Hz", device_rate(&device(n)));
}

/// Ticks (960 per beat; 120 bpm) where the notes start; the first is held.
const STARTS: [u32; 9] = [0, 8_160, 9_777, 12_000, 17_301, 23_040, 29_003, 33_333, 36_480];
const SONG_SECS: f64 = 20.0;

/// The onset song's commands, in the order the engine gets them.
fn commands(studio: bool) -> Vec<Command> {
    let notes: Vec<_> = STARTS.iter().map(|&s| (s, if s == 0 { 7_200 } else { 480 }, 57u8, None)).collect();
    let clip = || ClipInput { lane: 0, start: 0, len: 38_400, inst: chip::instrument::NONE, notes: &notes };
    let mut v = Vec::new();
    let snap = if studio {
        let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
        let ctl = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
        v.push(Command::Rack(Box::new(Rack::new(vec![StudioTrack::new(7, chip::voice::VoiceKind::Pulse, ctl, 8, samples)]))));
        SongSnapshot::build([], 1).with_studio(vec![StudioLane::build(7, chip::instrument::NONE, [clip()])])
    } else {
        SongSnapshot::build([clip()], 1)
    };
    v.push(Command::Song(Box::new(snap)));
    v.push(Command::Bpm(120.0));
    v.push(Command::LoopEnd(38_400.0));
    v.push(Command::Play);
    v
}

/// The same commands through a core offline, in buffers of `block` frames of
/// two channels, as the stream's callbacks: the left channel.
fn offline(rate: u32, studio: bool, block: usize, secs: f64) -> Vec<f32> {
    let (mut tx, rx) = rtrb::RingBuffer::new(64);
    let (gtx, _grx) = rtrb::RingBuffer::new(8);
    let mut c = Core::new(rate, rx, gtx, Arc::new(Shared::default()), Instant::now());
    c.stream_started();
    for cmd in commands(studio) {
        tx.push(cmd).ok().unwrap();
    }
    let mut out = vec![0f32; 2 * (secs * rate as f64) as usize];
    for b in out.chunks_mut(2 * block) {
        c.process(b, 2, 0);
    }
    out.iter().step_by(2).copied().collect()
}

fn song(n: &str, input: &str, asked: u32, out: &str, tag: &str, chan: usize, console: bool) {
    let studio = !console;
    let d = device(n);
    let dev_rate = device_rate(&d);
    let mut rep = String::new();
    let _ = writeln!(rep, "# {tag}: onset song ({}), device at {dev_rate} Hz, engine asked for {asked} Hz", if studio { "studio track" } else { "console pulse" });
    // The capture runs first, at the device's rate (it doesn't change it).
    let cap = Capture::start(&device(input), SONG_SECS + 4.0);
    std::thread::sleep(Duration::from_millis(500));
    let tap = Arc::new(OutputTap::new(1 << 21));
    let mut e = Engine::start(EngineConfig { sample_rate: asked, buffer_frames: None, device_name: Some(n.into()) });
    let tap_set = e.shared().tap.set(tap.clone()).is_ok();
    // Queued before the stream's first callback, which applies them all.
    for cmd in commands(studio) {
        e.send(cmd);
    }
    // The first callback's time, from the position it publishes.
    let t_start = Instant::now();
    let first_cb = loop {
        if let Some(p) = e.shared().position() {
            let cbs = e.shared().callbacks.load(Relaxed);
            let at = Instant::now() - Duration::from_nanos(e.now_ns().saturating_sub(p.callback_ns));
            break Some((at, p.latency_ns, cbs, e.shared().frames.load(Relaxed)));
        }
        if t_start.elapsed() > Duration::from_secs(5) {
            break None;
        }
        std::thread::sleep(Duration::from_micros(100));
    };
    std::thread::sleep(Duration::from_secs(2));
    let (f1, t1) = (e.shared().frames.load(Relaxed), Instant::now());
    std::thread::sleep(Duration::from_secs_f64(SONG_SECS - 1.0));
    let (f2, t2) = (e.shared().frames.load(Relaxed), Instant::now());
    let clock_hz = (f2 - f1) as f64 / (t2 - t1).as_secs_f64();
    let rate = e.sample_rate();
    let info = e.device_info();
    let (cb_min, cb_max) = (e.shared().cb_frames_min.load(Relaxed), e.shared().cb_frames_max.load(Relaxed));
    let (frames, written) = (e.shared().frames.load(Relaxed), tap.written());
    let underruns = e.shared().underruns();
    let overloads = e.shared().overloads.load(Relaxed);
    e.collect_garbage();
    drop(e);
    std::thread::sleep(Duration::from_millis(300));
    let dev_after = device_rate(&device(n));
    let _ = writeln!(rep, "stream: {rate} Hz, \"{info}\"; callbacks {cb_min}..{cb_max} frames; device {dev_rate} Hz before, {dev_after} Hz after; capture ({input}) {} Hz, {} ch", cap.rate, cap.ch);
    let _ = writeln!(rep, "underruns {underruns}, overloads {overloads}; tap set before the first callback: {} (tap {written} frames, engine {frames})", tap_set && written == frames);
    let (l, r) = (cap.channel(chan), cap.channel(chan + 1));
    let mut copy = std::collections::VecDeque::new();
    tap.read(0, &mut copy);
    let copy: Vec<f32> = copy.into_iter().collect();
    let r_lr = if l.len() == r.len() { l.iter().zip(&r).filter(|(a, b)| a != b).count() } else { usize::MAX };
    let _ = writeln!(rep, "capture inputs {} and {}: samples that differ between them: {r_lr}", chan + 1, chan + 2);

    // The engine's copy against the offline render (same commands, same buffers).
    let block = cb_max as usize;
    let n_song = (SONG_SECS * rate as f64) as usize;
    let want = offline(rate, studio, block, SONG_SECS);
    let same = copy.len() >= n_song && copy[..n_song].iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits());
    let _ = writeln!(rep, "engine's copy = offline render at {rate} Hz, {block}-frame buffers, bit for bit over {SONG_SECS} s: {same}");

    // The stream's clock: frames rendered per second of the host's clock.
    let _ = writeln!(rep, "stream clock: {:.1} frames/s over the run (the rate the device consumes)", clock_hz);

    write_wav(&format!("{out}/{tag}-capture.wav"), cap.rate, &[l.clone(), r.clone()]);
    write_wav(&format!("{out}/{tag}-engine-copy.wav"), rate, std::slice::from_ref(&copy));
    if cap.rate != rate {
        // The OS converted the stream to the device's rate (WASAPI shared
        // mode does): no sample-for-sample null. Pitch and onsets are in
        // seconds, so they are measured on the recording at its own rate,
        // from where the first note starts in the 48 kHz render.
        let _ = writeln!(rep, "the stream ({rate} Hz) is not at the capture's rate ({} Hz): the OS resampled it; no null", cap.rate);
        let ref48 = offline(48_000, studio, 512, SONG_SECS);
        let _ = writeln!(rep, "## what the engine handed the device (its copy, from stream frame 0)");
        measure(&copy[..n_song.min(copy.len())], rate, &ref48, &mut rep);
        let cr = cap.rate as f64;
        let first = |x: &[f32], r: f64| onsets(x, r).first().copied();
        if let (Some(a), Some(b)) = (first(&ref48, 48_000.0), first(&l, cr)) {
            let from = (b - a * cr / 48_000.0).floor().max(0.0) as usize;
            let n = (SONG_SECS * cr) as usize;
            let _ = writeln!(rep, "## the recording at {} Hz, from {:.3} ms (its first onset put on the render's)", cap.rate, from as f64 / cr * 1e3);
            measure(&l[from..(from + n).min(l.len())], cap.rate, &ref48, &mut rep);
            let _ = writeln!(rep, "recording: peak {:.2} dBFS, clipped samples {}", db(peak(&l)), l.iter().filter(|v| v.abs() >= 0.9999).count());
        }
        println!("{rep}");
        std::fs::write(format!("{out}/{tag}.txt"), &rep).unwrap();
        return;
    }

    // The recording against the engine's copy.
    let _ = writeln!(rep, "the recording (inputs {}, {}): {} frames, {} exactly zero; null against the engine's copy:", chan + 1, chan + 2, l.len(), l.iter().filter(|v| v.to_bits() == 0).count());
    let nl = null(&l, &copy[..n_song.min(copy.len())], rate, &mut rep);

    if let (Some((cb_at, lat_ns, cbs, fr)), Some(lag)) = (first_cb, nl) {
        let (cap_at, in_lat) = cap.first.lock().unwrap().unwrap();
        // Engine frame 0 is capture frame `lag`.
        let heard = cap_at + Duration::from_secs_f64(lag as f64 / rate as f64);
        let ms = heard.saturating_duration_since(cb_at).as_secs_f64() * 1e3;
        let _ = writeln!(
            rep,
            "latency: engine frame 0's callback to its capture at the input {ms:.2} ms (first callback read after {cbs} callback(s), {fr} frames); the engine reports {:.2} ms output latency (driver {:.2} + kernel); the capture side reports {:.2} ms input latency",
            lat_ns as f64 / 1e6,
            (lat_ns as f64 / 1e6) - chip::blep::DELAY as f64 * 1e3 / rate as f64,
            in_lat.as_secs_f64() * 1e3
        );
    }

    // Pitch and onsets: on what the engine handed the device, and on the
    // recording when there is one.
    let ref48 = offline(48_000, studio, 512, SONG_SECS);
    let _ = writeln!(rep, "## what the engine handed the device (its copy, from stream frame 0)");
    measure(&copy[..n_song.min(copy.len())], rate, &ref48, &mut rep);
    if let Some(lag) = nl {
        let _ = writeln!(rep, "## the recording");
        measure(&l[lag..(lag + n_song).min(l.len())], rate, &ref48, &mut rep);
    }
    println!("{rep}");
    std::fs::write(format!("{out}/{tag}.txt"), &rep).unwrap();
}

/// The held note's pitch and every onset of `x` (the song from its first
/// frame, at `rate`) against the 48 kHz render `ref48`, scaled to `rate`.
fn measure(x: &[f32], rate: u32, ref48: &[f32], rep: &mut String) {
    let fr = rate as f64;
    let chip_hz = chip::tables::CPU_HZ_NTSC / (16.0 * 508.0);
    let p48 = pitch(&ref48[48_000..96_000], 220.0, 48_000.0);
    let px = pitch(&x[rate as usize..2 * rate as usize], 220.0, fr);
    let _ = writeln!(
        rep,
        "held A3 (1 s to 2 s): {px:.3} Hz; the 48 kHz render {p48:.3} Hz ({:+.3} cents); the chip's {chip_hz:.3} Hz ({:+.3} cents)",
        cents(px, p48),
        cents(px, chip_hz)
    );
    let (oa, ob) = (onsets(ref48, 48_000.0), onsets(x, fr));
    let delay = chip::blep::DELAY as f64;
    let _ = writeln!(rep, "onsets found: {} here, {} in the 48 kHz render (of {})", ob.len(), oa.len(), STARTS.len());
    if oa.len() == STARTS.len() && ob.len() == STARTS.len() {
        // The kernel's delay (a fixed number of samples) off both, as the test does.
        let off: Vec<f64> = oa.iter().zip(&ob).map(|(a, b)| (b - delay) - (a - delay) * fr / 48_000.0).collect();
        let worst = off.iter().fold(0f64, |m, v| m.max(v.abs()));
        let drift = off.last().unwrap() - off[0];
        let _ = writeln!(rep, "onset error vs the rate-scaled 48 kHz render, samples: {off:.3?}; worst {worst:.3} ({:.4} ms); drift first->last {drift:+.3}", worst / fr * 1e3);
        let at: Vec<String> = ob.iter().map(|o| format!("{:.5}", (o - delay) / fr)).collect();
        let _ = writeln!(rep, "onsets, s from frame 0 (kernel delay off): {}", at.join(", "));
        let nominal: Vec<String> = STARTS.iter().map(|&t| format!("{:.5}", t as f64 / 1920.0)).collect();
        let _ = writeln!(rep, "nominal note times, s (before the 60 Hz frame tick): {}", nominal.join(", "));
    }
}

// ───────────── the test file ─────────────

/// Clicks, a log sine sweep and a song excerpt at `rate`, both channels the
/// same; returns it and where each part starts (s).
fn test_signal(rate: u32) -> (Vec<f32>, [f64; 3]) {
    let r = rate as f64;
    let mut x = vec![0f32; (0.5 * r) as usize];
    let clicks_at = x.len() as f64 / r;
    for _ in 0..4 {
        x.push(0.5);
        x.extend(std::iter::repeat_n(0.0, (0.25 * r) as usize - 1));
    }
    let sweep_at = x.len() as f64 / r;
    let (f1, f2, t) = (20.0f64, 20_000.0f64, 4.0f64);
    let k = (f2 / f1).ln();
    let n = (t * r) as usize;
    let fade = (0.01 * r) as usize;
    for i in 0..n {
        let s = i as f64 / r;
        let ph = std::f64::consts::TAU * f1 * t / k * ((s / t * k).exp() - 1.0);
        let g = if i < fade {
            0.5 - 0.5 * (std::f64::consts::PI * i as f64 / fade as f64).cos()
        } else if n - i <= fade {
            0.5 - 0.5 * (std::f64::consts::PI * (n - i) as f64 / fade as f64).cos()
        } else {
            1.0
        };
        x.push((0.5 * g * ph.sin()) as f32);
    }
    x.extend(std::iter::repeat_n(0.0, (0.25 * r) as usize));
    let song_at = x.len() as f64 / r;
    x.extend_from_slice(&offline(rate, true, 512, 4.0));
    x.extend(std::iter::repeat_n(0.0, (0.5 * r) as usize));
    (x, [clicks_at, sweep_at, song_at])
}

fn file(n: &str, input: &str, out: &str, tag: &str, chan: usize) {
    let d = device(n);
    let rate = device_rate(&d);
    let (sig, parts) = test_signal(rate);
    write_wav(&format!("{out}/testfile-{rate}.wav"), rate, &[sig.clone(), sig.clone()]);
    let mut rep = String::new();
    let _ = writeln!(rep, "# {tag}: test file at {rate} Hz ({:.2} s: clicks at {:.2} s, sweep at {:.2} s, song at {:.2} s)", sig.len() as f64 / rate as f64, parts[0], parts[1], parts[2]);
    let cap = Capture::start(&device(input), sig.len() as f64 / rate as f64 + 3.0);
    let _ = writeln!(rep, "capture: {input}, {} Hz, {} ch", cap.rate, cap.ch);
    std::thread::sleep(Duration::from_millis(500));
    // Opened as the engine's stream is: the device's channels, f32, its rate.
    let ch = d.default_output_config().unwrap().channels() as usize;
    let cfg = cpal::StreamConfig { channels: ch as u16, sample_rate: rate, buffer_size: cpal::BufferSize::Default };
    let src = Arc::new(sig.clone());
    let s2 = src.clone();
    let mut i = 0usize;
    let s = d
        .build_output_stream(
            cfg,
            move |x: &mut [f32], _: &cpal::OutputCallbackInfo| {
                for f in x.chunks_mut(ch) {
                    f.fill(s2.get(i).copied().unwrap_or(0.0));
                    i += 1;
                }
            },
            |e| eprintln!("{e}"),
            None,
        )
        .unwrap();
    s.play().unwrap();
    std::thread::sleep(Duration::from_secs_f64(sig.len() as f64 / rate as f64 + 1.0));
    drop(s);
    std::thread::sleep(Duration::from_millis(300));
    let (l, r) = (cap.channel(chan), cap.channel(chan + 1));
    let _ = writeln!(rep, "device {rate} Hz before, {} Hz after; capture inputs {} and {}", device_rate(&device(n)), chan + 1, chan + 2);
    let _ = writeln!(rep, "left:");
    let lag = null(&l, &sig, rate, &mut rep);
    let _ = writeln!(rep, "right:");
    null(&r, &sig, rate, &mut rep);
    if let Some(lag) = lag {
        // Each part on its own (the left channel), as recorded and with the
        // path's gain taken off.
        let g = gain(&l[lag..lag + sig.len()], &sig);
        for (k, (a, b)) in [(parts[0], parts[1]), (parts[1], parts[2]), (parts[2], sig.len() as f64 / rate as f64)].iter().enumerate() {
            let (a, b) = ((a * rate as f64) as usize, (b * rate as f64) as usize);
            let res: Vec<f32> = (a..b).map(|i| l[lag + i] - sig[i]).collect();
            let res_g: Vec<f32> = (a..b).map(|i| (l[lag + i] as f64 - g * sig[i] as f64) as f32).collect();
            let _ = writeln!(
                rep,
                "  {}: residual rms {:.1} dBFS, peak {:.1} dBFS; gain off: rms {:.1} dBFS, peak {:.1} dBFS",
                ["clicks", "sweep", "song"][k],
                db(rms(&res)),
                db(peak(&res)),
                db(rms(&res_g)),
                db(peak(&res_g))
            );
        }
    }
    write_wav(&format!("{out}/{tag}-loopback.wav"), rate, &[l, r]);
    println!("{rep}");
    std::fs::write(format!("{out}/{tag}.txt"), &rep).unwrap();
}

// ───────────── analysis ─────────────

/// Aligns `cap` with `want` (capture frame = want frame + lag) and reports
/// the null: residual level, exactness, gain, drift, clipping. The lag.
fn null(cap: &[f32], want: &[f32], rate: u32, rep: &mut String) -> Option<usize> {
    let first = |x: &[f32], from: usize| x[from..].iter().position(|v| v.abs() > 1e-3).map(|p| p + from);
    let (Some(w0), Some(c0)) = (first(want, 0), first(cap, 0)) else {
        let _ = writeln!(rep, "  null: no signal in the capture (peak {:.1} dBFS)", db(peak(cap)));
        return None;
    };
    // The lag whose 8192 frames from the first sound differ least.
    let fit = |lag: i64, at: usize| -> f64 {
        (at..(at + 8192).min(want.len()))
            .map(|i| {
                let j = i as i64 + lag;
                let c = if j >= 0 && (j as usize) < cap.len() { cap[j as usize] } else { 0.0 };
                ((c - want[i]) as f64).powi(2)
            })
            .sum()
    };
    let base = c0 as i64 - w0 as i64;
    let best = |at: usize, around: i64| (around - 256..=around + 256).min_by(|a, b| fit(*a, at).total_cmp(&fit(*b, at))).unwrap();
    let lag = best(w0, base);
    if lag < 0 || cap.len() < lag as usize + want.len() {
        let _ = writeln!(rep, "  null: the capture doesn't hold all of it (lag {lag}, {} of {} frames)", cap.len() as i64 - lag, want.len());
        return None;
    }
    let lag_u = lag as usize;
    let got = &cap[lag_u..lag_u + want.len()];
    let res: Vec<f32> = got.iter().zip(want).map(|(a, b)| a - b).collect();
    let exact = got.iter().zip(want).filter(|(a, b)| a == b).count();
    let lsb = 1.0 / (1u32 << 23) as f32;
    let within = res.iter().filter(|v| v.abs() <= 0.5 * lsb + f32::EPSILON * 0.5).count();
    let g = gain(got, want);
    // Drift: the best lag again on the last stretch with sound.
    let last = want.iter().rposition(|v| v.abs() > 1e-3).unwrap_or(w0).saturating_sub(8192).max(w0);
    let lag_end = best(last, lag);
    let clip = got.iter().filter(|v| v.abs() >= 0.9999).count();
    let wclip = want.iter().filter(|v| v.abs() >= 0.9999).count();
    let r = rate as f64;
    let _ = writeln!(
        rep,
        "  null over {:.2} s at lag {lag} frames ({:.3} ms after the capture started): residual rms {:.1} dBFS, peak {:.1} dBFS (signal rms {:.1} dBFS, peak {:.1}); samples bit-equal {exact} of {}, within half a 24-bit step {within}; gain {:+.6} dB; lag at the end {lag_end} (drift {:+} frames over {:.1} s); clipped samples {clip} (in the source {wclip})",
        want.len() as f64 / r,
        lag as f64 / r * 1e3,
        db(rms(&res)),
        db(peak(&res)),
        db(rms(want)),
        db(peak(want)),
        want.len(),
        20.0 * g.log10(),
        lag_end - lag,
        (last - w0) as f64 / r
    );
    if (g - 1.0).abs() > 1e-6 {
        // A gain in the path (an OS volume below full): the null with it taken off.
        let res_g: Vec<f32> = got.iter().zip(want).map(|(a, b)| (*a as f64 - g * *b as f64) as f32).collect();
        let _ = writeln!(rep, "  with the gain taken off: residual rms {:.1} dBFS, peak {:.1} dBFS", db(rms(&res_g)), db(peak(&res_g)));
    }
    // Where the residual is largest, and what it holds.
    let (imax, vmax) = res.iter().enumerate().fold((0, 0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m });
    if vmax > lsb {
        let _ = writeln!(rep, "  largest difference {:.3e} at {:.4} s (want {:.6}, got {:.6})", vmax, imax as f64 / r, want[imax], got[imax]);
    }
    Some(lag_u)
}

/// The least-squares gain from `want` to `got`.
fn gain(got: &[f32], want: &[f32]) -> f64 {
    got.iter().zip(want).map(|(a, b)| *a as f64 * *b as f64).sum::<f64>() / want.iter().map(|b| (*b as f64).powi(2)).sum::<f64>()
}

/// The note starts, in samples: the half-height crossing (interpolated) of
/// each edge after 60 ms without one (as `rate::tests::onsets`).
fn onsets(x: &[f32], rate: f64) -> Vec<f64> {
    let slope = |i: usize| (x[i] - x[i - 1]).abs();
    let thr = (1..x.len()).map(slope).fold(0f32, f32::max) * 0.25;
    let gap = (0.06 * rate) as usize;
    let (mut found, mut last) = (Vec::new(), None::<usize>);
    for i in 1..x.len() - 24 {
        if slope(i) <= thr {
            continue;
        }
        if last.is_none_or(|l| i - l > gap) {
            let half = 0.5 * (x[i.saturating_sub(16)] + x[i + 16]);
            if let Some(k) = (i.saturating_sub(8)..i + 16).find(|&k| (x[k] - half) * (x[k + 1] - half) <= 0.0 && x[k] != x[k + 1]) {
                found.push(k as f64 + ((half - x[k]) / (x[k + 1] - x[k])) as f64);
            }
        }
        last = Some(i);
    }
    found
}

/// Power at `hz` (Hann-windowed single bin).
fn bin(x: &[f32], hz: f64, rate: f64) -> f64 {
    let w = std::f64::consts::TAU / rate * hz;
    let n = x.len() as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (i, &v) in x.iter().enumerate() {
        let win = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n).cos();
        re += v as f64 * win * (w * i as f64).cos();
        im += v as f64 * win * (w * i as f64).sin();
    }
    re * re + im * im
}

/// The fundamental near `near`, to 0.001 Hz (a coarse scan, then a fine one).
fn pitch(x: &[f32], near: f64, rate: f64) -> f64 {
    let scan = |c: f64, step: f64, k: i32| (-k..=k).map(|j| c + j as f64 * step).max_by(|a, b| bin(x, *a, rate).total_cmp(&bin(x, *b, rate))).unwrap();
    let c = scan(near, 0.05, 60);
    scan(c, 0.001, 60)
}

/// Amplitude of the component at `hz` (as a sine's rms).
fn tone(x: &[f32], hz: f64, rate: f64) -> f64 {
    // Hann window: coherent gain 0.5; a sine of amplitude A gives |X| = A N / 4.
    4.0 * bin(x, hz, rate).sqrt() / x.len() as f64 / std::f64::consts::SQRT_2
}

fn cents(a: f64, b: f64) -> f64 {
    1200.0 * (a / b).log2()
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn peak(x: &[f32]) -> f64 {
    x.iter().fold(0f64, |m, v| m.max(v.abs() as f64))
}

fn db(v: f64) -> f64 {
    if v > 0.0 {
        20.0 * v.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// 32-bit float WAV.
fn write_wav(path: &str, rate: u32, chans: &[Vec<f32>]) {
    let n = chans.iter().map(Vec::len).min().unwrap_or(0);
    let ch = chans.len() as u32;
    let data = n as u32 * ch * 4;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&3u16.to_le_bytes());
    b.extend_from_slice(&(ch as u16).to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * ch * 4).to_le_bytes());
    b.extend_from_slice(&((ch * 4) as u16).to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for i in 0..n {
        for c in chans {
            b.extend_from_slice(&c[i].to_le_bytes());
        }
    }
    if let Some(dir) = std::path::Path::new(path).parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(path, b).unwrap();
}
