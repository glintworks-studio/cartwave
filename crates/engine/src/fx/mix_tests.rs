//! The chain in the mix (batch 4, DC2): a studio track with effects against
//! the same track on the shared bus, attaching and taking effects off while
//! notes sound, Main's insert and its bypass, envelopes, block sizes.

use super::*;
use crate::mixdown::Mixdown;
use crate::song::{ClipInput, SongSnapshot, StudioLane};
use crate::studio::{Rack, StudioTrack, TrackCtl, TrackFx};
use chip::auto::{AutoEnv, AutoPoint};
use chip::instrument::NONE;
use chip::voice::VoiceKind;

const ID: u32 = 7;
const RATE: f64 = 48_000.0;

fn ctl(gain: f32, pan: i8) -> Arc<TrackCtl> {
    let c = Arc::new(TrackCtl::new(gain, true, 0, chip::driver::Params::default().values[0]));
    c.set_pan(pan);
    c
}

fn rack(ctl: &Arc<TrackCtl>) -> Box<Rack> {
    let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
    Box::new(Rack::new(vec![StudioTrack::new(ID, VoiceKind::Pulse, ctl.clone(), 16, samples)]))
}

/// A three-note chord with a gap, then a held note (150 BPM: 1,920 ticks a
/// bar, about 0.8 s).
fn lane() -> StudioLane {
    let notes = [(0u32, 1_800u32, 60u8, None), (0, 1_800, 64, None), (0, 1_800, 67, None), (1_920, 3_840, 55, None)];
    StudioLane::build(ID, NONE, [ClipInput { lane: 0, start: 0, len: 96_000, inst: NONE, notes: &notes }])
}

fn mix(ctl: &Arc<TrackCtl>) -> Mixdown {
    let mut m = Mixdown::new(RATE);
    m.adopt_rack(rack(ctl));
    m.player.set_bpm(150.0);
    m.player.play();
    m
}

fn devices(kinds: &[(u32, FxKind)]) -> Vec<Device> {
    kinds.iter().map(|&(id, k)| Device::new(id, k, Arc::new(DeviceCtl::with(true, k.neutral_params())), RATE)).collect()
}

fn stubs() -> Vec<Device> {
    devices(&[(1, FxKind::Compressor), (2, FxKind::Limiter), (3, FxKind::Delay), (4, FxKind::Reverb)])
}

fn track_fx(d: Vec<Device>) -> Box<TrackFx> {
    Box::new(TrackFx::new(Chain::new(d, RATE)))
}

/// Renders `secs` in stereo blocks of `block`; `each(m, k)` runs before
/// block `k`. Returns left, right and whether it was stereo at the end.
fn render(m: &mut Mixdown, snap: &SongSnapshot, secs: f64, block: usize, mut each: impl FnMut(&mut Mixdown, usize)) -> (Vec<f32>, Vec<f32>, bool) {
    let n = (secs * RATE) as usize;
    let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
    let mut stereo = false;
    for (k, (a, b)) in l.chunks_mut(block).zip(r.chunks_mut(block)).enumerate() {
        each(m, k);
        stereo = m.render_stereo(snap, a, b);
    }
    (l, r, stereo)
}

fn max_diff(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).fold(0f32, |m, (x, y)| m.max((x - y).abs()))
}

fn peak(a: &[f32]) -> f32 {
    a.iter().fold(0f32, |m, v| m.max(v.abs()))
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

/// The null test (spec §8 d, "identity changes nothing"): a track whose
/// chain is the four pass-through stubs, at −6 dB and panned or not, sounds
/// as the same track on the shared bus within float rounding (its voices go
/// through their own buffer and filter, summed in another order), and stays
/// mono when it is centred.
#[test]
fn a_pass_through_chain_nulls_against_the_shared_path() {
    let snap = SongSnapshot::default().with_studio(vec![lane()]);
    for pan in [0i8, -20] {
        let c = ctl(0.5, pan);
        let (l0, r0, s0) = render(&mut mix(&c), &snap, 2.0, 512, |_, _| {});
        let mut m = mix(&c);
        assert!(m.set_track_fx(ID, Some(track_fx(stubs()))).is_none());
        let (l1, r1, s1) = render(&mut m, &snap, 2.0, 512, |_, _| {});
        assert_eq!(s0, s1, "pan {pan}: stereo the same");
        assert_eq!(s1, pan != 0);
        let d = max_diff(&l0, &l1).max(max_diff(&r0, &r1));
        eprintln!("DC2 null, pass-through chain, pan {pan}: max |diff| {d:e} (peak {})", peak(&l0));
        assert!(peak(&l0) > 0.1 && d < 1e-5, "pan {pan}: null {d:e} (peak {})", peak(&l0));
    }
}

/// The first effects on a sounding track take its voices without a click,
/// and taking them off gives them back (the track's buffers drain for
/// 50 ms, then return to the caller to free): the render with both swaps
/// nulls against the render with neither.
#[test]
fn attaching_and_taking_off_while_a_chord_sounds_is_seamless() {
    let snap = SongSnapshot::default().with_studio(vec![lane()]);
    let c = ctl(0.5, -20);
    let (l0, r0, _) = render(&mut mix(&c), &snap, 2.0, 512, |_, _| {});
    let mut drained = 0;
    let mut kept = None;
    let (l1, r1, _) = render(&mut mix(&c), &snap, 2.0, 512, |m, k| {
        if k == 20 {
            // 0.21 s: the chord sounds.
            let fx = track_fx(stubs());
            let _g = crate::alloc_check::NoAllocGuard::new();
            assert!(m.set_track_fx(ID, Some(fx)).is_none());
        }
        if k == 100 {
            // 1.07 s: the held note sounds.
            let _g = crate::alloc_check::NoAllocGuard::new();
            assert!(m.set_track_fx(ID, None).is_none(), "into a drain slot");
        }
        if let Some(d) = m.take_drained() {
            assert!(k >= 105, "drained 50 ms (5 blocks) after: block {k}");
            drained += 1;
            kept = Some(d);
        }
    });
    drop(kept);
    assert_eq!(drained, 1);
    let d = max_diff(&l0, &l1).max(max_diff(&r0, &r1));
    eprintln!("DC2 null, attach at 0.21 s and take off at 1.07 s: max |diff| {d:e}");
    assert!(d < 1e-5, "null {d:e}");
}

/// Replacing a track's chain keeps its buffers and the devices still in
/// it: no step in the sound, and the old one comes back to be freed.
#[test]
fn a_new_chain_on_a_track_keeps_its_sound() {
    let snap = SongSnapshot::default().with_studio(vec![lane()]);
    let c = ctl(1.0, 10);
    let mut first = mix(&c);
    first.set_track_fx(ID, Some(track_fx(stubs())));
    let (l0, r0, _) = render(&mut first, &snap, 1.0, 256, |_, _| {});
    let mut m = mix(&c);
    m.set_track_fx(ID, Some(track_fx(stubs())));
    let mut back = Vec::new();
    let (l1, r1, _) = render(&mut m, &snap, 1.0, 256, |m, k| {
        if k % 17 == 5 {
            let mut d = stubs();
            d.rotate_left(k % 4);
            let new = track_fx(d);
            let old = {
                let _g = crate::alloc_check::NoAllocGuard::new();
                m.set_track_fx(ID, Some(new))
            };
            back.push(old.expect("the old one"));
        }
    });
    assert_eq!(back.len(), 11);
    assert_eq!((bits(&l0), bits(&r0)), (bits(&l1), bits(&r1)), "pass-through chains: the same sound, bit for bit");
}

/// Main's effects come after the mix and before the master gain: four
/// pass-through stubs change nothing (bit for bit, mono and stereo
/// renders); a gain of 0.5 halves the output; the export's bypass leaves
/// them out.
#[test]
fn main_effects_sit_between_the_mix_and_the_master_gain() {
    let snap = SongSnapshot::default().with_studio(vec![lane()]);
    let c = ctl(1.0, 0);
    let (l0, _, _) = render(&mut mix(&c), &snap, 1.0, 512, |_, _| {});
    let with = |d: Vec<Device>, bypass: bool| {
        let mut m = mix(&c);
        assert!(m.set_main_fx(Some(Box::new(Chain::new(d, RATE)))).is_none());
        m.set_main_fx_bypass(bypass);
        render(&mut m, &snap, 1.0, 512, |_, _| {})
    };
    let (l1, r1, s1) = with(stubs(), false);
    assert!(!s1);
    assert_eq!(bits(&l1), bits(&l0));
    assert_eq!(bits(&r1), bits(&l0));
    let half = devices(&[(9, FxKind::Probe)]);
    half[0].ctl.set_param(0, 0.5);
    let (l2, _, _) = with(half.clone(), false);
    assert_eq!(bits(&l2), bits(&l0.iter().map(|v| v * 0.5).collect::<Vec<_>>()));
    let (l3, _, _) = with(half, true);
    assert_eq!(bits(&l3), bits(&l0), "bypassed");
    // The mono render: the stubs change nothing there either.
    let mut a = mix(&c);
    let mut b = mix(&c);
    b.set_main_fx(Some(Box::new(Chain::new(stubs(), RATE))));
    let (mut x, mut y) = (vec![0f32; 24_000], vec![0f32; 24_000]);
    for (p, q) in x.chunks_mut(500).zip(y.chunks_mut(500)) {
        a.render(&snap, p);
        b.render(&snap, q);
    }
    assert_eq!(bits(&x), bits(&y));
}

fn ramp_env(target: chip::auto::AutoTarget, from: f32, to: f32) -> (Vec<AutoEnv>, Vec<AutoPoint>) {
    (vec![AutoEnv { target, start: 0, len: 2 }], vec![AutoPoint { tick: 0, value: from, curve: 0.0 }, AutoPoint { tick: 3_840, value: to, curve: 0.0 }])
}

/// A track effect's envelope (and Main's, with no studio track) plays, and
/// the render is the same with any block size.
#[test]
fn effect_envelopes_play_the_same_in_any_block_size() {
    let (envs, pts) = ramp_env(chip::auto::AutoTarget::FxParam { device: 1, param: 0 }, 1.0, 0.0);
    let snap = SongSnapshot::default().with_studio(vec![lane().with_auto(envs, pts)]);
    let c = ctl(1.0, 0);
    let run = |block: usize| {
        let mut m = mix(&c);
        m.set_track_fx(ID, Some(track_fx(devices(&[(1, FxKind::Probe)]))));
        render(&mut m, &snap, 2.0, block, |_, _| {}).0
    };
    let a = run(4_096);
    assert_eq!(bits(&a), bits(&run(64)));
    assert_eq!(bits(&a), bits(&run(1_000)));
    // 150 BPM: the envelope reaches 0 at 1.6 s.
    assert!(peak(&a[2_400..9_600]) > 0.1 && peak(&a[80_000..]) == 0.0, "{} {}", peak(&a[2_400..9_600]), peak(&a[80_000..]));
    // Main's, on a console-only song (the hook that records Main's ticks).
    let notes = [(0u32, 7_680u32, 69u8, None)];
    let (envs, pts) = ramp_env(chip::auto::AutoTarget::FxParam { device: 9, param: 0 }, 1.0, 0.0);
    let snap = SongSnapshot::build([ClipInput { lane: 0, start: 0, len: 7_680, inst: NONE, notes: &notes }], 1).with_main_fx_auto(envs, pts);
    let run = |block: usize| {
        let mut m = Mixdown::new(RATE);
        m.player.set_bpm(150.0);
        m.player.play();
        m.set_main_fx(Some(Box::new(Chain::new(devices(&[(9, FxKind::Probe)]), RATE))));
        render(&mut m, &snap, 2.0, block, |_, _| {}).0
    };
    let a = run(4_096);
    assert_eq!(bits(&a), bits(&run(64)));
    assert!(peak(&a[2_400..9_600]) > 0.05 && peak(&a[80_000..]) == 0.0);
}

/// A track's fader and pan come after its chain (spec §2: devices, then
/// the mixer): with a chain that halves the level, the fader still sets the
/// level the track adds to the mix, and a fader envelope on a track with a
/// pass-through chain sounds as it does on the shared path.
#[test]
fn the_fader_and_pan_come_after_the_chain() {
    let snap = SongSnapshot::default().with_studio(vec![lane()]);
    let c = ctl(0.25, -30);
    let (l0, r0, _) = render(&mut mix(&c), &snap, 1.0, 512, |_, _| {});
    let mut m = mix(&c);
    let d = devices(&[(1, FxKind::Probe)]);
    d[0].ctl.set_param(0, 0.5);
    m.set_track_fx(ID, Some(track_fx(d)));
    let (l1, r1, _) = render(&mut m, &snap, 1.0, 512, |_, _| {});
    let e = l0.iter().zip(&l1).chain(r0.iter().zip(&r1)).fold(0f32, |m, (a, b)| m.max((a * 0.5 - b).abs()));
    eprintln!("DC2 chain at 0.5 before a 0.25 fader: max |diff| from half the plain track {e:e}");
    assert!(e < 1e-5, "half of the plain track: {e:e}");
    // A fader envelope.
    let (envs, pts) = ramp_env(chip::auto::AutoTarget::Gain, 0.0, -30.0);
    let snap = SongSnapshot::default().with_studio(vec![lane().with_auto(envs, pts)]);
    let c = ctl(1.0, 0);
    let (l0, _, _) = render(&mut mix(&c), &snap, 2.0, 512, |_, _| {});
    let mut m = mix(&c);
    m.set_track_fx(ID, Some(track_fx(stubs())));
    let (l1, _, _) = render(&mut m, &snap, 2.0, 512, |_, _| {});
    let d = max_diff(&l0, &l1);
    // The shared path steps the voices' gain four times per frame tick (band
    // limited); after the chain it is a straight line through the steps'
    // middles: never more than an eighth of a tick's change away. The
    // envelope falls 30 dB over 3,840 ticks: 40 ticks a frame at 150 BPM.
    let per_tick = 1.0 - chip::auto::db_to_gain(-30.0 * 40.0 / 3_840.0);
    let bound = peak(&l0) * per_tick / 8.0;
    eprintln!("DC2 fader envelope after a pass-through chain vs the shared path: max |diff| {d:e} (bound {bound:e}, peak {})", peak(&l0));
    assert!(d < bound, "fader envelope after the chain: {d:e} (bound {bound:e})");
}
