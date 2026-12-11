//! XP3 (the owner, d-2026-12-10-39 4): the NES side's export bypasses the
//! whole of Main, its devices (and their envelopes), its fader and the
//! fader's envelope, as the NSF and ROM do. The authentic WAV is the console
//! mix bit for bit, whatever Main's chain and fader are. The Studio side
//! keeps Main (d-2026-12-10-29: Main's devices, then its gain, then the
//! safety limiter, last).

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
