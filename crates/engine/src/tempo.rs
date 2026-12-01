//! The tempo map (docs/tempo/SPEC.md): an envelope of BPM over song position,
//! as cells of constant tempo the audio thread looks up (`chip::tempo`).
//! Built on the UI thread, shared with the engine by the song snapshot.
//!
//! The time of a position is the integral of 1 / tempo. Each cell lasts
//! exactly that (Simpson's rule: pure arithmetic, the same on every machine),
//! and a curve is cut until no position inside a cell is more than
//! `MAX_ERROR_S` away from its time.

use chip::auto::{shape, AutoPoint};
use chip::player::PPQ;
use chip::tables::CPU_HZ_NTSC;
use chip::tempo::{Cell, Tempo};

/// The tempo's range (BPM): the tempo field's.
pub const MIN_BPM: f64 = 40.0;
pub const MAX_BPM: f64 = 300.0;

/// How far from its time a position inside a cell may be (seconds): about one
/// output sample.
const MAX_ERROR_S: f64 = 20e-6;

#[derive(Clone, Debug, PartialEq)]
pub struct TempoMap {
    cells: Vec<Cell>,
    id: u64,
}

/// Ticks per CPU cycle at `bpm`.
fn tpc(bpm: f64) -> f64 {
    bpm / 60.0 * PPQ / CPU_HZ_NTSC
}

impl TempoMap {
    /// The map of an envelope's points (`None`: no points).
    pub fn build(points: &[AutoPoint]) -> Option<Self> {
        let bpm = |v: f32| if v.is_finite() { (v as f64).clamp(MIN_BPM, MAX_BPM) } else { MIN_BPM };
        let (first, last) = (points.first()?, points.last()?);
        let mut m = Self { cells: Vec::with_capacity(points.len() + 1), id: 0 };
        let mut at = 0.0;
        if first.tick > 0 {
            at = m.flat(0.0, first.tick as f64, at, bpm(first.value));
        }
        for w in points.windows(2) {
            let (a, b) = (w[0], w[1]);
            let span = b.tick as f64 - a.tick as f64;
            if span <= 0.0 {
                continue; // a jump
            }
            let (va, vb) = (bpm(a.value), bpm(b.value));
            if va == vb {
                at = m.flat(a.tick as f64, span, at, va);
            } else {
                let v = |t: f64| va + (vb - va) * shape(((t - a.tick as f64) / span) as f32, a.curve) as f64;
                at = m.curve(&v, a.tick as f64, b.tick as f64, at);
            }
        }
        m.cells.push(Cell { tick: last.tick as f64, cycles: at, tpc: tpc(bpm(last.value)) });
        m.id = m.hash();
        Some(m)
    }

    fn flat(&mut self, tick: f64, span: f64, at: f64, bpm: f64) -> f64 {
        let tpc = tpc(bpm);
        self.cells.push(Cell { tick, cycles: at, tpc });
        at + span / tpc
    }

    /// Cells for `a .. b` of the curve `v`; returns the time at `b`.
    fn curve(&mut self, v: &impl Fn(f64) -> f64, a: f64, b: f64, at: f64) -> f64 {
        let mid = (a + b) * 0.5;
        let (va, vm, vb) = (v(a), v(mid), v(b));
        let cycles = (b - a) / 6.0 * (1.0 / tpc(va) + 4.0 / tpc(vm) + 1.0 / tpc(vb));
        // A cell whose tempo changes by a fraction d over its time T is at
        // most T d / 8 off in the middle when the change is even; by the
        // larger half's share (T d / 4) when it isn't.
        let d = (va - vm).abs().max((vm - vb).abs()) * 2.0 / va.min(vm).min(vb);
        if b - a > 1.0 && cycles / CPU_HZ_NTSC * d / 4.0 > MAX_ERROR_S {
            let at = self.curve(v, a, mid, at);
            return self.curve(v, mid, b, at);
        }
        self.cells.push(Cell { tick: a, cycles: at, tpc: (b - a) / cycles });
        at + cycles
    }

    /// FNV over the cells' bits; never 0 (which means no map).
    fn hash(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for c in &self.cells {
            for v in [c.tick, c.cycles, c.tpc] {
                h = (h ^ v.to_bits()).wrapping_mul(0x0000_0100_0000_01b3);
                h ^= h >> 32;
            }
        }
        h.max(1)
    }

    pub fn view(&self) -> Tempo<'_> {
        Tempo { id: self.id, cells: &self.cells }
    }

    /// The time (s) of song position `tick`.
    pub fn seconds_at(&self, tick: f64) -> f64 {
        self.view().cycles_at(tick) / CPU_HZ_NTSC
    }

    /// The song position `secs` after position `tick`.
    pub fn tick_after(&self, tick: f64, secs: f64) -> f64 {
        self.view().tick_at(self.view().cycles_at(tick) + secs * CPU_HZ_NTSC)
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::Command;
    use crate::core::Core;
    use crate::mixdown::Mixdown;
    use crate::shared::Shared;
    use crate::song::{ClipInput, SongSnapshot};
    use std::sync::Arc;

    fn pt(tick: u32, value: f32, curve: f32) -> AutoPoint {
        AutoPoint { tick, value, curve }
    }

    fn map(p: &[AutoPoint]) -> TempoMap {
        TempoMap::build(p).unwrap()
    }

    #[test]
    fn no_points_no_map_and_one_point_is_constant() {
        assert!(TempoMap::build(&[]).is_none());
        let m = map(&[pt(5000, 120.0, 0.0)]);
        for t in [0.0, 960.0, 5000.0, 96_000.0] {
            assert!((m.seconds_at(t) - t / 1920.0).abs() < 1e-9, "{t}");
        }
    }

    /// A straight ramp against its closed form, everywhere.
    #[test]
    fn a_ramp_is_within_the_error_bound_everywhere() {
        for (a, b, beats) in [(60.0f64, 180.0f64, 16.0f64), (40.0, 300.0, 1.0), (300.0, 40.0, 2400.0)] {
            let end = (beats * 960.0) as u32;
            let m = map(&[pt(0, a as f32, 0.0), pt(end, b as f32, 0.0)]);
            let s = (b - a) / beats;
            let mut worst = 0f64;
            for k in 0..=10_000 {
                let t = end as f64 * k as f64 / 10_000.0;
                let want = 60.0 / s * ((a + s * t / 960.0) / a).ln();
                worst = worst.max((m.seconds_at(t) - want).abs());
            }
            assert!(worst < 2.0 * MAX_ERROR_S, "{a} -> {b}: {worst:e} s");
            assert!(m.cells().len() < 20_000, "{} cells", m.cells().len());
        }
    }

    /// A curved segment against a fine numerical integral.
    #[test]
    fn a_curve_is_within_the_error_bound() {
        for c in [-0.95f32, -0.4, 0.4, 0.95] {
            let m = map(&[pt(0, 60.0, c), pt(15_360, 240.0, 0.0)]);
            let (n, mut secs, mut worst) = (400_000, 0f64, 0f64);
            let v = |t: f64| 60.0 + 180.0 * shape((t / 15_360.0) as f32, c) as f64;
            for k in 0..n {
                let t = 15_360.0 * (k as f64 + 0.5) / n as f64;
                secs += 15_360.0 / n as f64 / (v(t) / 60.0 * 960.0);
                worst = worst.max((m.seconds_at(15_360.0 * (k + 1) as f64 / n as f64) - secs).abs());
            }
            assert!(worst < 2.0 * MAX_ERROR_S, "curve {c}: {worst:e} s");
        }
    }

    #[test]
    fn positions_and_times_are_inverses_and_never_go_back() {
        let m = map(&[pt(0, 200.0, 0.7), pt(3000, 50.0, 0.0), pt(3000, 180.0, 0.0), pt(9000, 41.0, -0.5), pt(9000, 300.0, 0.0)]);
        let mut last = -1.0;
        for k in 0..12_000 {
            let s = m.seconds_at(k as f64);
            assert!(s > last, "tick {k}");
            last = s;
            assert!((m.view().tick_at(m.view().cycles_at(k as f64)) - k as f64).abs() < 1e-6);
        }
        assert!((m.tick_after(3000.0, 1.0) - m.view().tick_at((m.seconds_at(3000.0) + 1.0) * CPU_HZ_NTSC)).abs() < 1e-6);
    }

    #[test]
    fn values_out_of_range_play_at_the_nearest_tempo() {
        for (v, want) in [(-70.0, MIN_BPM), (0.0, MIN_BPM), (1e9, MAX_BPM), (f32::NAN, MIN_BPM)] {
            assert_eq!(map(&[pt(0, v, 0.0)]), map(&[pt(0, want as f32, 0.0)]), "{v}");
        }
    }

    #[test]
    fn the_id_follows_the_points() {
        let a = map(&[pt(0, 120.0, 0.0), pt(960, 90.0, 0.0)]);
        assert_eq!(a.id, map(&[pt(0, 120.0, 0.0), pt(960, 90.0, 0.0)]).id);
        for b in [[pt(0, 120.5, 0.0), pt(960, 90.0, 0.0)], [pt(0, 120.0, 0.1), pt(960, 90.0, 0.0)], [pt(0, 120.0, 0.0), pt(961, 90.0, 0.0)]] {
            assert_ne!(a.id, map(&b).id);
        }
    }

    fn song(points: &[AutoPoint]) -> SongSnapshot {
        let notes: Vec<_> = (0..64u32).map(|b| (b * 480, 240, 57 + (b % 12) as u8, None)).collect();
        SongSnapshot::build([ClipInput { lane: 0, start: 0, len: 64 * 480, inst: chip::instrument::NONE, notes: &notes }], 1).with_tempo(TempoMap::build(points).map(Arc::new))
    }

    fn core() -> (Box<Core>, rtrb::Producer<Command>, rtrb::Consumer<crate::core::Garbage>, Arc<Shared>) {
        let (tx, rx) = rtrb::RingBuffer::new(64);
        let (gtx, grx) = rtrb::RingBuffer::new(8);
        let shared = Arc::new(Shared::default());
        (Core::new(48_000, rx, gtx, shared.clone(), std::time::Instant::now()), tx, grx, shared)
    }

    fn pull(c: &mut Core, frames: usize, block: usize) -> Vec<f32> {
        let (mut all, mut out) = (Vec::new(), vec![0f32; block * 2]);
        while all.len() < frames {
            c.process(&mut out, 2, 0);
            all.extend(out.iter().step_by(2));
        }
        all.truncate(frames);
        all
    }

    /// Playback is the export: the engine's callback, at several buffer
    /// sizes, gives the offline render's samples, over two loop passes of a
    /// song with a ramp, a jump and a curve. It runs under the allocation
    /// checker (an allocation aborts the test binary).
    #[test]
    fn playback_equals_the_offline_render() {
        let points = [pt(0, 90.0, 0.0), pt(3840, 220.0, 0.5), pt(7680, 60.0, 0.0), pt(7680, 150.0, 0.0)];
        let snap = song(&points);
        let frames = 48_000 * 12;
        let mut m = Box::new(Mixdown::new(48_000.0));
        m.player.set_loop_end(9600.0);
        m.player.set_loop_start(1920.0);
        m.player.play();
        let mut want = vec![0f32; frames];
        m.render(&snap, &mut want);
        assert!(want.iter().any(|v| v.abs() > 0.05));
        for block in [64, 256, 441] {
            let (mut c, mut tx, _g, _) = core();
            for cmd in [Command::Song(Box::new(snap.clone())), Command::LoopEnd(9600.0), Command::LoopStart(1920.0), Command::Play] {
                tx.push(cmd).ok().unwrap();
            }
            assert!(pull(&mut c, frames, block) == want, "block {block}");
        }
    }

    /// Maps come and go while it plays: the position never jumps, and the old
    /// maps are freed on this thread (the checker would abort otherwise).
    #[test]
    fn a_new_map_while_playing_keeps_the_position() {
        let (mut c, mut tx, mut g, shared) = core();
        tx.push(Command::Song(Box::new(song(&[])))).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        let mut last = 0.0;
        for k in 0..60u32 {
            pull(&mut c, 480, 480);
            let p = shared.position().unwrap();
            // 10 ms at 300 BPM is 48 ticks.
            assert!(p.ticks >= last && p.ticks - last < 49.0, "{k}: {last} -> {}", p.ticks);
            last = p.ticks;
            let pts: Vec<AutoPoint> = if k % 3 == 0 { vec![] } else { vec![pt(0, 40.0 + k as f32, 0.2), pt(1920, 300.0 - k as f32, 0.0)] };
            tx.push(Command::Song(Box::new(song(&pts)))).ok().unwrap();
            while g.pop().is_ok() {}
        }
        assert!(last > 300.0, "{last}");
    }

    /// What is published for the playhead: the tempo under it.
    #[test]
    fn the_published_rate_is_the_tempo_at_the_playhead() {
        let (mut c, mut tx, _g, shared) = core();
        let snap = song(&[pt(0, 120.0, 0.0), pt(1920, 120.0, 0.0), pt(1920, 240.0, 0.0)]);
        tx.push(Command::Song(Box::new(snap))).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        pull(&mut c, 48_000 / 2, 480);
        assert!((shared.position().unwrap().ticks_per_frame * 48_000.0 - 1920.0).abs() < 1e-6);
        pull(&mut c, 48_000, 480);
        assert!((shared.position().unwrap().ticks_per_frame * 48_000.0 - 3840.0).abs() < 1e-6);
        // 1 s to position 1920, then 0.49 s at twice the tempo.
        let p = shared.position().unwrap().ticks;
        assert!((p - (1920.0 + 0.49 * 3840.0)).abs() < 2.0, "{p}");
    }
}
