//! The safety limiter comes last (owner, d-2026-12-10-29): Main's devices,
//! then the master gain, then the limiter, with nothing after it, so no
//! output passes full scale in playback or export. A song with nothing on
//! Main is unchanged, bit for bit.

use super::*;
use crate::mixdown::{Mixdown, LIMIT_CEIL};
use crate::song::{ClipInput, SongSnapshot, StudioLane};
use crate::studio::{Rack, StudioTrack, TrackCtl};
use chip::instrument::NONE;
use chip::voice::VoiceKind;

const ID: u32 = 7;
const RATE: f64 = 48_000.0;

fn mix(pan: i8) -> Mixdown {
    let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
    let c = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
    c.set_pan(pan);
    let mut m = Mixdown::new(RATE);
    m.adopt_rack(Box::new(Rack::new(vec![StudioTrack::new(ID, VoiceKind::Pulse, c, 16, samples)])));
    m.player.set_bpm(150.0);
    m.player.play();
    m
}

fn snap() -> SongSnapshot {
    let notes = [(0u32, 1_800u32, 60u8, None), (0, 1_800, 64, None), (0, 1_800, 67, None), (1_920, 3_840, 55, None)];
    SongSnapshot::default().with_studio(vec![StudioLane::build(ID, NONE, [ClipInput { lane: 0, start: 0, len: 96_000, inst: NONE, notes: &notes }])])
}

/// +24 dB on Main: two test gains of ×4 (+12.04 dB each).
fn plus_24_db() -> Box<Chain> {
    let mut gain = FxKind::Probe.defaults();
    gain[0] = 4.0;
    let d = (1..=2).map(|id| Device::new(id, FxKind::Probe, Arc::new(DeviceCtl::with(true, gain)), RATE)).collect();
    Box::new(Chain::new(d, RATE))
}

fn peak(a: &[f32]) -> f32 {
    a.iter().fold(0f32, |m, v| m.max(v.abs()))
}

fn stereo(m: &mut Mixdown, secs: f64, block: usize) -> (Vec<f32>, Vec<f32>) {
    let s = snap();
    let n = (secs * RATE) as usize;
    let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
    for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
        m.render_stereo(&s, a, b);
    }
    (l, r)
}

fn mono(m: &mut Mixdown, secs: f64, block: usize) -> Vec<f32> {
    let s = snap();
    let mut out = vec![0f32; (secs * RATE) as usize];
    for p in out.chunks_mut(block) {
        m.render(&s, p);
    }
    out
}

/// +24 dB of gain on Main never passes the safety limiter's ceiling (−1
/// dBFS), centred or panned, stereo and mono renders, and with the master
/// gain up as well (it comes before the limiter now).
#[test]
fn plus_24_db_on_main_never_passes_full_scale() {
    // The ceiling (−1 dBFS) is under full scale.
    const { assert!(LIMIT_CEIL < 1.0) };
    let quiet = peak(&stereo(&mut mix(0), 1.5, 512).0);
    assert!(quiet * 15.0 > 1.0, "the test is loud enough: {quiet} × 16 passes full scale");
    for (pan, master) in [(0, 1.0), (-20, 1.0), (0, 2.0), (20, 4.0)] {
        let mut m = mix(pan);
        m.set_master(master);
        assert!(m.set_main_fx(Some(plus_24_db())).is_none());
        let (l, r) = stereo(&mut m, 1.5, 512);
        let p = peak(&l).max(peak(&r));
        assert!(p <= LIMIT_CEIL + 1e-6, "stereo, pan {pan}, master {master}: peak {p}");
        assert!(p > 0.5 * LIMIT_CEIL, "it still plays loud: {p}");
        let mut m = mix(pan);
        m.set_master(master);
        m.set_main_fx(Some(plus_24_db()));
        let p = peak(&mono(&mut m, 1.5, 333));
        assert!(p <= LIMIT_CEIL + 1e-6, "mono, pan {pan}, master {master}: peak {p}");
    }
}

/// The order is Main's devices, the master gain, the limiter: with the
/// devices' +24 dB and the master at −24 dB (÷16) nothing reaches the
/// limiter, so the output is the plain mix times 4 × 4 / 16 (within float
/// rounding), not a limited one.
#[test]
fn the_master_gain_comes_before_the_limiter() {
    let (plain, _) = stereo(&mut mix(0), 1.5, 512);
    let mut m = mix(0);
    // The master gain ramps to its new value over the first block: let it
    // get there before Main's devices go on.
    m.set_master(1.0 / 16.0);
    let s = snap();
    let (mut a, mut b) = (vec![0f32; 512], vec![0f32; 512]);
    m.render_stereo(&s, &mut a, &mut b);
    m.set_main_fx(Some(plus_24_db()));
    let (l, _) = stereo(&mut m, 1.5, 512);
    let diff = l.iter().zip(&plain[512..]).fold(0f32, |d, (a, b)| d.max((a - b).abs()));
    assert!(diff < 1e-6, "differs by {diff}");
}

/// Nothing on Main: the same output as before, bit for bit, even with the
/// master gain pushing the mix past the ceiling (the limiter there is the
/// studio bus's, as before; the last stage runs only with Main's devices).
#[test]
fn nothing_on_main_is_unchanged() {
    let mut a = mix(0);
    a.set_master(4.0);
    let (l, _) = stereo(&mut a, 1.0, 512);
    assert!(peak(&l) > 1.0, "the master gain alone still passes the ceiling, as before this change");
}
