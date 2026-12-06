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
//!   ... -- formats                   (Windows) each endpoint's device and mix format, volume
//!   ... -- at-rate RATE BACK LOG --ep ENDPOINT [--ep ...] -- CMD ARGS [+ CMD ARGS ...]
//!                                    (Windows) the endpoints' default format at RATE for the
//!                                    commands, then at BACK, whatever they did; each change
//!                                    logged with its time to LOG. List every endpoint of the
//!                                    interface: they share a clock and move together.
//!   ... -- selftest [OUT ...]        the analysis on made-up recordings: a clean A/A and
//!                                    planted faults, each of which must be caught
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
    // Commands whose arguments carry other commands are dispatched first.
    match a.first().map(String::as_str) {
        Some("at-rate") => return at_rate(&a[1..]),
        Some("selftest") => return selftest(),
        Some("formats") => return formats(),
        _ => {}
    }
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
        let img = (rate as f64 - hz).rem_euclid(cr);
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
            let at = Instant::now().checked_sub(Duration::from_nanos(e.now_ns().saturating_sub(p.callback_ns))).unwrap_or(t_start);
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
/// The held note's cents from the render's, and the onset errors if every
/// onset was found.
fn measure(x: &[f32], rate: u32, ref48: &[f32], rep: &mut String) -> (f64, Option<Vec<f64>>) {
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
        return (cents(px, p48), Some(off));
    }
    (cents(px, p48), None)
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

// ───────────── the device's own rate (Windows) ─────────────

/// Every active endpoint's device format (the property store's and the
/// policy's), mix format and endpoint volume.
#[cfg(windows)]
fn formats() {
    for ep in win::endpoints().unwrap() {
        println!("{}", ep.name);
        match win::stored_format(&ep) {
            Ok(f) => println!("  device format (property store): {}", win::describe(&f)),
            Err(e) => println!("  device format (property store): {e}"),
        }
        match win::policy_format(&ep.id) {
            Ok((d, m)) => println!("  device format (policy): {}; mix format: {}", win::describe(&d), win::describe(&m)),
            Err(e) => println!("  policy: {e}"),
        }
        match win::volume(&ep) {
            Ok(v) => println!("  endpoint volume: {v}"),
            Err(e) => println!("  endpoint volume: {e}"),
        }
    }
}

/// `at-rate RATE BACK LOG --ep ENDPOINT [--ep ...] -- CMD ARGS [+ CMD ARGS ...]`:
/// sets each endpoint's default format (Windows' Sound settings, Advanced)
/// to RATE, runs each command as a child process of this tool, then sets
/// every endpoint to BACK (the format otherwise as found), whatever the
/// commands did, and checks it reads BACK. Every change goes to LOG with its
/// time.
#[cfg(windows)]
fn at_rate(a: &[String]) {
    let rate: u32 = a.first().and_then(|s| s.parse().ok()).unwrap_or_else(|| usage());
    let back: u32 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or_else(|| usage());
    let log = a.get(2).cloned().unwrap_or_else(|| usage());
    let split = a.iter().position(|s| s == "--").unwrap_or_else(|| usage());
    let eps: Vec<String> = a[3..split].chunks(2).map(|c| if c.len() == 2 && c[0] == "--ep" { c[1].clone() } else { usage() }).collect();
    let cmds: Vec<Vec<String>> = a[split + 1..].split(|s| s == "+").filter(|c| !c.is_empty()).map(<[String]>::to_vec).collect();
    if eps.is_empty() || cmds.is_empty() {
        usage()
    }
    let note = |s: String| {
        let line = format!("{} | {s}", win::now());
        println!("[at-rate] {line}");
        let mut old = std::fs::read_to_string(&log).unwrap_or_default();
        old.push_str(&line);
        old.push('\n');
        if let Err(e) = std::fs::write(&log, old) {
            eprintln!("[at-rate] can't write {log}: {e}");
        }
    };
    let reads = |n: &str| win::endpoint(n).and_then(|ep| win::stored_format(&ep)).map(|f| win::describe(&f)).unwrap_or_else(|e| e);
    // Every endpoint's device and mix format, read before any is written:
    // an interface's endpoints share a clock, and setting one can move the
    // others with it.
    type Found = (String, Vec<u16>, Vec<u8>, Vec<u8>);
    let mut found: Vec<Found> = Vec::new();
    for n in &eps {
        match win::endpoint(n).and_then(|ep| win::policy_format(&ep.id).map(|(d, m)| (ep.id.clone(), d, m))) {
            Ok((id, d, m)) => {
                note(format!("{n} | found: {}", win::describe(&d)));
                found.push((n.clone(), id, d, m));
            }
            Err(e) => {
                println!("[at-rate] {n}: {e}; nothing changed");
                return;
            }
        }
    }
    let said = |r: &Result<(), String>| match r {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("FAILED {e}"),
    };
    let mut set = 0;
    let body = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        for (n, id, dev, mix) in &found {
            let (nd, nm) = (win::with_rate(dev, rate), win::with_rate(mix, rate));
            set += 1;
            let r = win::set_format(id, &nd, &nm);
            std::thread::sleep(Duration::from_millis(500));
            note(format!("{n} | {} -> {} | set {} | reads now: {}", win::describe(dev), win::describe(&nd), said(&r), reads(n)));
            r?;
        }
        std::thread::sleep(Duration::from_secs(1));
        for (n, ..) in &found {
            note(format!("{n} | before the commands, reads: {}", reads(n)));
        }
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        for c in &cmds {
            println!("[at-rate] running: {}", c.join(" "));
            match std::process::Command::new(&exe).args(c).status() {
                Ok(s) if s.success() => {}
                Ok(s) => println!("[at-rate] {} ended: {s}", c[0]),
                Err(e) => println!("[at-rate] {} didn't start: {e}", c[0]),
            }
        }
        Ok::<(), String>(())
    }));
    match &body {
        Ok(Ok(())) => {}
        Ok(Err(e)) => println!("[at-rate] stopped: {e}"),
        Err(_) => println!("[at-rate] stopped: a panic"),
    }
    // Back to BACK, each in the format it was found in otherwise; every one
    // that was set (or tried), newest first. Twice if one doesn't read back.
    for round in 0..2 {
        for (n, id, dev, mix) in found.iter().take(set).rev() {
            let (bd, bm) = (win::with_rate(dev, back), win::with_rate(mix, back));
            let r = win::set_format(id, &bd, &bm);
            std::thread::sleep(Duration::from_millis(500));
            note(format!("{n} | put back: -> {} | {} | reads now: {}", win::describe(&bd), said(&r), reads(n)));
        }
        std::thread::sleep(Duration::from_secs(1));
        // The final state from two sources: the stored format, and the
        // rate a client is offered (cpal's default config).
        let mut all = true;
        for (n, ..) in &found {
            let stored = win::endpoint(n).and_then(|ep| win::stored_format(&ep)).map(|f| u32::from_le_bytes([f[4], f[5], f[6], f[7]])).unwrap_or(0);
            let offered = cpal::default_host().devices().unwrap().find(|d| name(d) == *n).and_then(|d| d.default_output_config().or_else(|_| d.default_input_config()).ok()).map(|c| c.sample_rate()).unwrap_or(0);
            let ok = stored == back && offered == back;
            all &= ok;
            note(format!("{n} | final check: stored {stored} Hz, a client is offered {offered} Hz: {}", if ok { "BACK" } else { "NOT BACK" }));
        }
        if all {
            break;
        }
        if round == 0 {
            println!("[at-rate] not all back; once more");
        }
    }
}

#[cfg(not(windows))]
fn formats() {
    eprintln!("Windows only (elsewhere: set-rate)");
}

#[cfg(not(windows))]
fn at_rate(_: &[String]) {
    eprintln!("Windows only (elsewhere: set-rate)");
}

/// Hand-written COM calls (no crate added): the MMDevice API, the endpoint
/// volume, and the policy interface the Sound control panel sets an
/// endpoint's default format with (undocumented; its layout is the one in
/// public use since Windows 7). Formats are raw WAVEFORMATEX(TENSIBLE) bytes.
#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    #[repr(C)]
    struct Guid(u32, u16, u16, [u8; 8]);
    #[repr(C)]
    struct PropKey(Guid, u32);
    /// PROPVARIANT: the tag, then a union of up to two pointers.
    #[repr(C)]
    struct PropVariant {
        vt: u16,
        _r: [u16; 3],
        a: usize,
        b: usize,
    }

    type Hr = i32;
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, coinit: u32) -> Hr;
        fn CoCreateInstance(clsid: *const Guid, outer: *mut c_void, ctx: u32, iid: *const Guid, out: *mut *mut c_void) -> Hr;
        fn CoTaskMemFree(p: *mut c_void);
        fn PropVariantClear(p: *mut PropVariant) -> Hr;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(t: *mut [u16; 8]);
    }

    const CLSID_ENUMERATOR: Guid = Guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
    const IID_ENUMERATOR: Guid = Guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
    const IID_ENDPOINT_VOLUME: Guid = Guid(0x5CDF2C82, 0x841E, 0x4546, [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A]);
    const CLSID_POLICY: Guid = Guid(0x870AF99C, 0x171D, 0x4F9E, [0xAF, 0x0D, 0xE6, 0x3D, 0xF4, 0x0C, 0x2B, 0xC9]);
    const IID_POLICY: Guid = Guid(0xF8679F50, 0x850A, 0x41CF, [0x9C, 0x72, 0x43, 0x0F, 0x29, 0x02, 0x90, 0xC8]);
    const PKEY_FRIENDLY_NAME: PropKey = PropKey(Guid(0xA45C254E, 0xDF1C, 0x4EFD, [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0]), 14);
    const PKEY_DEVICE_FORMAT: PropKey = PropKey(Guid(0xF19F064D, 0x082C, 0x4E27, [0xBC, 0x73, 0x68, 0x82, 0xA1, 0xBB, 0x8E, 0x4C]), 0);
    const CLSCTX_ALL: u32 = 23;

    /// An interface pointer, released on drop.
    struct Com(*mut c_void);
    impl Drop for Com {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(slot(self.0, 2));
                    f(self.0);
                }
            }
        }
    }

    /// Entry `n` of the object's vtable.
    unsafe fn slot(p: *mut c_void, n: usize) -> *const c_void {
        *(*(p as *const *const *const c_void)).add(n)
    }

    fn ok(hr: Hr, what: &str) -> Result<(), String> {
        if hr < 0 {
            Err(format!("{what}: HRESULT 0x{:08X}", hr as u32))
        } else {
            Ok(())
        }
    }

    fn create(clsid: &Guid, iid: &Guid) -> Result<Com, String> {
        unsafe {
            // Apartment-threaded, as cpal's own calls; "already initialised
            // otherwise" is fine too.
            CoInitializeEx(null_mut(), 2);
            let mut p = null_mut();
            ok(CoCreateInstance(clsid, null_mut(), CLSCTX_ALL, iid, &mut p), "CoCreateInstance")?;
            Ok(Com(p))
        }
    }

    pub struct Endpoint {
        pub name: String,
        /// The endpoint id, NUL-terminated UTF-16.
        pub id: Vec<u16>,
        dev: Com,
    }

    unsafe fn wide(p: *const u16) -> Vec<u16> {
        let mut v = Vec::new();
        let mut i = 0;
        while *p.add(i) != 0 {
            v.push(*p.add(i));
            i += 1;
        }
        v.push(0);
        v
    }

    fn property(dev: &Com, key: &PropKey) -> Result<PropVariant, String> {
        unsafe {
            let mut store = null_mut();
            let open: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hr = std::mem::transmute(slot(dev.0, 4));
            ok(open(dev.0, 0, &mut store), "OpenPropertyStore")?;
            let store = Com(store);
            let mut v = PropVariant { vt: 0, _r: [0; 3], a: 0, b: 0 };
            let get: unsafe extern "system" fn(*mut c_void, *const PropKey, *mut PropVariant) -> Hr = std::mem::transmute(slot(store.0, 5));
            ok(get(store.0, key, &mut v), "IPropertyStore::GetValue")?;
            Ok(v)
        }
    }

    /// Every active endpoint, outputs and captures.
    pub fn endpoints() -> Result<Vec<Endpoint>, String> {
        let e = create(&CLSID_ENUMERATOR, &IID_ENUMERATOR)?;
        let mut out = Vec::new();
        unsafe {
            let mut coll = null_mut();
            let enumerate: unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> Hr = std::mem::transmute(slot(e.0, 3));
            ok(enumerate(e.0, 2, 1, &mut coll), "EnumAudioEndpoints")?;
            let coll = Com(coll);
            let mut n = 0u32;
            let count: unsafe extern "system" fn(*mut c_void, *mut u32) -> Hr = std::mem::transmute(slot(coll.0, 3));
            ok(count(coll.0, &mut n), "GetCount")?;
            let item: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> Hr = std::mem::transmute(slot(coll.0, 4));
            for i in 0..n {
                let mut d = null_mut();
                ok(item(coll.0, i, &mut d), "Item")?;
                let dev = Com(d);
                let mut idp: *mut u16 = null_mut();
                let get_id: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> Hr = std::mem::transmute(slot(dev.0, 5));
                ok(get_id(dev.0, &mut idp), "GetId")?;
                let id = wide(idp);
                CoTaskMemFree(idp as *mut c_void);
                let mut v = property(&dev, &PKEY_FRIENDLY_NAME)?;
                let name = if v.vt == 31 { String::from_utf16_lossy(&wide(v.a as *const u16)[..]).trim_end_matches('\0').to_string() } else { "?".into() };
                PropVariantClear(&mut v);
                out.push(Endpoint { name, id, dev });
            }
        }
        Ok(out)
    }

    pub fn endpoint(name: &str) -> Result<Endpoint, String> {
        let mut v: Vec<Endpoint> = endpoints()?.into_iter().filter(|e| e.name == name).collect();
        match v.len() {
            1 => Ok(v.remove(0)),
            n => Err(format!("{n} active endpoints named {name}")),
        }
    }

    unsafe fn format_at(p: *const u8) -> Vec<u8> {
        let extra = std::ptr::read_unaligned(p.add(16) as *const u16) as usize;
        std::slice::from_raw_parts(p, 18 + extra).to_vec()
    }

    /// The endpoint's device format as stored (PKEY_AudioEngine_DeviceFormat).
    pub fn stored_format(ep: &Endpoint) -> Result<Vec<u8>, String> {
        let mut v = property(&ep.dev, &PKEY_DEVICE_FORMAT)?;
        // VT_BLOB: the size, then the data.
        let f = if v.vt == 65 && v.b != 0 { Ok(unsafe { format_at(v.b as *const u8) }) } else { Err(format!("no stored format (type {})", v.vt)) };
        unsafe { PropVariantClear(&mut v) };
        f
    }

    /// The device format and the mix format, through the policy interface.
    pub fn policy_format(id: &[u16]) -> Result<(Vec<u8>, Vec<u8>), String> {
        let p = create(&CLSID_POLICY, &IID_POLICY)?;
        unsafe {
            let mut m: *mut u8 = null_mut();
            let mix: unsafe extern "system" fn(*mut c_void, *const u16, *mut *mut u8) -> Hr = std::mem::transmute(slot(p.0, 3));
            ok(mix(p.0, id.as_ptr(), &mut m), "GetMixFormat")?;
            let mixf = format_at(m);
            CoTaskMemFree(m as *mut c_void);
            let mut d: *mut u8 = null_mut();
            let dev: unsafe extern "system" fn(*mut c_void, *const u16, i32, *mut *mut u8) -> Hr = std::mem::transmute(slot(p.0, 4));
            ok(dev(p.0, id.as_ptr(), 0, &mut d), "GetDeviceFormat")?;
            let devf = format_at(d);
            CoTaskMemFree(d as *mut c_void);
            Ok((devf, mixf))
        }
    }

    /// Sets the endpoint's default (device) format and its mix format.
    pub fn set_format(id: &[u16], dev: &[u8], mix: &[u8]) -> Result<(), String> {
        let p = create(&CLSID_POLICY, &IID_POLICY)?;
        unsafe {
            let set: unsafe extern "system" fn(*mut c_void, *const u16, *const u8, *const u8) -> Hr = std::mem::transmute(slot(p.0, 6));
            ok(set(p.0, id.as_ptr(), dev.as_ptr(), mix.as_ptr()), "SetDeviceFormat")
        }
    }

    /// The same format at another rate.
    pub fn with_rate(f: &[u8], rate: u32) -> Vec<u8> {
        let mut f = f.to_vec();
        let align = u16::from_le_bytes([f[12], f[13]]) as u32;
        f[4..8].copy_from_slice(&rate.to_le_bytes());
        f[8..12].copy_from_slice(&(rate * align).to_le_bytes());
        f
    }

    pub fn describe(f: &[u8]) -> String {
        let u16_at = |i: usize| u16::from_le_bytes([f[i], f[i + 1]]);
        let rate = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
        let (tag, ch, bits) = (u16_at(0), u16_at(2), u16_at(14));
        // WAVE_FORMAT_EXTENSIBLE: the valid bits and the subformat's first field.
        let (kind, valid) = if tag == 0xFFFE && f.len() >= 40 { (u16_at(24), u16_at(18)) } else { (tag, bits) };
        let kind = match kind {
            1 => "PCM",
            3 => "float",
            _ => "other",
        };
        format!("{rate} Hz, {valid}-bit {kind} (in {bits}), {ch} ch")
    }

    pub fn volume(ep: &Endpoint) -> Result<String, String> {
        unsafe {
            let mut p = null_mut();
            let activate: unsafe extern "system" fn(*mut c_void, *const Guid, u32, *mut c_void, *mut *mut c_void) -> Hr = std::mem::transmute(slot(ep.dev.0, 3));
            ok(activate(ep.dev.0, &IID_ENDPOINT_VOLUME, CLSCTX_ALL, null_mut(), &mut p), "Activate")?;
            let v = Com(p);
            let f32_get: unsafe extern "system" fn(*mut c_void, *mut f32) -> Hr = std::mem::transmute(slot(v.0, 8));
            let (mut level, mut scalar) = (0f32, 0f32);
            ok(f32_get(v.0, &mut level), "GetMasterVolumeLevel")?;
            let f32_get: unsafe extern "system" fn(*mut c_void, *mut f32) -> Hr = std::mem::transmute(slot(v.0, 9));
            ok(f32_get(v.0, &mut scalar), "GetMasterVolumeLevelScalar")?;
            let mut n = 0u32;
            let count: unsafe extern "system" fn(*mut c_void, *mut u32) -> Hr = std::mem::transmute(slot(v.0, 5));
            ok(count(v.0, &mut n), "GetChannelCount")?;
            let chan: unsafe extern "system" fn(*mut c_void, u32, *mut f32) -> Hr = std::mem::transmute(slot(v.0, 12));
            let mut per = Vec::new();
            for i in 0..n {
                let mut x = 0f32;
                ok(chan(v.0, i, &mut x), "GetChannelVolumeLevel")?;
                per.push(format!("{x:+.4}"));
            }
            let mut mute = 0i32;
            let get_mute: unsafe extern "system" fn(*mut c_void, *mut i32) -> Hr = std::mem::transmute(slot(v.0, 15));
            ok(get_mute(v.0, &mut mute), "GetMute")?;
            let mut hw = 0u32;
            let support: unsafe extern "system" fn(*mut c_void, *mut u32) -> Hr = std::mem::transmute(slot(v.0, 19));
            ok(support(v.0, &mut hw), "QueryHardwareSupport")?;
            let (mut lo, mut hi, mut step) = (0f32, 0f32, 0f32);
            let range: unsafe extern "system" fn(*mut c_void, *mut f32, *mut f32, *mut f32) -> Hr = std::mem::transmute(slot(v.0, 20));
            ok(range(v.0, &mut lo, &mut hi, &mut step), "GetVolumeRange")?;
            Ok(format!(
                "master {level:+.4} dB (scalar {scalar:.4}), channels [{}] dB, mute {}, range {lo:+.2}..{hi:+.2} dB step {step:.4}, hardware support mask 0x{hw:X} (1 volume, 2 mute, 4 meter)",
                per.join(", "),
                mute != 0
            ))
        }
    }

    /// The local time, to the millisecond.
    pub fn now() -> String {
        let mut t = [0u16; 8];
        unsafe { GetLocalTime(&mut t) };
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} local", t[0], t[1], t[3], t[4], t[5], t[6], t[7])
    }
}

// ───────────── the tool's own proof ─────────────

/// The analysis on made-up recordings, no device: a clean A/A (the signal
/// itself, and the signal through a -3.01 dB 24-bit path) must null, and
/// each planted fault must be caught by the check meant for it. Writes the
/// output to the paths given, too.
fn selftest() {
    let mut rep = String::new();
    let mut fails = 0;
    let mut check = |rep: &mut String, what: &str, pass: bool| {
        let _ = writeln!(rep, "{} {what}", if pass { "PASS" } else { "FAIL" });
        fails += usize::from(!pass);
    };
    let rate = 48_000;
    let (sig, _) = test_signal(rate);
    let lag = 12_345usize;
    let path = |x: &[f32], g: f64, q24: bool| -> Vec<f32> {
        let mut c = vec![0f32; lag];
        c.extend(x.iter().map(|&v| {
            let y = v as f64 * g;
            (if q24 { (y * 8_388_608.0).round() / 8_388_608.0 } else { y }) as f32
        }));
        c.extend(std::iter::repeat_n(0.0, rate as usize));
        c
    };
    let g = std::f64::consts::FRAC_1_SQRT_2;

    let _ = writeln!(rep, "# A/A 1: the test file recorded as itself");
    let n = null_stats(&path(&sig, 1.0, false), &sig, rate, &mut rep).unwrap();
    check(&mut rep, "lag found exactly, every sample bit-equal, gain 0 dB, no drift", n.lag == lag && n.exact == sig.len() && n.gain_db == 0.0 && n.drift == 0);

    let _ = writeln!(rep, "# A/A 2: through a 1/sqrt(2) gain and 24-bit rounding (the M2's loopback at 48 kHz)");
    let n = null_stats(&path(&sig, g, true), &sig, rate, &mut rep).unwrap();
    check(&mut rep, "gain -3.0103 dB, residual (gain off) under -140 dBFS, no drift", n.lag == lag && (n.gain_db + 3.0103).abs() < 1e-3 && n.peak_g < -140.0 && n.rms_g < -145.0 && n.drift == 0);

    let _ = writeln!(rep, "# fault 1: one -60 dBFS click planted at 6.000 s");
    let mut c = path(&sig, g, true);
    c[lag + 6 * rate as usize] += 1e-3;
    let n = null_stats(&c, &sig, rate, &mut rep).unwrap();
    check(&mut rep, "found at 6.000 s, residual peak (gain off) -60 dBFS", (n.worst_at - 6.0).abs() < 1e-6 && (n.peak_g + 60.0).abs() < 0.1);

    let _ = writeln!(rep, "# fault 2: one sample dropped at 7.000 s (a lost frame)");
    let mut c = path(&sig, g, true);
    c.remove(lag + 7 * rate as usize);
    let n = null_stats(&c, &sig, rate, &mut rep).unwrap();
    check(&mut rep, "drift -1 frame", n.drift == -1);

    let _ = writeln!(rep, "# fault 3: a 0.1 dB louder path");
    let n = null_stats(&path(&sig, 10f64.powf(0.1 / 20.0), true), &sig, rate, &mut rep).unwrap();
    check(&mut rep, "gain +0.100 dB", (n.gain_db - 0.1).abs() < 1e-3);

    let _ = writeln!(rep, "# fault 4: the signal 0.2 dB louder from 5 s on (a level step)");
    let mut c = path(&sig, g, true);
    for v in &mut c[lag + 5 * rate as usize..] {
        *v *= 10f32.powf(0.2 / 20.0);
    }
    let n = null_stats(&c, &sig, rate, &mut rep).unwrap();
    check(&mut rep, "residual (gain off) above -60 dBFS", n.peak_g > -60.0);

    let ref48 = offline(48_000, true, 512, SONG_SECS);
    let _ = writeln!(rep, "# onsets A/A: the 48 kHz render against itself");
    let (c0, off) = measure(&ref48, 48_000, &ref48, &mut rep);
    check(&mut rep, "pitch 0 cents, every onset error 0", c0.abs() < 1e-3 && off.as_ref().is_some_and(|o| o.iter().all(|v| v.abs() < 1e-9)));

    let _ = writeln!(rep, "# fault 5: one sample inserted at 10.000 s (the notes after it late)");
    let mut x = ref48.clone();
    x.insert(10 * 48_000, x[10 * 48_000]);
    x.pop();
    let (_, off) = measure(&x, 48_000, &ref48, &mut rep);
    let late = off.as_ref().map(|o| o.iter().zip(STARTS).filter(|(v, s)| *s as f64 / 1920.0 > 10.0 && (*v - 1.0).abs() < 1e-3).count());
    let early = off.as_ref().map(|o| o.iter().zip(STARTS).filter(|(v, s)| (*s as f64 / 1920.0) < 10.0 && v.abs() < 1e-9).count());
    let after = STARTS.iter().filter(|&&s| s as f64 / 1920.0 > 10.0).count();
    check(&mut rep, "the notes after 10 s are +1.000 sample late, the ones before exact", late == Some(after) && early == Some(STARTS.len() - after));

    let _ = writeln!(rep, "# fault 6: the song 5 cents sharp (read at 48 kHz, made at 48,138.9 Hz)");
    let sharp = 48_000.0 * 2f64.powf(5.0 / 1200.0);
    let x: Vec<f32> = (0..ref48.len())
        .map(|i| {
            let t = i as f64 * sharp / 48_000.0;
            let (k, fr) = (t as usize, t.fract() as f32);
            if k + 1 < ref48.len() {
                ref48[k] * (1.0 - fr) + ref48[k + 1] * fr
            } else {
                0.0
            }
        })
        .collect();
    let (c5, _) = measure(&x, 48_000, &ref48, &mut rep);
    check(&mut rep, "pitch +5.0 cents", (c5 - 5.0).abs() < 0.05);

    let _ = writeln!(rep, "\n{} check(s) failed", fails);
    println!("{rep}");
    for p in std::env::args().skip(2) {
        std::fs::write(&p, &rep).unwrap();
    }
    if fails > 0 {
        std::process::exit(1);
    }
}

// ───────────── analysis ─────────────

/// What a null found (for `selftest`'s checks).
struct Null {
    lag: usize,
    exact: usize,
    gain_db: f64,
    /// The best lag at the end minus the one at the start, frames.
    drift: i64,
    /// The residual with the gain taken off, dBFS.
    rms_g: f64,
    peak_g: f64,
    /// Where the residual (as recorded) is largest, s.
    worst_at: f64,
}

/// Aligns `cap` with `want` (capture frame = want frame + lag) and reports
/// the null: residual level, exactness, gain, drift, clipping.
fn null(cap: &[f32], want: &[f32], rate: u32, rep: &mut String) -> Option<usize> {
    null_stats(cap, want, rate, rep).map(|n| n.lag)
}

fn null_stats(cap: &[f32], want: &[f32], rate: u32, rep: &mut String) -> Option<Null> {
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
    let res_g: Vec<f32> = got.iter().zip(want).map(|(a, b)| (*a as f64 - g * *b as f64) as f32).collect();
    if (g - 1.0).abs() > 1e-6 {
        // A gain in the path (an OS volume below full): the null with it taken off.
        let _ = writeln!(rep, "  with the gain taken off: residual rms {:.1} dBFS, peak {:.1} dBFS", db(rms(&res_g)), db(peak(&res_g)));
    }
    // Where the residual is largest, and what it holds.
    let (imax, vmax) = res.iter().enumerate().fold((0, 0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m });
    if vmax > lsb {
        let _ = writeln!(rep, "  largest difference {:.3e} at {:.4} s (want {:.6}, got {:.6})", vmax, imax as f64 / r, want[imax], got[imax]);
    }
    // With a gain in the path the difference above is the gain's; a fault
    // shows where the residual with the gain off is largest.
    let (gmax, gv) = res_g.iter().enumerate().fold((0, 0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m });
    if (g - 1.0).abs() > 1e-6 && gv > 0.0 {
        let _ = writeln!(rep, "  largest difference with the gain off {:.3e} at {:.4} s", gv, gmax as f64 / r);
    }
    let worst = if (g - 1.0).abs() > 1e-6 { gmax } else { imax };
    Some(Null { lag: lag_u, exact, gain_db: 20.0 * g.log10(), drift: lag_end - lag, rms_g: db(rms(&res_g)), peak_g: db(peak(&res_g)), worst_at: worst as f64 / r })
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
