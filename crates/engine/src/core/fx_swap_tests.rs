//! Batch 4 (DC2): audio-effect chains swapped on the audio thread while it
//! plays. Every `Core::process` here runs under the allocation checker
//! (debug builds abort on an allocation or a free inside it); the old
//! chains come back through the garbage queue, and pass-through chains
//! sound as no chain does.

use super::*;
use crate::fx::{Chain, Device, DeviceCtl, FxKind};
use crate::song::{ClipInput, StudioLane};
use crate::studio::{StudioTrack, TrackCtl, TrackFx};
use chip::instrument::NONE;
use chip::voice::VoiceKind;
use std::collections::VecDeque;

const RATE: u32 = 48_000;

fn core() -> (Box<Core>, Producer<Command>, Consumer<Garbage>, Arc<Shared>) {
    let (tx, rx) = rtrb::RingBuffer::new(64);
    let (gtx, grx) = rtrb::RingBuffer::new(4);
    let shared = Arc::new(Shared::default());
    let c = Core::new(RATE, rx, gtx, shared.clone(), Instant::now());
    (c, tx, grx, shared)
}

fn chain(order: usize) -> Chain {
    let mut kinds: Vec<(u32, FxKind)> = FxKind::ALL.iter().enumerate().map(|(i, &k)| (i as u32 + 1, k)).collect();
    let n = kinds.len();
    kinds.rotate_left(order % n);
    Chain::new(kinds.into_iter().map(|(id, k)| Device::new(id, k, Arc::new(DeviceCtl::with(true, k.neutral_params())), RATE as f64)).collect(), RATE as f64)
}

fn track_fx(order: usize) -> Option<Box<TrackFx>> {
    Some(Box::new(TrackFx::new(chain(order))))
}

/// What the UI thread got back.
#[derive(Default, Debug, PartialEq)]
struct Back {
    racks: usize,
    track_fx: usize,
    chains: usize,
}

/// Plays two studio tracks (a held chord on a pulse, one on a saw) for 300
/// callbacks of 256 frames, sending `fx(k)` before callback `k`, and a
/// bigger rack at callback 150. Returns the interleaved output and what
/// came back.
fn play(fx: impl Fn(usize) -> Vec<Command>) -> (Vec<f32>, Back, Box<Core>) {
    let (mut c, mut tx, mut grx, _shared) = core();
    let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
    let params = chip::driver::Params::default();
    let ctl: Vec<_> = (0..2).map(|i| Arc::new(TrackCtl::new(0.7, true, 0, params.values[[0, 7][i]]))).collect();
    ctl[1].set_pan(15);
    let rack = |n: usize| {
        Box::new(crate::studio::Rack::new(vec![
            StudioTrack::new(1, VoiceKind::Pulse, ctl[0].clone(), n, samples),
            StudioTrack::new(2, VoiceKind::Saw, ctl[1].clone(), n, samples),
        ]))
    };
    let chord: Vec<_> = [48u8, 55, 64].iter().map(|&p| (0, 19_200, p, None)).collect();
    let lane = |id| StudioLane::build(id, NONE, [ClipInput { lane: 0, start: 0, len: 19_200, inst: NONE, notes: &chord }]);
    tx.push(Command::Rack(rack(8))).ok().unwrap();
    tx.push(Command::Song(Box::new(SongSnapshot::default().with_studio(vec![lane(1), lane(2)])))).ok().unwrap();
    tx.push(Command::Play).ok().unwrap();
    let mut back = Back::default();
    let mut all = Vec::new();
    let mut out = vec![0f32; 256 * 2];
    for k in 0..300 {
        if k == 150 {
            tx.push(Command::Rack(rack(16))).ok().unwrap();
        }
        for cmd in fx(k) {
            tx.push(cmd).ok().unwrap();
        }
        c.process(&mut out, 2, 0);
        all.extend_from_slice(&out);
        // The UI thread frees what came back.
        while let Ok(g) = grx.pop() {
            match g {
                Garbage::Rack(_) => back.racks += 1,
                Garbage::TrackFx(_) => back.track_fx += 1,
                Garbage::Chain(_) => back.chains += 1,
                _ => {}
            }
        }
    }
    (all, back, c)
}

/// The ticket's test: chains attached, replaced (reordered), carried into a
/// bigger rack, taken off (drained), and Main's added and removed, all
/// while two tracks play, with no allocation on the audio thread. Every
/// old chain comes back to this thread, and since the four effects pass
/// the signal through, the output nulls against the same song with no
/// effects at all.
#[test]
fn chains_swap_while_playing_without_allocating() {
    let (plain, back0, _) = play(|_| Vec::new());
    assert_eq!(back0, Back { racks: 2, track_fx: 0, chains: 0 });
    let (with, back, c) = play(|k| match k {
        10 => vec![Command::TrackFx { id: 1, fx: track_fx(0) }],
        20 => vec![Command::MainFx(Some(Box::new(chain(0))))],
        30 => vec![Command::TrackFx { id: 2, fx: track_fx(1) }, Command::TrackFx { id: 1, fx: track_fx(2) }],
        40..=49 => vec![Command::TrackFx { id: 1 + (k as u32 % 2), fx: track_fx(k) }],
        60 => vec![Command::MainFx(Some(Box::new(chain(3))))],
        // A track that isn't in the rack: the chain waits for it.
        70 => vec![Command::TrackFx { id: 99, fx: track_fx(0) }],
        // 150: the bigger rack; the effects carry over by id.
        200 => vec![Command::TrackFx { id: 2, fx: None }],
        250 => vec![Command::MainFx(None)],
        _ => Vec::new(),
    });
    assert_eq!(back.racks, 2);
    // Replaced: 1 at 30 + 10 at 40-49; track 2's, drained after 200 (the
    // unknown track's still waits).
    assert_eq!(back.track_fx, 12, "{back:?}");
    assert_eq!(back.chains, 2, "Main's: replaced at 60, removed at 250");
    assert!(c.mix.rack.tracks[0].fx().is_some(), "track 1 kept its effects through the new rack");
    assert!(c.mix.rack.tracks[1].fx().is_none());
    assert!(c.mix.main_fx().is_none());
    assert_eq!(c.mix.rack.tracks[0].capacity(), 16);
    let peak = plain.iter().fold(0f32, |m, v| m.max(v.abs()));
    let d = plain.iter().zip(&with).fold(0f32, |m, (a, b)| m.max((a - b).abs()));
    eprintln!("DC2 swaps while playing: max |diff| from no effects {d:e} (peak {peak})");
    assert!(peak > 0.1 && d < 1e-5, "null {d:e} (peak {peak})");
}

/// A chain command waits, like a song or a rack, while the garbage queue
/// has no room for what it gives back.
#[test]
fn a_chain_waits_for_garbage_space() {
    let (mut c, mut tx, mut grx, shared) = core();
    for _ in 0..6 {
        tx.push(Command::MainFx(Some(Box::new(chain(0))))).ok().unwrap();
    }
    let mut out = vec![0f32; 256 * 2];
    c.process(&mut out, 2, 0);
    // The first had nothing to give back; four more filled the queue.
    assert_eq!(shared.commands.load(Ordering::Relaxed), 5);
    while grx.pop().is_ok() {}
    c.process(&mut out, 2, 0);
    assert_eq!(shared.commands.load(Ordering::Relaxed), 6);
}

/// While no device drains the queue (`command::hold`): one track's effects
/// replace only that track's, Main's replace Main's, and nothing moves (a
/// newer rack goes after effects sent before it: `Mixdown` keeps those
/// until their track arrives, next test).
#[test]
fn held_effects_replace_only_their_own_track() {
    let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
    let ctl = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
    let rack = |n: usize| Box::new(crate::studio::Rack::new(vec![StudioTrack::new(1, VoiceKind::Pulse, ctl.clone(), n, samples)]));
    let mut held = VecDeque::new();
    for cmd in [
        Command::Rack(rack(8)),
        Command::TrackFx { id: 1, fx: track_fx(0) },
        Command::TrackFx { id: 2, fx: None },
        Command::MainFx(None),
        Command::Rack(rack(16)),
        Command::TrackFx { id: 1, fx: track_fx(1) },
        Command::MainFx(Some(Box::new(chain(0)))),
    ] {
        crate::command::hold(&mut held, cmd);
    }
    let shape: Vec<String> = held
        .iter()
        .map(|c| match c {
            Command::Rack(r) => format!("rack {}", r.tracks[0].capacity()),
            Command::TrackFx { id, fx } => format!("fx {id} {}", fx.is_some()),
            Command::MainFx(c) => format!("main {}", c.is_some()),
            _ => "other".into(),
        })
        .collect();
    assert_eq!(shape, ["fx 2 false", "rack 16", "fx 1 true", "main true"]);
}

/// Effects sent for a track the rack doesn't have yet wait for the rack
/// that brings it; newer ones replace them (the old come back), `None`
/// withdraws them.
#[test]
fn effects_wait_for_their_track() {
    let (mut c, mut tx, mut grx, _shared) = core();
    let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
    let ctl = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
    let rack = |ids: &[u32]| Box::new(crate::studio::Rack::new(ids.iter().map(|&id| StudioTrack::new(id, VoiceKind::Pulse, ctl.clone(), 8, samples)).collect()));
    let mut out = vec![0f32; 256 * 2];
    let mut back = 0;
    let mut step = |c: &mut Core, cmds: Vec<Command>, tx: &mut Producer<Command>| {
        for cmd in cmds {
            tx.push(cmd).ok().unwrap();
        }
        c.process(&mut out, 2, 0);
        while let Ok(g) = grx.pop() {
            back += matches!(g, Garbage::TrackFx(_)) as usize;
        }
        back
    };
    step(&mut c, vec![Command::Rack(rack(&[1])), Command::TrackFx { id: 2, fx: track_fx(0) }, Command::TrackFx { id: 3, fx: track_fx(0) }], &mut tx);
    assert_eq!(step(&mut c, vec![Command::TrackFx { id: 2, fx: track_fx(1) }, Command::TrackFx { id: 3, fx: None }], &mut tx), 2, "replaced and withdrawn: both back");
    step(&mut c, vec![Command::Rack(rack(&[1, 2, 3]))], &mut tx);
    let has = |c: &Core, i: usize| c.mix.rack.tracks[i].fx().is_some();
    assert_eq!((has(&c, 0), has(&c, 1), has(&c, 2)), (false, true, false));
    assert_eq!(c.mix.rack.tracks[1].fx().unwrap().chain.devices[0].kind(), FxKind::Limiter, "the newer chain (rotated by one)");
}
