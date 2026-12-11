//! The safety limiter lets go (owner, d-2026-12-10-30 b; review G6, G7):
//! after it has worked, its gain returns to exactly 1.0 over the release,
//! at every rate, for the studio bus limiter and the last limiter alike.
//! In f32 the release's last steps rounded away and the gain stalled a hair
//! under unity (0.99979 at 48 kHz) for the rest of the session.

use super::*;
use crate::fx::{Device, DeviceCtl, FxKind};
use crate::song::{ClipInput, StudioLane};
use crate::studio::{StudioTrack, TrackCtl, TrackFx};
use chip::instrument::NONE;
use chip::voice::VoiceKind;
use std::sync::Arc;

const ID: u32 = 7;
const RATES: [f64; 4] = [44_100.0, 48_000.0, 96_000.0, 192_000.0];

/// One loud sample, then quiet: the gain is back at exactly 1.0 within
/// twelve release time constants (the reduction is then 6e-6 of what it
/// was), and stays there.
#[test]
fn the_bus_limiter_returns_to_exactly_unity_at_every_rate() {
    for rate in RATES {
        let mut b = Bus::new(rate, FilterMode::Nes);
        let g = Bus::limiter(&mut b.limit, b.release, 4.0);
        assert!(g < 0.25, "{rate} Hz: it acts at once ({g})");
        let n = (12.0 * LIMIT_RELEASE_S * rate) as usize;
        let mut last = 0.0;
        for _ in 0..n {
            last = Bus::limiter(&mut b.limit, b.release, 0.1);
        }
        assert!(b.limit == 1.0, "{rate} Hz: the gain stalls at {:.7} after {n} quiet samples", b.limit);
        assert!(last == 1.0, "{rate} Hz: the last quiet sample's gain is {last}");
        // Idle now: further quiet samples are not touched at all.
        assert_eq!(Bus::limiter(&mut b.limit, b.release, 0.1), 1.0);
    }
}

/// The release is still a release: halfway back after about 0.69 time
/// constants (ln 2), not a jump.
#[test]
fn the_release_keeps_its_time_constant() {
    let rate = 48_000.0;
    let mut b = Bus::new(rate, FilterMode::Nes);
    Bus::limiter(&mut b.limit, b.release, 2.0 * LIMIT_CEIL);
    let half = (std::f64::consts::LN_2 * LIMIT_RELEASE_S * rate) as usize;
    let mut g = 0.0;
    for _ in 0..half {
        g = Bus::limiter(&mut b.limit, b.release, 0.0);
    }
    assert!((g - 0.75).abs() < 0.002, "halfway from 0.5 to 1.0 after ln 2 τ: {g}");
}

fn snap(notes: &[(u32, u32, u8, Option<u8>)]) -> SongSnapshot {
    SongSnapshot::default().with_studio(vec![StudioLane::build(ID, NONE, [ClipInput { lane: 0, start: 0, len: 960_000, inst: NONE, notes }])])
}

fn mix(gain: f32) -> Mixdown {
    let samples = chip::samples::build(&mut [0u8; ROM_SIZE]);
    let c = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
    c.set_gain(gain);
    let mut m = Mixdown::new(48_000.0);
    m.adopt_rack(Box::new(Rack::new(vec![StudioTrack::new(ID, VoiceKind::Pulse, c, 32, samples)])));
    m.player.set_bpm(150.0);
    m.player.play();
    m
}

/// +24 dB on Main (two test gains of ×4).
fn plus_24_db() -> Box<Chain> {
    let mut gain = FxKind::Probe.defaults();
    gain[0] = 4.0;
    let d = (1..=2).map(|id| Device::new(id, FxKind::Probe, Arc::new(DeviceCtl::with(true, gain)), 48_000.0)).collect();
    Box::new(Chain::new(d, 48_000.0))
}

fn play(m: &mut Mixdown, s: &SongSnapshot, secs: f64, block: usize) -> Vec<f32> {
    let mut out = vec![0f32; (secs * 48_000.0) as usize];
    for p in out.chunks_mut(block) {
        m.render(s, p);
    }
    out
}

/// A 16-note chord at +6 dB drives the studio bus limiter for its first
/// half second, then a quiet note: the bus gain is back at exactly 1.0 and
/// the quiet note comes out at the console's level again.
#[test]
fn the_studio_bus_limiter_lets_go_after_a_loud_chord() {
    let mut notes: Vec<(u32, u32, u8, Option<u8>)> = (0..16).map(|k| (0, 960, 40 + 3 * k, None)).collect();
    notes.push((9_600, 9_600, 69, None));
    let s = snap(&notes);
    let mut m = mix(2.0);
    play(&mut m, &s, 1.0, 256);
    assert!(m.take_limiter() < 0.9, "the bus limiter worked on the chord");
    play(&mut m, &s, 3.0, 256);
    assert!(m.bus.limit == 1.0, "the bus limiter's gain stalls at {:.7}", m.bus.limit);
}

/// The editor: Main's devices drive the last limiter, then they are taken
/// off. After the release the output is bit for bit the one of a session
/// that never had them (review G6: it kept multiplying by 0.99979).
#[test]
fn the_last_limiter_lets_go_after_mains_devices_are_taken_off() {
    let notes = [(0u32, 96_000u32, 60u8, None), (0, 96_000, 64, None), (0, 96_000, 67, None)];
    let s = snap(&notes);
    let mut a = mix(1.0);
    let mut b = mix(1.0);
    assert!(a.set_main_fx(Some(plus_24_db())).is_none());
    play(&mut a, &s, 1.0, 256);
    assert!(a.out_limit != 1.0, "the last limiter worked");
    drop(a.set_main_fx(None));
    play(&mut b, &s, 1.0, 256);
    play(&mut a, &s, 3.0, 256);
    play(&mut b, &s, 3.0, 256);
    assert!(a.out_limit == 1.0, "the last limiter's gain stalls at {:.7}", a.out_limit);
    let (x, y) = (play(&mut a, &s, 1.0, 256), play(&mut b, &s, 1.0, 256));
    let diff = x.iter().zip(&y).filter(|(p, q)| p.to_bits() != q.to_bits()).count();
    assert_eq!(diff, 0, "{diff} samples differ from a session that never had Main's devices");
}

/// Review G7: the chunk where a track's effects first make the output
/// stereo is mixed by the stereo formula, the chunks before it by the mono
/// one, and where that chunk starts depends on the host's buffer. A loud
/// chord drives the bus limiter, then a Reverb track enters while the
/// limiter is still working (its gain about 0.66): the editor's 256-frame
/// render and the export's 4096-frame one are the same, bit for bit (the
/// two formulas agree at any gain, not only at 1.0; before, 711 samples
/// differed).
#[test]
fn a_reverb_entering_after_the_limiter_worked_is_the_same_at_any_buffer() {
    const FX: u32 = 8;
    let chord: Vec<(u32, u32, u8, Option<u8>)> = (0..16).map(|k| (0, 1_920, 40 + 3 * k, None)).collect();
    let later = [(600u32, 1_920u32, 72u8, None), (600, 1_920, 76, None)];
    let s = SongSnapshot::default().with_studio(vec![
        StudioLane::build(ID, NONE, [ClipInput { lane: 0, start: 0, len: 960_000, inst: NONE, notes: &chord }]),
        StudioLane::build(FX, NONE, [ClipInput { lane: 0, start: 0, len: 960_000, inst: NONE, notes: &later }]),
    ]);
    let render = |block: usize| {
        let samples = chip::samples::build(&mut [0u8; ROM_SIZE]);
        let p = chip::driver::Params::default().values[0];
        let loud = Arc::new(TrackCtl::new(2.0, true, 0, p));
        let wet = Arc::new(TrackCtl::new(1.0, true, 0, p));
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(Box::new(Rack::new(vec![
            StudioTrack::new(ID, VoiceKind::Pulse, loud, 32, samples),
            StudioTrack::new(FX, VoiceKind::Pulse, wet, 8, samples),
        ])));
        let reverb = Device::new(1, FxKind::Reverb, Arc::new(DeviceCtl::with(true, FxKind::Reverb.defaults())), 48_000.0);
        assert!(m.set_track_fx(FX, Some(Box::new(TrackFx::new(Chain::new(vec![reverb], 48_000.0))))).is_none());
        m.player.set_bpm(150.0);
        m.player.play();
        let n = 2 * 48_000;
        let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
        let mut stereo = false;
        for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
            stereo = m.render_stereo(&s, a, b);
        }
        assert!(m.take_limiter() < 0.9, "{block}: the bus limiter worked on the chord");
        assert!(stereo, "{block}: the Reverb made it stereo");
        (l, r)
    };
    let (el, er) = render(256);
    for block in [4096, 333] {
        let (xl, xr) = render(block);
        let diff = |a: &[f32], b: &[f32]| a.iter().zip(b).filter(|(p, q)| p.to_bits() != q.to_bits()).count();
        assert_eq!((diff(&el, &xl), diff(&er, &xr)), (0, 0), "256 against {block} frames: samples differ (left, right)");
    }
}
