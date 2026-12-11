//! XP3 (the owner, d-2026-12-10-39 4): the NES side's export bypasses the
//! whole of Main, its devices (and their envelopes), its fader and the
//! fader's envelope, as the NSF and ROM do. The authentic WAV is the console
//! mix bit for bit, whatever Main's chain and fader are. The Studio side
//! keeps Main (d-2026-12-10-29: Main's devices, then its gain, then the
//! safety limiter, last). The editor's NES side bypasses Main too
//! (the app sends `Command::MainBypass`, `xp3_app_tests`), so editor = WAV = console mix.

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::devices::{AudioEffect, Kind};
use ui::file::{self, Project};
use ui::game_export::{self as gx, Control, Options, Range, Stems};
use ui::notes::Note;
use ui::parts::Side;
use ui::side;
use ui::state::{Target, TICKS_PER_BAR};

const RATE: u32 = 48_000;

fn load(rel: &str) -> Project {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The demo band (Famicom + VRC6) with Main cleared (0 dB, no device, no
/// envelope) and a part with no voice (a studio track in the rack: the NES
/// side plays it silent, and the console renders through the studio hook).
fn console_mix() -> Project {
    let mut p = load("docs/songs/v13/demo_band.cartwave");
    assert_eq!(p.target, Target::FamicomVrc6);
    p.master_db = 0.0;
    let a = &mut p.arrangement;
    a.main_devices.audio.clear();
    a.automation.envs.remove(&(AutoOwner::Main, "main.gain".into()));
    let lane = a.insert_track(a.lanes.len(), chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x7F86E0));
    let id = a.add_clip(lane, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![Note { id: 1, start: 0, len: TICKS_PER_BAR / 2, pitch: 72, volume: None, fx: Default::default() }];
    c.next_note_id = 2;
    assert!(a.console(&a.lanes[lane], p.target).is_none(), "the part has no voice");
    p
}

/// Adds `e` to Main's chain with the named parameters set. Returns its id.
fn add_main(p: &mut Project, e: AudioEffect, set: &[(&str, f32)]) -> u32 {
    let a = &mut p.arrangement;
    let id = a.add_device(AutoOwner::Main, Kind::Audio(e), None).expect("added");
    let d = a.main_devices.audio.iter_mut().find(|d| d.id == id).unwrap();
    let params = ui::devices::engine_map::fx_kind(e).params();
    for &(name, v) in set {
        if let Some(i) = params.iter().position(|q| q.name == name) {
            d.values[i] = v;
        }
    }
    id
}

/// `console_mix` with a loud, busy Main: the fader at `db`, a gain envelope
/// (a dip in bar 2), and a Compressor with makeup, a Delay and a Reverb.
fn hot_main(db: f32) -> Project {
    let mut p = console_mix();
    p.master_db = db;
    add_main(&mut p, AudioEffect::Compressor, &[("Threshold", -30.0), ("Ratio", 4.0), ("Makeup", 12.0)]);
    add_main(&mut p, AudioEffect::Delay, &[("Mix", 50.0)]);
    add_main(&mut p, AudioEffect::Reverb, &[("Mix", 40.0), ("Decay", 4.0)]);
    let b = TICKS_PER_BAR;
    *p.arrangement.automation.edit(&(AutoOwner::Main, "main.gain".into())) =
        Envelope::new(vec![Pt::new(0, db), Pt::new(b, db), Pt::new(2 * b, -18.0), Pt::new(3 * b, db)]);
    p
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

/// The render behind the dialog's WAV (mix), on the NES side: identical
/// samples, the song and the loop, with Main's fader anywhere from -24 dB
/// to +12 dB, its devices and its gain envelope.
#[test]
fn the_nes_side_render_is_the_console_mix_whatever_main_is() {
    let reference = side::project_on(&console_mix(), Side::Nes);
    for range in [Range::Song, Range::Loop] {
        let (want, lw) = gx::render(&reference, RATE, 0, range, 2, None).unwrap();
        assert!(want.iter().any(|v| *v != 0.0), "{range:?}: the console mix is silent");
        for db in [-24.0, -6.0, 6.0, 12.0] {
            let p = side::project_on(&hot_main(db), Side::Nes);
            let (got, lg) = gx::render(&p, RATE, 0, range, 2, None).unwrap();
            assert_eq!((lg.channels, lg.total), (lw.channels, lw.total), "{range:?} at {db} dB: the layout changed");
            assert!(bits(&got) == bits(&want), "{range:?} at {db} dB: Main changed the NES side's render");
        }
    }
}

/// The files the dialog writes on the NES side (mix, loop split, channel
/// stems): byte for byte the console mix's, with a hot Main.
#[test]
fn the_nes_side_wav_files_are_the_console_mix_byte_for_byte() {
    let o = Options { range: Range::Loop, split: true, json: false, stems: Stems::Channels, ..Options::default() };
    let write = |p: &Project, tag: &str| {
        let dir = std::env::temp_dir().join(format!("cartwave-xp3-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let r = gx::export(&side::project_on(p, Side::Nes), &o, &dir, "song", &Control::default()).unwrap();
        let mut files: Vec<(String, Vec<u8>)> = r.files.iter().map(|f| (f.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(f).unwrap())).collect();
        files.sort();
        std::fs::remove_dir_all(&dir).ok();
        files
    };
    let want = write(&console_mix(), "ref");
    let got = write(&hot_main(9.0), "hot");
    assert!(want.len() > 1, "a mix and stems");
    assert_eq!(want.iter().map(|f| &f.0).collect::<Vec<_>>(), got.iter().map(|f| &f.0).collect::<Vec<_>>());
    for ((name, a), (_, b)) in want.iter().zip(&got) {
        assert_eq!(u16::from_le_bytes([a[22], a[23]]), 1, "{name}: the NES-side WAV stays mono (d-2026-12-10-39 4)");
        assert!(a == b, "{name}: Main changed the NES side's file");
    }
}

/// The Studio side keeps Main: the same project's Studio render moves with
/// Main's fader (the bypass is the NES side's only).
#[test]
fn the_studio_side_keeps_main() {
    let quiet = side::project_on(&console_mix(), Side::Studio);
    let mut down = quiet.clone();
    down.master_db = -12.0;
    let (a, _) = gx::render(&quiet, RATE, 0, Range::Song, 2, None).unwrap();
    let (b, _) = gx::render(&down, RATE, 0, Range::Song, 2, None).unwrap();
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let ratio = peak(&b) / peak(&a);
    assert!((ratio - 0.251).abs() < 0.01, "Main at -12 dB: peak ratio {ratio}");
}

/// The editor: the audio thread's core fed what the app sends (as
/// `device_chain_export`'s editor: the song, the rack, `FxSync`'s commands,
/// the Main bypass and fader, the console's 6502 engine), the first `frames` frames in
/// `callback`-frame callbacks, stereo, interleaved.
fn editor(p: &Project, callback: usize, frames: usize) -> Vec<f32> {
    use engine::core::{Core, Garbage};
    use engine::{rtrb, Command, ParamId};
    let a = &p.arrangement;
    let heard = side::voiced(a, p.target, &ui::tracks::audible(a, &p.mute, &p.solo));
    let (mut tx, rx) = rtrb::RingBuffer::new(1024);
    let (gtx, mut grx) = rtrb::RingBuffer::<Garbage>::new(64);
    let mut c = Core::new(RATE, rx, gtx, std::sync::Arc::new(engine::Shared::default()), std::time::Instant::now());
    let snap = a.song_snapshot(p.target, 1);
    let params = a.console_params(p.target);
    let mut cmds = vec![
        Command::Vrc6(p.target.vrc6()),
        Command::Bpm(p.bpm as f64),
        Command::Filter(p.filter),
        Command::LaneGains(a.gains(p.target)),
        Command::LoopStart(0.0),
        Command::LoopEnd(ui::NO_LOOP_TICKS),
        Command::Mute(ui::tracks::console_mute(a, p.target, &heard)),
        Command::Solo(0),
    ];
    for lane in 0..engine::LANES {
        for &id in ParamId::for_lane(lane) {
            cmds.push(Command::Param { lane: lane as u8, id, value: params.get(lane, id) as i8 });
        }
    }
    cmds.push(Command::Song(Box::new(snap.clone())));
    let shape = a.rack_shape(p.target);
    if !shape.is_empty() {
        cmds.push(Command::Rack(ui::tracks::build_rack(&shape, &mut Vec::new(), a, &heard)));
    }
    cmds.extend(ui::devices::engine_map::FxSync::new().sync(a, p.target, RATE as f64));
    // The app's `sync_tracks`: Main bypassed on the NES side (XP3).
    cmds.push(Command::MainBypass(p.target != Target::None));
    cmds.push(Command::MasterGain(ui::state::db_to_gain(p.master_db)));
    if let Some(live) = ui::offline::live_console(p, &snap, RATE, &heard, p.bpm as f64, 0.0, ui::NO_LOOP_TICKS) {
        cmds.push(Command::Console(live.expect("compiles")));
    }
    cmds.push(Command::Play);
    for cmd in cmds {
        assert!(tx.push(cmd).is_ok());
    }
    let mut out = Vec::with_capacity(frames * 2 + callback * 2);
    let mut buf = vec![0f32; callback * 2];
    while out.len() < frames * 2 {
        c.process(&mut buf, 2, 30_000_000);
        while grx.pop().is_ok() {}
        out.extend_from_slice(&buf);
    }
    out.truncate(frames * 2);
    out
}

/// The editor's NES side plays the console mix with a hot Main (fader,
/// gain envelope, Compressor, Delay, Reverb): its two sides are equal and
/// each is, bit for bit, the NES side's WAV render and the editor's own
/// render of the project with Main cleared, at three callback sizes.
#[test]
fn the_editor_nes_side_is_the_wav_and_the_console_mix() {
    let hot = side::project_on(&hot_main(9.0), Side::Nes);
    let plain = side::project_on(&console_mix(), Side::Nes);
    // What the dialog's WAV renders: the parts heard on the NES side (a part
    // with no voice is silent, `side::voiced`).
    let heard = side::voiced(&hot.arrangement, hot.target, &gx::heard_for_mask(&hot, 0));
    let (wav, _) = gx::render_heard(&hot, RATE, &heard, Range::Song, 2, None).unwrap();
    let frames = (6 * RATE as usize).min(wav.len());
    let wav = &wav[..frames];
    assert!(wav.iter().any(|v| *v != 0.0), "the console mix is silent");
    for callback in [256, 441, 512] {
        let ed = editor(&hot, callback, frames);
        assert!(ed.chunks(2).all(|f| f[0].to_bits() == f[1].to_bits()), "{callback}: the editor's NES side is dual mono");
        let left: Vec<f32> = ed.chunks(2).map(|f| f[0]).collect();
        assert!(bits(&left) == bits(wav), "{callback}-frame editor: not the NES side's WAV");
        assert!(bits(&ed) == bits(&editor(&plain, callback, frames)), "{callback}-frame editor: Main changed the NES side");
    }
}

/// The editor's Studio side keeps Main: the hot Main changes what it plays.
#[test]
fn the_editor_studio_side_keeps_main() {
    let frames = 2 * RATE as usize;
    let hot = editor(&side::project_on(&hot_main(-12.0), Side::Studio), 512, frames);
    let plain = editor(&side::project_on(&console_mix(), Side::Studio), 512, frames);
    assert!(bits(&hot) != bits(&plain), "Main is in the Studio side");
}
