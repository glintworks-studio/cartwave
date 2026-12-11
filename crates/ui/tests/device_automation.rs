//! DC9: an automated device parameter plays the same in the editor and in
//! the offline render (device-chain spec §6, §8 part 2; the batch plan's
//! exit for DC9), and K-07's routing: a console track with an audio effect
//! that is on plays as a studio track (spec §5).
//!
//! **The editor** here is the app's audio thread: `engine::core::Core` fed
//! the commands the app sends (`lib.rs`: the snapshot, the rack, the
//! console's controls and its 6502 engine, the Main gain, Play), in 512-frame
//! callbacks. **The offline render** is the WAV export's path
//! (`offline::mixdown`, `console_engine`, `render`). Both read the one song
//! snapshot (`Arrangement::song_snapshot`), where the device's envelopes
//! are (`Automation::engine_track`).
//!
//! The track's engine chain is attached on both sides by [`chain_of`], which
//! maps the UI's devices to the engine's as DC3's `devices/engine_map.rs`
//! will (DC3 owns that file; this mapping is the test's, index for index:
//! DC2's interface).

use std::sync::Arc;
use std::time::Instant;

use engine::core::{Core, Garbage};
use engine::{rtrb, Command, FxKind, ParamId};
use ui::automation::{AutoOwner, Envelope, Pt};
use ui::devices::{AudioEffect, Kind};
use ui::file::{self, Project};
use ui::offline::{self, Mix, Span, Start, Stop};
use ui::state::{db_to_gain, Target};

const RATE: u32 = 48_000;
const CALLBACK: usize = 512;
const SECONDS: f64 = 6.0;
const DELAY: Kind = Kind::Audio(AudioEffect::Delay);

fn load(rel: &str) -> Project {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    file::load(&root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// The demo band (Famicom + VRC6, every part on a channel) at Main 0 dB.
/// The editor's Main fader ramps to its value when it is sent while the
/// export starts at it (`Mixdown::start_master`), as before this ticket.
fn demo() -> Project {
    let mut p = load("docs/songs/v13/demo_band.cartwave");
    p.master_db = 0.0;
    assert_eq!(p.target, Target::FamicomVrc6);
    p
}

/// The engine chain for a chain's audio effects: DC3's mapping, here.
fn chain_of(c: &ui::devices::Chain) -> engine::Chain {
    let rate = RATE as f64;
    let devices = c
        .audio
        .iter()
        .map(|d| {
            let kind = match d.kind {
                Kind::Audio(AudioEffect::Compressor) => FxKind::Compressor,
                Kind::Audio(AudioEffect::Limiter) => FxKind::Limiter,
                Kind::Audio(AudioEffect::Delay) => FxKind::Delay,
                Kind::Audio(AudioEffect::Reverb) => FxKind::Reverb,
                Kind::Midi(_) => unreachable!("audio effects only"),
            };
            engine::Device::new(d.id, kind, Arc::new(engine::DeviceCtl::with(d.on, d.values)), rate)
        })
        .collect();
    engine::Chain::new(devices, rate)
}

/// Every studio track's effects, for `attach`.
fn track_chains(p: &Project) -> Vec<(u32, Box<engine::TrackFx>)> {
    let a = &p.arrangement;
    a.lanes
        .iter()
        .filter(|l| a.console(l, p.target).is_none() && !l.devices.audio.is_empty())
        .map(|l| (l.id, Box::new(engine::TrackFx::new(chain_of(&l.devices)))))
        .collect()
}

/// The offline render (the WAV export's path), stereo, interleaved.
fn offline(p: &Project) -> Vec<f32> {
    offline_with(p, true)
}

/// `offline`, the effects attached or not.
fn offline_with(p: &Project, effects: bool) -> Vec<f32> {
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(p, RATE, &heard, true);
    for (id, fx) in track_chains(p).into_iter().filter(|_| effects) {
        assert!(m.set_track_fx(id, Some(fx)).is_none());
    }
    Start { loop_start: Some(0.0), loop_end: Some(ui::NO_LOOP_TICKS), seek: Some(0.0) }.play(&mut m.player);
    let frames = (SECONDS * RATE as f64) as usize;
    assert!(offline::console_engine(p, &mut m, &snap, frames, None), "the console plays through the engine");
    offline::render(&mut Mix(&mut m, &snap), Span { frames, block: CALLBACK, channels: 2, stop: Stop::Never })
}

/// The editor: the audio thread's core, set up as the app sets it up, in
/// `CALLBACK`-frame callbacks; stereo, interleaved.
fn editor(p: &Project) -> Vec<f32> {
    let a = &p.arrangement;
    let heard = ui::tracks::audible(a, &p.mute, &p.solo);
    let (mut tx, rx) = rtrb::RingBuffer::new(512);
    let (gtx, mut grx) = rtrb::RingBuffer::<Garbage>::new(16);
    let mut c = Core::new(RATE, rx, gtx, Arc::new(engine::Shared::default()), Instant::now());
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
    for (id, fx) in track_chains(p) {
        cmds.push(Command::TrackFx { id, fx: Some(fx) });
    }
    cmds.push(Command::MasterGain(db_to_gain(p.master_db)));
    let live = offline::live_console(p, &snap, RATE, &heard, p.bpm as f64, 0.0, ui::NO_LOOP_TICKS).expect("a console project").expect("compiles");
    cmds.push(Command::Console(live));
    cmds.push(Command::Play);
    for cmd in cmds {
        assert!(tx.push(cmd).is_ok());
    }
    let frames = (SECONDS * RATE as f64) as usize;
    let mut out = Vec::with_capacity(frames * 2);
    let mut buf = vec![0f32; CALLBACK * 2];
    while out.len() < frames * 2 {
        c.process(&mut buf, 2, 30_000_000);
        while grx.pop().is_ok() {}
        out.extend_from_slice(&buf);
    }
    out.truncate(frames * 2);
    out
}

/// Bits, not values: a null test.
fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0f32, |m, x| m.max(x.abs()))
}

/// The demo band with a Delay on the Melody (a console track): its Mix
/// swept 0 → 100 % over two bars and switched off and on again (Device On).
/// Its fader at −6 dB: after a chain the fader is a ramp of its own (DC2),
/// so a render with the chain attached differs from one without it in the
/// last bits, which shows the chain is in the path.
fn automated() -> (Project, u32) {
    let mut p = demo();
    let a = &mut p.arrangement;
    a.lanes[0].vol_db = -6.0;
    let o = AutoOwner::Track(a.lanes[0].id);
    let id = a.add_device(o, DELAY, None).unwrap();
    let bar = ui::state::TICKS_PER_BAR;
    *a.automation.edit(&(o, format!("fx.delay.{id}.mix"))) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(2 * bar, 100.0)]);
    *a.automation.edit(&(o, format!("fx.delay.{id}.on"))) = Envelope::new(vec![Pt::new(0, 1.0), Pt::new(bar, 1.0), Pt::new(bar, 0.0), Pt::new(bar + bar / 2, 0.0), Pt::new(bar + bar / 2, 1.0)]);
    (p, id)
}

/// The exit check: the editor plays the automated device as the offline
/// render does, bit for bit, the console and the K-07 track alike.
#[test]
fn an_automated_device_plays_the_same_in_the_editor_and_the_offline_render() {
    let (p, id) = automated();
    let snap = p.arrangement.song_snapshot(p.target, 0);
    let melody = snap.studio.iter().find(|s| s.id == p.arrangement.lanes[0].id).expect("the Melody plays as a studio track (K-07)");
    let mix = DELAY.param_index("mix").unwrap() as u8;
    let targets: Vec<_> = melody.auto.iter().map(|e| e.target).collect();
    assert!(targets.contains(&chip::auto::AutoTarget::FxParam { device: id, param: mix }) && targets.contains(&chip::auto::AutoTarget::FxActive { device: id }), "{targets:?}");
    let (ed, off) = (editor(&p), offline(&p));
    assert!(peak(&off) > 0.05, "it plays: peak {}", peak(&off));
    assert_ne!(bits(&offline_with(&p, false)), bits(&off), "the chain is in the path");
    let first = bits(&ed).iter().zip(bits(&off)).position(|(a, b)| *a != b);
    assert_eq!(first, None, "editor ≠ offline from sample {:?} (frame {:?})", first, first.map(|i| i / 2));
    eprintln!("editor = offline: {} frames, peak {:.4}, bit for bit", off.len() / 2, peak(&off));
    // With a Delay that sounds (DC12), the sweep changes the sound; until
    // then the engine's Delay passes the signal through (DC2), and the
    // envelope moves a parameter it doesn't have yet.
    let mut still = p.clone();
    still.arrangement.automation.envs.clear();
    if FxKind::Delay.params().len() > mix as usize {
        assert_ne!(bits(&offline(&still)), bits(&off), "the automation is heard");
    } else {
        assert_eq!(bits(&offline(&still)), bits(&off), "a pass-through Delay: the automation changes nothing yet");
        eprintln!("note: the engine's Delay has no parameters yet (DC12): the sweep is carried, not heard");
    }
}

/// K-07: the Melody with a Delay that is on plays as a studio track, bit
/// for bit as the same song with the Melody made a studio track by hand;
/// with the Delay off it plays on its channel, as with no Delay.
#[test]
fn k07_a_console_track_with_an_audio_effect_plays_as_a_studio_track() {
    let plain = demo();
    let mut fx = demo();
    let o = AutoOwner::Track(fx.arrangement.lanes[0].id);
    let id = fx.arrangement.add_device(o, DELAY, None).unwrap();
    assert_eq!(fx.arrangement.console(&fx.arrangement.lanes[0], fx.target), None);
    let mut by_hand = fx.clone();
    by_hand.arrangement.lanes[0].channel = None;
    let (k07, studio, console) = (offline(&fx), offline(&by_hand), offline(&plain));
    assert_eq!(bits(&k07), bits(&studio), "plays as a studio track");
    assert_ne!(bits(&k07), bits(&console), "not on its channel");
    // Off: like a temporary delete (manual 23.2.1): back on its channel.
    fx.arrangement.set_device_on(o, id, false);
    assert_eq!(fx.arrangement.console(&fx.arrangement.lanes[0], fx.target), Some(0));
    assert_eq!(bits(&offline(&fx)), bits(&console), "off: as with no Delay");
}

/// A song without devices renders as before: the demo band's offline render
/// is the recorded export's (`docs/songs/v13/HASHES.txt` is checked by
/// `devices_format`); here, the editor equals it too, so the comparison
/// above holds with no device at all.
#[test]
fn without_devices_the_editor_is_the_offline_render() {
    let p = demo();
    assert!(!p.arrangement.has_devices());
    assert_eq!(bits(&editor(&p)), bits(&offline(&p)));
}

/// The device's automation is saved (format 14, as the device is) and opens
/// as itself, playing the same envelopes.
#[test]
fn device_automation_saves_and_opens_as_itself() {
    let (p, _) = automated();
    let text = file::to_string(&p);
    assert_eq!(file::version_for(&p), file::VERSION_DEVICES);
    let q = file::from_str(&text).expect("opens");
    assert_eq!(q.arrangement.automation.envs, p.arrangement.automation.envs);
    let l = &q.arrangement.lanes[0];
    assert_eq!(q.arrangement.automation.engine_track(l, q.target), p.arrangement.automation.engine_track(&p.arrangement.lanes[0], p.target));
    assert_eq!(file::to_string(&q), text, "saves the same bytes again");
}
