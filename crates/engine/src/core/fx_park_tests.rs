//! DCF2 (review F5): effects that arrive before the rack with their track wait
//! for it, however many tracks: none is handed back unattached while the UI
//! (`FxSync`) believes it was sent. Every `Core::process` here runs under the
//! allocation checker (debug builds abort on an allocation or a free in it).

use super::*;
use crate::fx::{Chain, Device, DeviceCtl, FxKind};
use crate::studio::{Rack, StudioTrack, TrackCtl, TrackFx};
use chip::voice::VoiceKind;

const RATE: u32 = 48_000;

fn track_fx(kind: FxKind) -> Option<Box<TrackFx>> {
    let dev = Device::new(1, kind, Arc::new(DeviceCtl::with(true, kind.neutral_params())), RATE as f64);
    Some(Box::new(TrackFx::new(Chain::new(vec![dev], RATE as f64))))
}

struct Rig {
    c: Box<Core>,
    tx: Producer<Command>,
    grx: Consumer<Garbage>,
    out: Vec<f32>,
    /// Chains the UI thread got back so far.
    back: usize,
}

impl Rig {
    fn new() -> Self {
        let (tx, rx) = rtrb::RingBuffer::new(64);
        let (gtx, grx) = rtrb::RingBuffer::new(4);
        let c = Core::new(RATE, rx, gtx, Arc::new(Shared::default()), Instant::now());
        Self { c, tx, grx, out: vec![0f32; 256 * 2], back: 0 }
    }

    fn step(&mut self, cmds: Vec<Command>) -> usize {
        for cmd in cmds {
            self.tx.push(cmd).ok().unwrap();
        }
        self.c.process(&mut self.out, 2, 0);
        while let Ok(g) = self.grx.pop() {
            self.back += matches!(g, Garbage::TrackFx(_)) as usize;
        }
        self.back
    }
}

fn rack(ids: impl IntoIterator<Item = u32>) -> Box<Rack> {
    let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
    let ctl = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
    Box::new(Rack::new(ids.into_iter().map(|id| StudioTrack::new(id, VoiceKind::Pulse, ctl.clone(), 8, samples)).collect()))
}

/// The review's case, with eight: a song with eight studio tracks with
/// effects, whose rack was overtaken in the held queue by its effects. Each
/// of the eight waits and is attached by the rack, nothing comes back.
#[test]
fn eight_chains_wait_for_their_rack() {
    let mut r = Rig::new();
    r.step(vec![Command::Rack(rack([1]))]);
    let kinds = |id: u32| FxKind::ALL[id as usize % FxKind::ALL.len()];
    let fx: Vec<_> = (2..=9).map(|id| Command::TrackFx { id, fx: track_fx(kinds(id)) }).collect();
    assert_eq!(r.step(fx), 0, "eight chains waiting: none handed back");
    r.step(vec![Command::Rack(rack(1..=9))]);
    let rack = &r.c.mix.rack;
    assert!(rack.tracks[0].fx().is_none(), "track 1 had none");
    for t in &rack.tracks[1..] {
        let fx = t.fx().unwrap_or_else(|| panic!("track {} lost its effects", t.id));
        assert_eq!(fx.chain.devices[0].kind(), kinds(t.id), "track {}'s own chain", t.id);
    }
    assert_eq!(r.back, 0);
}

/// Waiting chains stay one per track: a newer chain for a waiting track
/// replaces the waiting one (which comes back), `None` withdraws it, so the
/// store never holds more than the tracks the UI has sent effects for.
#[test]
fn a_waiting_chain_is_replaced_or_withdrawn_among_eight() {
    let mut r = Rig::new();
    r.step(vec![Command::Rack(rack([1]))]);
    r.step((2..=9).map(|id| Command::TrackFx { id, fx: track_fx(FxKind::Delay) }).collect());
    assert_eq!(r.step(vec![Command::TrackFx { id: 5, fx: track_fx(FxKind::Reverb) }]), 1, "the replaced one comes back");
    assert_eq!(r.step(vec![Command::TrackFx { id: 9, fx: None }]), 2, "the withdrawn one comes back");
    assert_eq!(r.step(vec![Command::TrackFx { id: 9, fx: None }]), 2, "withdrawing again: nothing");
    r.step(vec![Command::Rack(rack(1..=9))]);
    let fx_of = |id: u32| r.c.mix.rack.tracks.iter().find(|t| t.id == id).unwrap().fx().map(|f| f.chain.devices[0].kind());
    for id in [2, 3, 4, 6, 7, 8] {
        assert_eq!(fx_of(id), Some(FxKind::Delay), "track {id}");
    }
    assert_eq!(fx_of(5), Some(FxKind::Reverb), "the newer chain");
    assert_eq!(fx_of(9), None, "withdrawn");
    assert_eq!(r.back, 2);
}

/// A chain for a track that a later rack doesn't bring keeps waiting (a rack
/// with it may still come) and is attached when it does.
#[test]
fn a_chain_waits_past_a_rack_without_its_track() {
    let mut r = Rig::new();
    r.step(vec![Command::Rack(rack([1]))]);
    r.step((2..=9).map(|id| Command::TrackFx { id, fx: track_fx(FxKind::Limiter) }).collect());
    r.step(vec![Command::Rack(rack(1..=5))]);
    assert!(r.c.mix.rack.tracks[1..].iter().all(|t| t.fx().is_some()));
    r.step(vec![Command::Rack(rack(1..=9))]);
    assert!(r.c.mix.rack.tracks[1..].iter().all(|t| t.fx().is_some()), "6 to 9 waited");
    assert_eq!(r.back, 0);
}
