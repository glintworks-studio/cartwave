//! DCF1: Main's effect envelopes play (device-chain spec §6), in the editor
//! and in the offline render alike. The song snapshot carries them
//! (`Arrangement::song_snapshot` → `Automation::engine_main_fx`), and both
//! sides read that one snapshot.
//!
//! The engine's effects are still pass-through stubs (DC10-DC13), so a
//! parameter sweep can't be heard yet. Device On can be seen: a device that
//! is off doesn't run, so its meter (`DeviceCtl::take_peaks`) reads nothing.
//! The test switches Main's Limiter off for one bar by its envelope and reads
//! the meter after every 512-frame block, on both sides.
//!
//! Both sides get Main's chain as the app does: from DC3's `FxSync` (its
//! `MainFx` command), so the test holds the device's controls.

use std::sync::Arc;
use std::time::Instant;

use engine::core::{Core, Garbage};
use engine::{rtrb, Command, ParamId};
use ui::automation::{AutoOwner, Envelope, Pt};
use ui::devices::engine_map::FxSync;
use ui::devices::{AudioEffect, Kind};
use ui::file::{self, Project};
use ui::offline::{self, Mix, Span, Start, Stop};
use ui::params::DeviceParamId;
use ui::state::{db_to_gain, Target, TICKS_PER_BAR};

const RATE: u32 = 48_000;
const BLOCK: usize = 512;
const SECONDS: f64 = 6.0;
const LIMITER: Kind = Kind::Audio(AudioEffect::Limiter);

/// The demo band (Famicom + VRC6) at Main 0 dB, with a Limiter on Main.
fn demo() -> (Project, u32) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut p = file::load(&root.join("docs/songs/v13/demo_band.cartwave")).unwrap();
    p.master_db = 0.0;
    assert_eq!(p.target, Target::FamicomVrc6);
    let id = p
        .arrangement
        .add_device(AutoOwner::Main, LIMITER, None)
        .unwrap();
    (p, id)
}

/// `demo`, the Limiter switched off by its envelope from bar 1 to bar 2.
fn automated() -> (Project, u32) {
    let (mut p, id) = demo();
    let key = DeviceParamId {
        kind: LIMITER,
        device: id,
        param: None,
    }
    .id()
    .to_string();
    let bar = TICKS_PER_BAR;
    *p.arrangement.automation.edit(&(AutoOwner::Main, key)) = Envelope::new(vec![
        Pt::new(0, 1.0),
        Pt::new(bar, 1.0),
        Pt::new(bar, 0.0),
        Pt::new(2 * bar, 0.0),
        Pt::new(2 * bar, 1.0),
    ]);
    (p, id)
}

/// Main's chain as the app builds it, and the Limiter's controls.
fn main_chain(p: &Project) -> (Box<engine::Chain>, Arc<engine::DeviceCtl>) {
    let mut sync = FxSync::new();
    let chain = sync
        .sync(&p.arrangement, p.target, RATE as f64)
        .into_iter()
        .find_map(|c| match c {
            Command::MainFx(Some(c)) => Some(c),
            _ => None,
        })
        .expect("Main's chain");
    let ctl = sync.main().expect("Main's devices")[0].ctl.clone();
    (chain, ctl)
}

/// A render: the samples (stereo, interleaved) and, per block, whether
/// Main's Limiter ran (its meter saw the block).
struct Run {
    out: Vec<f32>,
    ran: Vec<bool>,
}

fn ran(ctl: &engine::DeviceCtl) -> bool {
    let (i, o) = ctl.take_peaks();
    i > 0.0 || o > 0.0
}

/// The offline render (the WAV export's path).
fn offline(p: &Project) -> Run {
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = offline::mixdown(p, RATE, &heard, true);
    let (chain, ctl) = main_chain(p);
    assert!(m.set_main_fx(Some(chain)).is_none());
    Start {
        loop_start: Some(0.0),
        loop_end: Some(ui::NO_LOOP_TICKS),
        seek: Some(0.0),
    }
    .play(&mut m.player);
    let frames = (SECONDS * RATE as f64) as usize;
    assert!(offline::console_engine(p, &mut m, &snap, frames, None));
    let (mut out, mut flags) = (Vec::new(), Vec::new());
    let span = Span {
        frames,
        block: BLOCK,
        channels: 2,
        stop: Stop::Never,
    };
    let Ok(()) = offline::run(&mut Mix(&mut m, &snap), span, &mut out, |_| {
        flags.push(ran(&ctl));
        Ok::<(), std::convert::Infallible>(())
    });
    Run { out, ran: flags }
}

/// The editor: the audio thread's core, fed the app's commands, in
/// `BLOCK`-frame callbacks.
fn editor(p: &Project) -> Run {
    let a = &p.arrangement;
    let heard = ui::tracks::audible(a, &p.mute, &p.solo);
    let (mut tx, rx) = rtrb::RingBuffer::new(512);
    let (gtx, mut grx) = rtrb::RingBuffer::<Garbage>::new(16);
    let mut c = Core::new(
        RATE,
        rx,
        gtx,
        Arc::new(engine::Shared::default()),
        Instant::now(),
    );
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
            cmds.push(Command::Param {
                lane: lane as u8,
                id,
                value: params.get(lane, id) as i8,
            });
        }
    }
    cmds.push(Command::Song(Box::new(snap.clone())));
    let (chain, ctl) = main_chain(p);
    cmds.push(Command::MainFx(Some(chain)));
    cmds.push(Command::MasterGain(db_to_gain(p.master_db)));
    let live = offline::live_console(p, &snap, RATE, &heard, p.bpm as f64, 0.0, ui::NO_LOOP_TICKS)
        .unwrap()
        .unwrap();
    cmds.push(Command::Console(live));
    cmds.push(Command::Play);
    for cmd in cmds {
        assert!(tx.push(cmd).is_ok());
    }
    let frames = (SECONDS * RATE as f64) as usize;
    let (mut out, mut flags) = (Vec::with_capacity(frames * 2), Vec::new());
    let mut buf = vec![0f32; BLOCK * 2];
    while out.len() < frames * 2 {
        c.process(&mut buf, 2, 30_000_000);
        while grx.pop().is_ok() {}
        out.extend_from_slice(&buf);
        flags.push(ran(&ctl));
    }
    out.truncate(frames * 2);
    Run { out, ran: flags }
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|x| x.to_bits()).collect()
}

/// The blocks well inside bars `from..to` (a quarter bar's margin each side).
fn blocks(p: &Project, from: f64, to: f64) -> std::ops::Range<usize> {
    let bar = 4.0 * 60.0 / p.bpm as f64 * RATE as f64 / BLOCK as f64;
    ((from + 0.25) * bar).ceil() as usize..((to - 0.25) * bar).floor() as usize
}

#[test]
fn mains_effect_envelope_plays_in_the_editor_as_in_the_offline_render() {
    let (p, id) = automated();
    let snap = p.arrangement.song_snapshot(p.target, 0);
    assert_eq!(
        snap.main_fx_auto
            .iter()
            .map(|e| e.target)
            .collect::<Vec<_>>(),
        vec![chip::auto::AutoTarget::FxActive { device: id }],
        "the snapshot carries Main's envelope"
    );
    let off = blocks(&p, 1.0, 2.0);
    let (on0, on2) = (blocks(&p, 0.0, 1.0), blocks(&p, 2.0, 2.9));
    assert!(
        off.len() > 20 && on2.end * BLOCK <= (SECONDS * RATE as f64) as usize,
        "{off:?} {on2:?}"
    );
    let (ed, of) = (editor(&p), offline(&p));
    for (side, r) in [("editor", &ed), ("offline", &of)] {
        assert!(
            on0.clone().any(|b| r.ran[b]),
            "{side}: the Limiter runs in bar 0"
        );
        assert!(
            off.clone().all(|b| !r.ran[b]),
            "{side}: the envelope switches it off in bar 1 ({:?})",
            off.clone().filter(|&b| r.ran[b]).collect::<Vec<_>>()
        );
        assert!(
            on2.clone().any(|b| r.ran[b]),
            "{side}: and on again in bar 2"
        );
    }
    assert_eq!(
        ed.ran, of.ran,
        "the editor switches it where the offline render does"
    );
    let first = bits(&ed.out)
        .iter()
        .zip(bits(&of.out))
        .position(|(a, b)| *a != b);
    assert_eq!(first, None, "editor ≠ offline from sample {first:?}");

    // Without the envelope the Limiter runs through bar 1 (the music plays
    // there), so the test sees the envelope and not a silent bar.
    let (plain, _) = demo();
    for (side, r) in [("editor", editor(&plain)), ("offline", offline(&plain))] {
        assert!(
            off.clone().filter(|&b| r.ran[b]).count() > off.len() / 2,
            "{side}: no envelope, the Limiter runs in bar 1"
        );
    }
}

/// An overridden envelope plays the device's own switch (on), as for every
/// other parameter, until Re-Enable.
#[test]
fn an_overridden_main_envelope_plays_the_devices_own_value() {
    let (mut p, id) = automated();
    let key = DeviceParamId {
        kind: LIMITER,
        device: id,
        param: None,
    }
    .id()
    .to_string();
    p.arrangement
        .automation
        .overridden
        .insert((AutoOwner::Main, key));
    assert!(p
        .arrangement
        .song_snapshot(p.target, 0)
        .main_fx_auto
        .is_empty());
    let off = blocks(&p, 1.0, 2.0);
    let r = editor(&p);
    assert!(
        off.clone().filter(|&b| r.ran[b]).count() > off.len() / 2,
        "overridden: the Limiter stays on in bar 1"
    );
}
