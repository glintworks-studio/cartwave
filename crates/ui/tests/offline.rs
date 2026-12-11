//! The offline renders (the golden render, the WAV export, the game export,
//! the app's demo render) against reference copies of the loops they had
//! before they shared one module: the same samples, bit for bit. Each one's
//! block size, where it stops and how it starts are part of its sound (the
//! Main level fades over the first block; a held note releases at the stop),
//! so the copies here spell them out.

use engine::chip::player::Player;
use ui::file::{self, Project};
use ui::game_export::{self as gx, Range};
use ui::state::{PPQ, TICKS_PER_BAR};
use ui::{export, render, tracks};

fn song(name: &str) -> Project {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs");
    file::load(&root.join(format!("{name}.chipdaw"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Cut to two and a bit bars: ends inside a block, and with notes still held.
fn short(mut p: Project) -> Project {
    p.loop_start_ticks = TICKS_PER_BAR / 2;
    p.loop_end_ticks = 2 * TICKS_PER_BAR + PPQ / 3;
    p
}

/// What can differ between the paths: mono and stereo, locked and studio
/// tracks, the Main off 0 dB (its fade depends on the block size), a Main
/// envelope, mute and solo, imported samples, another tempo.
fn projects() -> Vec<(&'static str, Project)> {
    use ui::automation::{AutoOwner, Envelope, Pt};
    let mut v = vec![
        ("locked", short(song("scale_test"))),
        ("locked showcase (its own sample)", short(song("v9/showcase"))),
        ("studio, Main -2 dB", short(song("v8/v7_studio_showcase"))),
        ("stereo", short(song("v9/v8_studio_unison_panned"))),
        ("arpeggios", short(song("v9/v9_arp_speed"))),
    ];
    let mut p = short(song("v9/v8_studio_unison_panned"));
    p.master_db = -9.0;
    p.bpm = 97.0;
    v.push(("stereo, Main -9 dB, 97 BPM", p));
    let mut p = short(song("scale_test"));
    p.master_db = f32::NEG_INFINITY;
    v.push(("Main at -inf", p));
    let mut p = short(song("scale_test"));
    *p.arrangement.automation.edit(&(AutoOwner::Main, "main.gain".into())) = Envelope::new(vec![Pt::new(0, -12.0), Pt::new(2 * TICKS_PER_BAR, 0.0)]);
    v.push(("a Main envelope", p));
    let mut p = short(song("v9/demo_band"));
    p.mute.set(p.arrangement.lanes[0].id, true);
    v.push(("a muted track", p));
    let mut p = short(song("scale_test"));
    p.solo.set(p.arrangement.lanes[2].id, true);
    v.push(("a soloed track", p));
    v
}

fn heard(p: &Project) -> Vec<bool> {
    tracks::audible(&p.arrangement, &p.mute, &p.solo)
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

fn same(what: &str, got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), want.len(), "{what}: length");
    let first = bits(got).iter().zip(&bits(want)).position(|(a, b)| a != b);
    assert_eq!(first, None, "{what}: the first different sample");
}

// ── the reference copies ──

fn old_render(p: &Project, secs: f64) -> Vec<f32> {
    let (mut m, snap) = tracks::offline_mixdown(p, 48_000, &heard(p), false);
    m.player.set_loop_end(p.loop_end_ticks as f64);
    m.player.play();
    let mut out = vec![0f32; (secs * 48_000.0) as usize];
    // T49: a console project plays through our 6502 engine.
    ui::offline::console_engine(p, &mut m, &snap, out.len(), None);
    for chunk in out.chunks_mut(512) {
        m.render(&snap, chunk);
    }
    out
}

fn old_export(p: &Project, max_seconds: f64) -> Vec<f32> {
    let (mut m, snap) = tracks::offline_mixdown(p, 48_000, &heard(p), true);
    m.player.set_loop_end(1.0e12);
    let seconds = p.loop_end_ticks as f64 / (PPQ as f64) * 60.0 / p.bpm as f64;
    let frames = ((seconds + 2.0).min(max_seconds) * 48_000.0) as usize;
    let mut out = vec![0f32; frames];
    m.player.play();
    let song_frames = (seconds * 48_000.0) as usize;
    ui::offline::console_engine(p, &mut m, &snap, frames, Some(song_frames.div_ceil(4096) * 4096));
    let mut done = 0;
    while done < frames {
        let n = 4096.min(frames - done);
        if done >= song_frames && m.player.playing() {
            m.player.stop();
        }
        m.render(&snap, &mut out[done..done + n]);
        done += n;
    }
    out
}

fn old_export_channels(p: &Project) -> (Vec<f32>, u16) {
    if tracks::channels(&p.arrangement, p.target) == 1 {
        return (old_export(p, 3600.0), 1);
    }
    let (mut m, snap) = tracks::offline_mixdown(p, 48_000, &heard(p), true);
    m.player.set_loop_end(1.0e12);
    let seconds = p.loop_end_ticks as f64 / (PPQ as f64) * 60.0 / p.bpm as f64;
    let frames = ((seconds + 2.0).min(3600.0) * 48_000.0) as usize;
    let song_frames = (seconds * 48_000.0) as usize;
    let mut out = Vec::new();
    let (mut l, mut r) = (vec![0f32; 4096], vec![0f32; 4096]);
    m.player.play();
    ui::offline::console_engine(p, &mut m, &snap, frames, Some(song_frames.div_ceil(4096) * 4096));
    let mut done = 0;
    while done < frames {
        let n = 4096.min(frames - done);
        if done >= song_frames && m.player.playing() {
            m.player.stop();
        }
        m.render_stereo(&snap, &mut l[..n], &mut r[..n]);
        out.extend(l[..n].iter().zip(&r[..n]).flat_map(|(a, b)| [*a, *b]));
        done += n;
    }
    (out, 2)
}

fn old_game(p: &Project, rate: u32, heard: &[bool], range: Range, passes: usize) -> Vec<f32> {
    let (mut m, snap) = tracks::offline_mixdown(p, rate, heard, true);
    // T49b: a stem of a console project plays the mix's console with the
    // other channels silent at their gains.
    if p.target != ui::target::Target::None {
        // XP3 (d-2026-12-10-39 4): the NES side's export bypasses the whole
        // of Main (devices, gain, the gain's envelope).
        m.set_main_bypass(true);
        let a = &p.arrangement;
        let (mix, stem) = (tracks::console_mute(a, p.target, &tracks::audible(a, &p.mute, &p.solo)), tracks::console_mute(a, p.target, heard));
        m.player.driver.mute = mix & stem;
        let mut g = a.gains(p.target);
        let mut start = [1.0; 8];
        for (lane, (g, s)) in g.iter_mut().zip(&mut start).enumerate() {
            if stem & !mix & (1 << lane) != 0 {
                (*g, *s) = (0.0, 0.0);
            }
        }
        // T49b: the stem's own share of the power-up level, then its gains.
        m.player.synth.preset_gains(start);
        m.player.synth.set_gains(g);
    }
    let channels = tracks::channels(&p.arrangement, p.target);
    // T5: the samples between two song positions follow the tempo
    // automation (song.tempo) where the song has one, else `p.bpm`.
    let samples = |from: f64, to: f64| ui::tempo::samples(p, from, to, rate);
    let run = |pl: &mut engine::Mixdown, out: &mut Vec<f32>, n: usize| {
        let mut done = 0;
        let (mut l, mut r) = (vec![0f32; 4096], vec![0f32; 4096]);
        while done < n {
            let k = 4096.min(n - done);
            if channels == 1 {
                let at = out.len();
                out.resize(at + k, 0.0);
                pl.render(&snap, &mut out[at..]);
            } else {
                pl.render_stereo(&snap, &mut l[..k], &mut r[..k]);
                out.extend(l[..k].iter().zip(&r[..k]).flat_map(|(a, b)| [*a, *b]));
            }
            done += k;
        }
    };
    let mut out = Vec::new();
    match range {
        Range::Loop => {
            let (ls, le) = gx::loop_ticks(p);
            let intro = samples(0.0, ls as f64);
            let len = samples(ls as f64, le as f64).max(1);
            m.player.set_loop_start(ls as f64);
            m.player.set_loop_end(le as f64);
            m.player.play();
            // T49b: a console project plays through our 6502 engine.
            ui::offline::console_engine(p, &mut m, &snap, intro + 2 * len, None);
            run(&mut m, &mut out, intro + len);
            let latch = m.clone();
            for _ in 1..passes.max(2) {
                let mut q = latch.clone();
                run(&mut q, &mut out, len);
            }
        }
        Range::Song | Range::Selection { .. } => {
            let (start, end) = match range {
                Range::Selection { start, end } => (start, end.max(start + 1)),
                _ => (0, ui::export::song_end_ticks(p).max(PPQ)),
            };
            m.player.set_loop_end(1.0e12);
            m.player.seek(start as f64);
            m.player.play();
            let body = samples(start as f64, end as f64);
            ui::offline::console_engine(p, &mut m, &snap, body + 2 * rate as usize, Some(body));
            run(&mut m, &mut out, body);
            m.player.stop();
            run(&mut m, &mut out, (2.0 * rate as f64) as usize);
        }
    }
    out
}

/// The app's `--render-demo`: the console alone, set up by hand.
fn old_demo(mode: engine::FilterMode, secs: f64) -> (Vec<f32>, [u32; 8]) {
    let song = ui::mock::demo_arrangement().song_snapshot(ui::state::Target::FamicomVrc6, 1);
    let mut p = Box::new(Player::new(48_000.0));
    p.set_bpm(150.0);
    p.synth.set_filter(mode);
    p.play();
    let mut out = vec![0f32; (secs * 48_000.0) as usize];
    for chunk in out.chunks_mut(512) {
        p.render(&song.view(), chunk);
    }
    (out, p.driver.note_ons)
}

// ── the tests ──

#[test]
fn the_golden_render_is_its_own_loop() {
    for (name, p) in projects() {
        // Past the loop end, and not a whole number of blocks.
        let want = old_render(&p, 4.3217);
        same(name, &render::render(&p, 4.3217), &want);
        assert!(name.contains("-inf") || want.iter().any(|v| v.abs() > 0.01), "{name} is silent: it proves nothing");
    }
    same("no samples", &render::render(&song("scale_test"), 0.0), &[]);
}

#[test]
fn the_wav_export_is_its_own_loop() {
    for (name, p) in projects() {
        same(name, &export::render(&p), &old_export(&p, 3600.0));
        let (x, ch) = export::render_channels(&p);
        let (want, want_ch) = old_export_channels(&p);
        assert_eq!(ch, want_ch, "{name}: channels");
        same(name, &x, &want);
    }
    let p = short(song("scale_test"));
    for secs in [0.0, 0.05, 3.0] {
        same("cut off", &export::render_limited(&p, secs), &old_export(&p, secs));
    }
    let stereo = projects().iter().filter(|(_, p)| tracks::channels(&p.arrangement, p.target) == 2).count();
    assert!(stereo >= 2, "the stereo path ran on {stereo} projects");
}

#[test]
fn the_game_export_is_its_own_loop() {
    for (name, p) in projects() {
        let h = heard(&p);
        for (rate, range, passes) in [
            (48_000, Range::Loop, 2),
            (44_100, Range::Loop, 3),
            (44_100, Range::Song, 2),
            (48_000, Range::Selection { start: PPQ + 7, end: TICKS_PER_BAR + 13 }, 2),
            (48_000, Range::Selection { start: PPQ, end: PPQ }, 2),
        ] {
            let (x, l) = gx::render_heard(&p, rate, &h, range, passes, None).unwrap();
            same(&format!("{name} {rate} {range:?}"), &x, &old_game(&p, rate, &h, range, passes));
            assert_eq!(x.len(), l.total * l.channels as usize, "{name} {range:?}: the layout's length");
        }
        // A stem.
        let n = p.arrangement.lanes.len();
        let one: Vec<bool> = (0..n).map(|i| i == 1).collect();
        let (x, _) = gx::render_heard(&p, 48_000, &one, Range::Loop, 2, None).unwrap();
        same(&format!("{name}: a stem"), &x, &old_game(&p, 48_000, &one, Range::Loop, 2));
    }
}

#[test]
fn the_game_export_reports_progress_and_cancels() {
    use std::sync::atomic::Ordering;
    let p = short(song("scale_test"));
    for range in [Range::Loop, Range::Song] {
        let c = gx::Control::default();
        // A track's share of the export: from 0.25, half of it.
        gx::render(&p, 48_000, 0, range, 2, Some((&c, 0.25, 0.5))).unwrap();
        assert_eq!(c.permille.load(Ordering::Relaxed), 750, "{range:?}: the end of its share");
        c.cancel.store(true, Ordering::Relaxed);
        let e = gx::render(&p, 48_000, 0, range, 2, Some((&c, 0.0, 1.0))).unwrap_err();
        assert_eq!(e, gx::CANCELLED);
    }
}

/// What `--render-demo` runs (`app::render_demo`), against its own loop.
#[test]
fn the_demo_render_is_its_own_loop() {
    use ui::offline::{self, Console, Span, Start, Stop};
    let song = ui::mock::demo_arrangement().song_snapshot(ui::state::Target::FamicomVrc6, 1);
    for mode in [engine::FilterMode::Nes, engine::FilterMode::Famicom, engine::FilterMode::Off] {
        let mut p = Box::new(Player::new(48_000.0));
        p.set_bpm(150.0);
        p.synth.set_filter(mode);
        Start::default().play(&mut p);
        let frames = (3.3 * 48_000.0) as usize;
        let x = offline::render(&mut Console(&mut p, &song), Span { frames, block: 512, channels: 1, stop: Stop::Never });
        let (want, note_ons) = old_demo(mode, 3.3);
        same(&format!("{mode:?}"), &x, &want);
        assert_eq!(p.driver.note_ons, note_ons);
    }
}

/// The register log's loop (`examples/ab.rs`, which keeps its own because it
/// reads the driver between samples) is the same policies at one-frame blocks.
#[test]
fn one_frame_blocks_are_the_register_logs_loop() {
    use ui::offline::{self, Mix, Span, Start, Stop};
    let p = short(song("scale_test"));
    let (seconds, total) = {
        let s = p.loop_end_ticks as f64 / PPQ as f64 * 60.0 / p.bpm as f64;
        (s, ((s + 2.0) * 48_000.0) as usize)
    };
    let at = (seconds * 48_000.0) as usize;
    let (mut m, snap) = tracks::offline_mixdown(&p, 48_000, &heard(&p), true);
    m.player.set_loop_end(1.0e12);
    m.player.play();
    let mut want = vec![0f32; total];
    for i in 0..total {
        if i >= at && m.player.playing() {
            m.player.stop();
        }
        m.render(&snap, &mut want[i..i + 1]);
    }
    let (mut m, snap) = offline::mixdown(&p, 48_000, &heard(&p), true);
    Start { loop_end: Some(ui::NO_LOOP_TICKS), ..Default::default() }.play(&mut m.player);
    let x = offline::render(&mut Mix(&mut m, &snap), Span { frames: total, block: 1, channels: 1, stop: Stop::BlockFrom(at) });
    same("one-frame blocks", &x, &want);
}

/// One corpus file's game export, loop and song, against the reference copy;
/// the song's samples.
fn corpus_file(name: &str, p: &Project) -> Vec<f32> {
    let h = heard(p);
    let mut song = Vec::new();
    for range in [Range::Loop, Range::Song] {
        let (x, _) = gx::render_heard(p, 44_100, &h, range, 2, None).unwrap();
        same(&format!("{name} {range:?}"), &x, &old_game(p, 44_100, &h, range, 2));
        println!("corpus {name} {range:?}\t{:#018x}", render::hash(&x));
        song = x;
    }
    song
}

/// The corpus files an ordinary `cargo test` compares, uncut, from five format
/// versions.
const CORPUS_SUBSET: [&str; 5] = [
    "songs/v2/layout_0.chipdaw",
    "songs/v5/saw_rate_50_inexact.chipdaw",
    "songs/v7/v7_studio_panned.chipdaw",
    "songs/v8/v8_arps.chipdaw",
    "songs/v9/v9_vrc6_presets.chipdaw",
];

/// The game export of project files under `docs/` against the reference copy:
/// `CORPUS_SUBSET` in an ordinary run. The full comparison is run by hand (it
/// takes minutes): every project file that opens, and then the bytes of every
/// file the export writes for the five inputs of the identity gate (one line
/// each, to compare two builds; nothing asserts them):
/// `CARTWAVE_OFFLINE_CORPUS=all cargo test --release -p ui --test offline corpus -- --nocapture`
#[test]
fn the_corpus_game_exports_are_their_own_loop() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs");
    if engine::env::var("CARTWAVE_OFFLINE_CORPUS").as_deref() != Some("all") {
        for name in CORPUS_SUBSET {
            let p = file::load(&docs.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            let x = corpus_file(name, &p);
            assert!(x.iter().any(|v| v.abs() > 0.01), "{name} is silent: it proves nothing");
        }
        return;
    }
    let mut dirs = vec![docs.clone()];
    let mut files = Vec::new();
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                dirs.push(p);
            } else if p.extension().is_some_and(|x| x == file::EXTENSION || x == file::LEGACY_EXTENSION) {
                files.push(p);
            }
        }
    }
    files.sort();
    let mut n = 0;
    for f in &files {
        let Ok(p) = file::load(f) else { continue };
        corpus_file(&f.strip_prefix(&docs).unwrap().display().to_string(), &p);
        n += 1;
    }
    println!("corpus: {n} of {} project files", files.len());
    assert!(n > 300, "the corpus was found ({n})");

    let showcase = {
        let (root, midi) = (docs.join("songs"), |f: &str| std::fs::read(docs.join("songs").join(f)).unwrap());
        // As File > New from MIDI File… makes it, under the VRC6 (RT1: was the old arranger).
        let (mut p, _) = ui::voices::project_from_midi(&ui::midi::parse(&midi("showcase.mid")).unwrap(), ui::state::Target::FamicomVrc6).unwrap();
        p.loop_start_ticks = p.loop_end_ticks.saturating_sub(8 * TICKS_PER_BAR);
        let (pcm, sr) = ui::dpcm::read_wav(&std::fs::read(root.join("hey.wav")).unwrap()).unwrap();
        let slot = ui::dpcm::free_slot(&p.arrangement.samples).unwrap();
        let (s, _) = ui::dpcm::convert("hey", &pcm, sr, ui::dpcm::free_bytes(&p.arrangement.samples)).unwrap();
        p.arrangement.samples.resize(chip::samples::USER_SLOTS, None);
        p.arrangement.samples[slot] = Some(s);
        p
    };
    let o = gx::Options { range: Range::Loop, ..Default::default() };
    for (name, p, o) in [
        ("showcase", showcase, gx::Options { rate: 44_100, stems: gx::Stems::Channels, ..o.clone() }),
        ("studio", song("v7/v7_studio_fader_voices"), gx::Options { stems: gx::Stems::Channels, ..o.clone() }),
        ("demo", song("v7/demo_band"), gx::Options { stems: gx::Stems::Groups(gx::default_groups()), ..o.clone() }),
        ("panned", song("v7/v7_studio_panned"), gx::Options { stems: gx::Stems::Channels, ..o.clone() }),
        ("v2demo", song("v2/demo_band"), gx::Options { bits: 24, ..o.clone() }),
    ] {
        let dir = std::env::temp_dir().join(format!("cartwave-offline-{}-{name}", std::process::id()));
        let r = gx::export(&p, &o, &dir, name, &gx::Control::default()).unwrap();
        for f in &r.files {
            let b = std::fs::read(f).unwrap();
            // FNV-1a over the file, as `render::hash`.
            let h = b.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ *v as u64).wrapping_mul(0x0000_0100_0000_01b3));
            println!("file {name}/{}\t{} bytes\t{h:#018x}", f.file_name().unwrap().to_string_lossy(), b.len());
        }
        println!("notes {name}\t{:?}", r.notes);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Prints one line per path and project (`--nocapture`), to compare builds.
#[test]
fn print_hashes() {
    for (name, p) in projects() {
        let g = |range| render::hash(&gx::render(&p, 44_100, 0, range, 2, None).unwrap().0);
        println!(
            "{name}\t{:#018x}\t{:#018x}\t{:#018x}\t{:#018x}",
            render::hash(&render::render(&p, 4.3217)),
            render::hash(&export::render_channels(&p).0),
            g(Range::Loop),
            g(Range::Song)
        );
    }
    for mode in [engine::FilterMode::Nes, engine::FilterMode::Famicom, engine::FilterMode::Off] {
        let (x, n) = old_demo(mode, 3.3);
        println!("demo {mode:?}\t{:#018x}\t{n:?}", render::hash(&x));
    }
}
