//! The chain on its own (batch 4, DC2): pass-through devices, smoothing
//! per control block, the activator, automation, block-size independence,
//! state carried across a swap, no allocation.

use super::*;
use crate::alloc_check::NoAllocGuard;
use chip::auto::AutoTarget;

/// The test device's parameters: a gain (smoothed) and a switch.
pub(crate) const PROBE_PARAMS: &[ParamSpec] = &[
    ParamSpec { name: "Gain", min: 0.0, max: 4.0, default: 1.0, smooth: true },
    ParamSpec { name: "Invert", min: 0.0, max: 1.0, default: 0.0, smooth: false },
];

/// A gain, with counters for what the chain asked of it.
#[derive(Clone, Debug, Default)]
pub struct Probe {
    pub calls: u64,
    pub resets: u32,
}

impl Fx for Probe {
    fn params(&self) -> &'static [ParamSpec] {
        PROBE_PARAMS
    }
    fn set_sample_rate(&mut self, _: f64) {}
    fn reset(&mut self) {
        self.resets += 1;
    }
    fn process(&mut self, b: &Block, l: &mut [f32], r: &mut [f32]) {
        self.calls += 1;
        for i in 0..l.len() {
            let mut g = b.value(0, i);
            if b.value(1, i) >= 0.5 {
                g = -g;
            }
            l[i] *= g;
            r[i] *= g;
        }
    }
}

const RATE: f64 = 48_000.0;

fn device(id: u32, kind: FxKind) -> (Device, Arc<DeviceCtl>) {
    let ctl = Arc::new(DeviceCtl::with(true, kind.neutral_params()));
    (Device::new(id, kind, ctl.clone(), RATE), ctl)
}

fn probe(c: &Chain, k: usize) -> &Probe {
    match &c.devices[k].effect {
        Effect::Probe(p) => p,
        _ => panic!("not a probe"),
    }
}

/// A test signal: a deterministic ramp-sine mix, different on each side.
fn signal(n: usize) -> (Vec<f32>, Vec<f32>) {
    let l = (0..n).map(|i| chip::math::sin(i as f64 * 0.031) as f32 * 0.5).collect();
    let r = (0..n).map(|i| chip::math::sin(i as f64 * 0.017 + 1.0) as f32 * 0.4).collect();
    (l, r)
}

fn run(c: &mut Chain, l: &mut [f32], r: &mut [f32], block: usize) {
    let mut at = 0;
    while at < l.len() {
        let n = block.min(l.len() - at);
        let _g = NoAllocGuard::new();
        c.process(&mut l[at..at + n], &mut r[at..at + n], at as u64, 0.0);
        at += n;
    }
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

/// The four effects pass the signal through until their tickets fill them
/// in: a chain of all four leaves both sides bit for bit, without allocating.
#[test]
fn the_four_stubs_pass_the_signal_through() {
    let devices = FxKind::ALL.iter().enumerate().map(|(i, &k)| device(i as u32, k).0).collect();
    let mut c = Chain::new(devices, RATE);
    let (l0, r0) = signal(5_000);
    let (mut l, mut r) = (l0.clone(), r0.clone());
    run(&mut c, &mut l, &mut r, 512);
    assert_eq!((bits(&l), bits(&r)), (bits(&l0), bits(&r0)));
    assert_eq!(c.latency(), 0);
    for k in FxKind::ALL {
        assert!(k.params().len() <= MAX_PARAMS);
    }
}

/// A smoothed parameter ramps to a new value in whole blocks (about 5 ms),
/// in a straight line, and ends exactly on it; a switch steps at the next
/// block boundary.
#[test]
fn a_parameter_ramps_over_whole_blocks_and_a_switch_steps() {
    let (d, ctl) = device(1, FxKind::Probe);
    let mut c = Chain::new(vec![d], RATE);
    let ones = |n| (vec![1f32; n], vec![1f32; n]);
    let (mut l, mut r) = ones(BLOCK * 4);
    run(&mut c, &mut l, &mut r, 64);
    assert!(l.iter().all(|&v| v == 1.0));
    ctl.set_param(0, 0.0);
    let ramp = ramp_blocks(RATE) as usize * BLOCK;
    assert_eq!(ramp, 8 * BLOCK, "5 ms at 48 kHz: 240 samples, 7.5 blocks, rounded to 8");
    let (mut l, mut r) = ones(ramp + BLOCK);
    let _ = &mut r;
    {
        let _g = NoAllocGuard::new();
        c.process(&mut l, &mut r, (BLOCK * 4) as u64, 0.0);
    }
    for w in l[..ramp].windows(2) {
        assert!(w[1] < w[0], "falls all the way: {w:?}");
    }
    assert!(l[ramp - 1] > 0.0 && l[ramp - 1] < 0.01, "the last ramp sample is one step above zero: {}", l[ramp - 1]);
    assert!(l[ramp..].iter().all(|&v| v == 0.0), "then exactly the target");
    // The switch: no ramp, the whole next block is inverted.
    ctl.set_param(0, 1.0);
    ctl.set_param(1, 1.0);
    let start = (BLOCK * 4 + ramp + BLOCK) as u64;
    let (mut l, mut r) = ones(BLOCK * 2);
    c.process(&mut l, &mut r, start, 0.0);
    assert!(l[..BLOCK].iter().all(|&v| v <= 0.0), "inverted from the boundary on");
}

/// The activator is a switch (spec §6): off passes the signal untouched and
/// skips the device (no CPU); on again clears it first. A chain whose
/// devices are all off equals no chain, bit for bit.
#[test]
fn the_activator_skips_and_clears_and_off_equals_deleted() {
    let (d, ctl) = device(1, FxKind::Probe);
    ctl.set_param(0, 0.5);
    let mut c = Chain::new(vec![d], RATE);
    let (l0, r0) = signal(4_096);
    let (mut l, mut r) = (l0.clone(), r0.clone());
    run(&mut c, &mut l, &mut r, 256);
    assert_ne!(bits(&l), bits(&l0));
    let calls = probe(&c, 0).calls;
    ctl.set_on(false);
    let (mut l, mut r) = (l0.clone(), r0.clone());
    {
        let _g = NoAllocGuard::new();
        c.process(&mut l, &mut r, 4_096, 0.0);
    }
    assert_eq!((bits(&l), bits(&r)), (bits(&l0), bits(&r0)), "off: the input, bit for bit");
    assert_eq!(probe(&c, 0).calls, calls, "off: never called");
    assert_eq!(probe(&c, 0).resets, 0);
    ctl.set_on(true);
    let (mut l, mut r) = (l0.clone(), r0.clone());
    c.process(&mut l, &mut r, 8_192, 0.0);
    assert_eq!(probe(&c, 0).resets, 1, "cleared once, when it came back");
    assert!(l.iter().zip(&l0).all(|(a, b)| *a == *b * 0.5), "on from the first block");
}

/// Automation reaches the device at the first block on or after its frame
/// tick's sample, overrides the control while the envelope exists, and
/// hands back to the control when it is gone.
#[test]
fn an_envelope_overrides_the_control_and_hands_back() {
    let (d, ctl) = device(7, FxKind::Probe);
    let mut c = Chain::new(vec![d], RATE);
    let target = AutoTarget::FxParam { device: 7, param: 0 };
    // A tick at sample 1000 (cycle = sample × CPU / rate) sets 0.25.
    let cycle = |s: u64| (s as f64 * CPU_HZ_NTSC / RATE).ceil() as u64;
    c.begin_tick();
    c.auto(cycle(1000), target, 0.25);
    c.end_tick(cycle(1000));
    let (mut l, mut r) = (vec![1f32; 4_000], vec![1f32; 4_000]);
    run(&mut c, &mut l, &mut r, 100);
    assert!(l[..1024].iter().all(|&v| v == 1.0), "before the block at 1024: the control");
    assert!(l[1024] == 1.0 && l[1025] < 1.0, "the ramp starts at the block on or after the tick (its first sample is the start value)");
    assert_eq!(l[3_000], 0.25);
    ctl.set_param(0, 2.0);
    let (mut l, mut r) = (vec![1f32; 1_000], vec![1f32; 1_000]);
    c.process(&mut l, &mut r, 4_000, 0.0);
    assert_eq!(l[999], 0.25, "the envelope wins over the control");
    // The next tick has no envelope for it: the control takes over.
    c.begin_tick();
    c.end_tick(cycle(5_000));
    let (mut l, mut r) = (vec![1f32; 2_000], vec![1f32; 2_000]);
    c.process(&mut l, &mut r, 5_000, 0.0);
    assert_eq!(l[1_999], 2.0);
    // The activator likewise.
    c.begin_tick();
    c.auto(cycle(7_000), AutoTarget::FxActive { device: 7 }, 0.0);
    c.auto(cycle(7_000), AutoTarget::FxParam { device: 99, param: 0 }, 0.0);
    c.end_tick(cycle(7_000));
    let (mut l, mut r) = (vec![1f32; 1_000], vec![1f32; 1_000]);
    c.process(&mut l, &mut r, 7_000, 0.0);
    assert_eq!(l[999], 1.0, "switched off by its envelope (an unknown device is ignored)");
}

/// The spec's block-size test: the same input and automation rendered in
/// blocks of 1, 64 and 4,096 samples gives the same output, bit for bit.
#[test]
fn the_output_is_the_same_in_any_block_size() {
    let render = |block: usize| {
        let (d, _ctl) = device(3, FxKind::Probe);
        let mut c = Chain::new(vec![d], RATE);
        let target = AutoTarget::FxParam { device: 3, param: 0 };
        for (k, v) in [(0u64, 1.0f32), (811, 0.3), (1_622, 3.0), (2_433, 0.0), (3_244, 1.7)] {
            c.begin_tick();
            c.auto(k * 1_000, target, v);
            c.end_tick(k * 1_000);
        }
        let (mut l, mut r) = signal(48_000);
        run(&mut c, &mut l, &mut r, block);
        (bits(&l), bits(&r))
    };
    let a = render(4_096);
    assert_eq!(a, render(64));
    assert_eq!(a, render(1));
    assert_eq!(a, render(333));
}

/// A new chain takes over the old one's state (a swap): the devices with
/// the same id and kind keep their effect (its tail) and ramps; a new
/// device starts fresh; waiting automation stays with its device.
#[test]
fn a_swap_keeps_the_devices_that_stay() {
    let (a, ctl_a) = device(1, FxKind::Probe);
    let mut old = Chain::new(vec![a, device(2, FxKind::Delay).0], RATE);
    let (mut l, mut r) = signal(1_000);
    run(&mut old, &mut l, &mut r, 100);
    let calls = probe(&old, 0).calls;
    old.begin_tick();
    old.auto(10_000_000, AutoTarget::FxParam { device: 1, param: 0 }, 0.5);
    old.end_tick(10_000_000);
    let mut new = Chain::new(vec![device(5, FxKind::Probe).0, Device::new(1, FxKind::Probe, ctl_a, RATE)], RATE);
    {
        let _g = NoAllocGuard::new();
        new.adopt(&mut old);
    }
    assert_eq!(probe(&new, 1).calls, calls, "device 1 moved and kept its state");
    assert_eq!(probe(&new, 0).calls, 0, "device 5 is new");
    assert_eq!(probe(&old, 0).calls, 0, "the old chain holds the fresh one (freed on the UI thread)");
    assert_eq!(new.n_events, 1);
}

/// A sample-rate change recomputes and allocates nothing.
#[test]
fn a_rate_change_does_not_allocate() {
    let devices = FxKind::ALL.iter().enumerate().map(|(i, &k)| device(i as u32, k).0).collect();
    let mut c = Chain::new(devices, RATE);
    let _g = NoAllocGuard::new();
    c.set_sample_rate(96_000.0);
    assert_eq!(c.sample_rate(), 96_000.0);
    assert_eq!(c.ramp, 15);
}

/// Feedback values flush to zero before they become subnormal.
#[test]
fn flush_keeps_subnormals_out() {
    assert_eq!(flush(f32::MIN_POSITIVE / 4.0), 0.0);
    assert_eq!(flush(-1e-35), 0.0);
    assert_eq!(flush(1e-20), 1e-20);
    // A decaying feedback loop never holds a subnormal.
    let mut x = 1.0f32;
    for _ in 0..100_000 {
        x = flush(x * 0.5);
        assert!(x == 0.0 || x.is_normal());
    }
}

/// An envelope for a parameter a device doesn't have changes nothing, and
/// its end never touches the activator.
#[test]
fn an_envelope_for_a_missing_parameter_changes_nothing() {
    let (d, _ctl) = device(4, FxKind::Probe);
    let mut c = Chain::new(vec![d], RATE);
    for (k, p) in [(1u64, 31u8), (2, 15), (3, 200)] {
        c.begin_tick();
        c.auto(k * 1_000, AutoTarget::FxParam { device: 4, param: p }, 0.0);
        c.end_tick(k * 1_000);
    }
    c.begin_tick();
    c.end_tick(4_000);
    let (mut l, mut r) = (vec![1f32; 2_000], vec![1f32; 2_000]);
    run(&mut c, &mut l, &mut r, 128);
    assert!(l.iter().all(|&v| v == 1.0), "still on, gain 1");
    assert_eq!(c.devices[0].auto_on, None);
}
