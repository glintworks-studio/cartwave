//! DC14 (DC12's finding "chain tempo per control block"): a chain takes the
//! song's tempo at each frame tick, at the first control block from that
//! tick's sample on, so the tracks and Main read the same tempo at the same
//! sample whatever the host's buffer size. Before, the tracks read it at a
//! render call's start and Main at its end: under a tempo map the editor's
//! small callbacks and the export's 4096-frame blocks gave a synced Delay
//! different times (up to about 2.7 ms at 512 frames, 120 to 90 BPM).

use super::*;
use crate::mixdown::Mixdown;
use crate::song::{ClipInput, SongSnapshot, StudioLane};
use crate::studio::{Rack, StudioTrack, TrackCtl, TrackFx};
use crate::tempo::TempoMap;
use chip::auto::AutoPoint;
use chip::instrument::NONE;
use chip::voice::VoiceKind;

const ID: u32 = 3;
const RATE: f64 = 48_000.0;

/// A studio track with a (pass-through) chain, and one on Main.
fn mix() -> Mixdown {
    let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
    let c = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
    let mut m = Mixdown::new(RATE);
    m.adopt_rack(Box::new(Rack::new(vec![StudioTrack::new(ID, VoiceKind::Pulse, c, 16, samples)])));
    let chain = |id| Chain::new(vec![Device::new(id, FxKind::Probe, Arc::new(DeviceCtl::with(true, FxKind::Probe.defaults())), RATE)], RATE);
    assert!(m.set_track_fx(ID, Some(Box::new(TrackFx::new(chain(1))))).is_none());
    assert!(m.set_main_fx(Some(Box::new(chain(2)))).is_none());
    m.player.set_bpm(120.0);
    m.player.play();
    m
}

/// 120 BPM, then 90 from beat 2, then 150 from beat 5 (steps).
fn snap() -> SongSnapshot {
    let pt = |tick: u32, value: f32| AutoPoint { tick, value, curve: 0.0 };
    let q = chip::player::PPQ as u32;
    let map = TempoMap::build(&[pt(0, 120.0), pt(2 * q, 120.0), pt(2 * q, 90.0), pt(5 * q, 90.0), pt(5 * q, 150.0)]).expect("a map");
    let notes = [(0u32, 4 * q, 60u8, None)];
    SongSnapshot::default()
        .with_studio(vec![StudioLane::build(ID, NONE, [ClipInput { lane: 0, start: 0, len: 96_000, inst: NONE, notes: &notes }])])
        .with_tempo(Some(Arc::new(map)))
}

/// Renders `secs` in calls of `block` frames; after every 4096 frames (a
/// multiple of every block size here) the tempo the track's and Main's
/// chains run at.
fn tempos(block: usize, secs: f64) -> Vec<(Option<f64>, Option<f64>)> {
    let (mut m, s) = (mix(), snap());
    let n = ((secs * RATE) as usize).div_ceil(4096) * 4096;
    let (mut l, mut r) = (vec![0f32; block], vec![0f32; block]);
    let mut out = Vec::new();
    let mut done = 0;
    while done < n {
        m.render_stereo(&s, &mut l, &mut r);
        done += block;
        if done % 4096 == 0 {
            let track = m.rack.track_mut(ID).and_then(|t| t.fx.as_deref().and_then(|f| f.chain.block_tempo()));
            out.push((track, m.main_fx().and_then(Chain::block_tempo)));
        }
    }
    out
}

#[test]
fn the_tracks_and_main_take_the_tempo_at_the_same_sample_at_any_buffer_size() {
    let big = tempos(4096, 4.0);
    // Both chains have the map's tempo, and it changes over the song.
    assert!(big.iter().all(|(t, m)| t.is_some() && t == m), "{big:?}");
    let distinct: std::collections::BTreeSet<u64> = big.iter().map(|(t, _)| t.unwrap().to_bits()).collect();
    assert_eq!(distinct.len(), 3, "120, 90 and 150 BPM: {big:?}");
    for block in [32, 64, 256, 512, 1024] {
        assert_eq!(tempos(block, 4.0), big, "{block}-frame calls");
    }
}

#[test]
fn a_tick_s_tempo_waits_for_the_next_block_boundary() {
    let d = Device::new(1, FxKind::Probe, Arc::new(DeviceCtl::with(true, FxKind::Probe.defaults())), RATE);
    let mut c = Chain::new(vec![d], RATE);
    let (mut l, mut r) = ([0f32; 200], [0f32; 200]);
    // Sample 100's cycle: the block from 128 on takes it.
    let cycle = (100.5 * CPU_HZ_NTSC / RATE) as u64;
    c.tempo(cycle, 2.0);
    c.process(&mut l[..64], &mut r[..64], 0, 1.0);
    assert_eq!(c.block_tempo(), None, "not before its block: the caller's tempo");
    c.process(&mut l[64..127], &mut r[64..127], 64, 1.0);
    assert_eq!(c.block_tempo(), None, "block 96..128 still runs at the caller's");
    c.process(&mut l[127..200], &mut r[127..200], 127, 1.0);
    assert_eq!(c.block_tempo(), Some(2.0), "from sample 128");
    // The same tempo again queues nothing; a new rate forgets it.
    c.tempo(cycle * 3, 2.0);
    assert_eq!(c.n_tempos, 0);
    c.set_sample_rate(44_100.0);
    assert_eq!(c.block_tempo(), None);
}
