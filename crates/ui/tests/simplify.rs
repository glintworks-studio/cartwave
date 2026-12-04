//! Simplify Envelope (`src/simplify.rs`; R115): the deviation, the points
//! kept, the steps, undo, and what is heard.

use ui::automation::{quantised, AutoOwner, Envelope, Pt, DB_FLOOR};
use ui::history::{Doc, History};
use ui::params::{registry, Owner, Param};
use ui::simplify::{apply, simplify, LaneTime, TOLERANCE};

fn param(id: &str) -> Param {
    let t = Owner::Track { kind: chip::voice::VoiceKind::Pulse, channel: false };
    registry(t).into_iter().chain(registry(Owner::Main)).find(|p| p.id == id).unwrap()
}

fn range(p: &Param) -> f64 {
    (p.max - if p.min.is_finite() { p.min } else { DB_FLOOR }) as f64
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() * n as f64) as usize
    }
}

/// The greatest difference, sampled at every half tick of the points' span
/// and beside every point (both sides of a jump). `value_at` is what the
/// editor and the engine evaluate.
fn deviation(a: &Envelope, b: &Envelope) -> f64 {
    let end = a.points.last().unwrap().t as u64 + 100;
    let at = |t: f64| (a.value_at(t).unwrap() as f64 - b.value_at(t).unwrap() as f64).abs();
    let mut d = (0..end * 2).map(|i| at(i as f64 * 0.5)).fold(0.0, f64::max);
    for p in a.points.iter().chain(&b.points) {
        for t in [p.t as f64 - 1e-6, p.t as f64, p.t as f64 + 1e-6] {
            d = d.max(at(t));
        }
    }
    d
}

/// Every step change stays where it was (half ticks).
fn same_steps(p: &Param, a: &Envelope, b: &Envelope) -> bool {
    let end = a.points.last().unwrap().t as u64 + 100;
    (0..end * 2).all(|i| {
        let t = i as f64 * 0.5;
        quantised(p, a.value_at(t).unwrap()) == quantised(p, b.value_at(t).unwrap())
    })
}

/// A hand on a control, as touch recording writes it: a point about every
/// 1/30 s (at 150 BPM: 80 ticks), smooth moves and holds.
fn recording(r: &mut Rng, p: &Param, n: usize) -> Envelope {
    let lo = p.max - range(p) as f32;
    let (mut v, mut goal, mut t) = (p.default, p.default, 0u32);
    let mut pts = Vec::new();
    for k in 0..n {
        if k % 25 == 0 && r.next() < 0.7 {
            goal = lo + r.next() as f32 * (p.max - lo);
        }
        v += (goal - v) * 0.15;
        t += 70 + r.below(20) as u32;
        pts.push(Pt::new(t, if p.stepped { v.round() } else { v }));
    }
    Envelope::new(pts)
}

/// Anything: noise, jumps, curves, holds, the fader's −inf.
fn random(r: &mut Rng, p: &Param, n: usize) -> Envelope {
    let lo = p.max - range(p) as f32;
    let mut t = 0u32;
    let mut v = p.default;
    let mut pts = Vec::new();
    for _ in 0..n {
        t += [0, 1, 40, 80, 200][r.below(5)];
        v = match r.below(6) {
            0 => lo + r.next() as f32 * (p.max - lo),
            1 => lo,
            2 => v,
            _ => (v + (r.next() as f32 - 0.5) * 0.02 * (p.max - lo)).clamp(lo, p.max),
        };
        let c = if r.below(4) == 0 { (r.next() as f32 - 0.5) * 1.9 } else { 0.0 };
        pts.push(Pt { t, v, c });
    }
    Envelope::new(pts)
}

fn bits(p: &[Pt]) -> Vec<(u32, u32, u32)> {
    p.iter().map(|p| (p.t, p.v.to_bits(), p.c.to_bits())).collect()
}

const CONTINUOUS: [&str; 3] = ["track.gain", "track.pan", "main.gain"];
const DISCRETE: [&str; 5] = ["chip.duty", "macro.volume", "macro.pitch", "voice.detune", "track.active"];

/// The curve stays within the tolerance everywhere, and recordings lose most
/// of their points.
#[test]
fn recordings_stay_within_the_tolerance_and_get_shorter() {
    for id in CONTINUOUS {
        let p = param(id);
        let (mut before, mut after, mut worst) = (0, 0, 0.0f64);
        for seed in 1..=12 {
            let e = recording(&mut Rng(seed * 7919), &p, 240);
            let s = simplify(&e, &p, 0, u32::MAX).expect("a recording has points to lose");
            before += e.len();
            after += s.len();
            worst = worst.max(deviation(&e, &s) / range(&p));
        }
        println!("{id}: {before} points -> {after}, greatest deviation {:.4} % of the range", worst * 100.0);
        assert!(worst <= TOLERANCE, "{id}: {worst}");
        assert!(after * 4 < before, "{id}: {before} -> {after}");
    }
}

/// Random envelopes over random selections: the tolerance holds, every point
/// outside and the selection's first and last points are bit for bit the
/// same, and every point kept was one of the originals.
#[test]
fn random_envelopes_stay_within_the_tolerance_and_change_only_inside() {
    let mut r = Rng(0x5EED);
    let (mut changed, mut worst) = (0, 0.0f64);
    for round in 0..300 {
        let p = param(CONTINUOUS[round % 3]);
        let e = random(&mut r, &p, 60);
        let end = e.points.last().unwrap().t as usize + 1;
        let (a, b) = (r.below(end) as u32, r.below(end) as u32);
        let (t0, t1) = (a.min(b), a.max(b));
        let Some(s) = simplify(&e, &p, t0, t1) else { continue };
        changed += 1;
        assert!(s.len() < e.len());
        worst = worst.max(deviation(&e, &s) / range(&p));
        let outside = |x: &Envelope| bits(&x.points.iter().copied().filter(|p| p.t < t0 || p.t > t1).collect::<Vec<_>>());
        assert_eq!(outside(&e), outside(&s), "round {round}");
        let inside = |x: &Envelope| x.points.iter().copied().filter(|p| p.t >= t0 && p.t <= t1).collect::<Vec<_>>();
        let (i, j) = (inside(&e), inside(&s));
        // (The first point's own curve may change: it starts a new segment.)
        assert_eq!((i[0].t, i[0].v.to_bits()), (j[0].t, j[0].v.to_bits()), "round {round}");
        assert_eq!(bits(&i[i.len() - 1..]), bits(&j[j.len() - 1..]), "round {round}");
        assert!(j.iter().all(|q| i.iter().any(|p| p.t == q.t && p.v.to_bits() == q.v.to_bits())), "round {round}");
    }
    println!("{changed} of 300 changed, greatest deviation {:.4} % of the range", worst * 100.0);
    assert!(changed > 100, "{changed}");
    assert!(worst <= TOLERANCE, "{worst}");
}

/// The fader's −inf stays silent exactly where it was, and nothing else is.
#[test]
fn silence_stays_silence() {
    let p = param("track.gain");
    let mut r = Rng(99);
    let mut changed = 0;
    for _ in 0..40 {
        let e = random(&mut r, &p, 60);
        let Some(s) = simplify(&e, &p, 0, u32::MAX) else { continue };
        changed += 1;
        for i in 0..e.points.last().unwrap().t * 2 {
            let t = i as f64 * 0.5;
            let (a, b) = (e.value_at(t).unwrap(), s.value_at(t).unwrap());
            assert_eq!(a <= DB_FLOOR, b <= DB_FLOOR, "tick {t}: {a} {b}");
        }
    }
    assert!(changed > 10, "{changed}");
}

/// Discrete parameters play the same step at every tick; held runs thin out.
#[test]
fn discrete_parameters_keep_their_steps() {
    for id in DISCRETE {
        let p = param(id);
        let (mut before, mut after) = (0, 0);
        for seed in 1..=8 {
            for e in [recording(&mut Rng(seed * 104_729), &p, 240), random(&mut Rng(seed * 31), &p, 80)] {
                let Some(s) = simplify(&e, &p, 0, u32::MAX) else { continue };
                assert!(same_steps(&p, &e, &s), "{id} seed {seed}");
                before += e.len();
                after += s.len();
            }
        }
        println!("{id}: {before} points -> {after}, every step the same");
        assert!(after < before, "{id}");
    }
}

/// Running it again measures from what the first run left: each run is within
/// the tolerance of the curve it was given, and it stops.
#[test]
fn run_again_until_it_stops() {
    let p = param("track.gain");
    let (mut most, mut worst, mut grew) = (0, 0.0f64, 0);
    for seed in 1..=12 {
        let first = recording(&mut Rng(seed * 7919), &p, 240);
        let (mut e, mut runs) = (first.clone(), 0);
        while let Some(s) = simplify(&e, &p, 0, u32::MAX) {
            assert!(s.len() < e.len() && deviation(&e, &s) / range(&p) <= TOLERANCE);
            (e, runs) = (s, runs + 1);
        }
        most = most.max(runs);
        grew += (runs > 1) as u32;
        worst = worst.max(deviation(&first, &e) / range(&p));
    }
    println!("at most {most} runs, {grew} of 12 went past one; from the recording {:.4} % at most", worst * 100.0);
}

/// The shortest answer: on small envelopes, no smaller set of points (tried
/// exhaustively, with straight segments) is within the tolerance.
#[test]
fn no_smaller_set_of_straight_segments_is_within_the_tolerance() {
    let p = param("track.pan");
    let mut r = Rng(4242);
    for round in 0..30 {
        let mut e = recording(&mut r, &p, 9);
        e.points.iter_mut().for_each(|q| q.v += r.next() as f32);
        let got = simplify(&e, &p, 0, u32::MAX).map_or(e.len(), |s| s.len());
        let n = e.len();
        for mask in 0..1u32 << (n - 2) {
            if mask.count_ones() as usize + 2 >= got {
                continue;
            }
            let pts = (0..n).filter(|&i| i == 0 || i == n - 1 || mask >> (i - 1) & 1 == 1).map(|i| e.points[i]).collect();
            let d = deviation(&e, &Envelope::new(pts)) / range(&p);
            assert!(d > TOLERANCE * 0.998, "round {round}: {} points are enough ({d}), got {got}", mask.count_ones() + 2);
        }
    }
}

/// A bend becomes one curved segment, not several straight ones.
#[test]
fn a_bend_becomes_one_curved_segment() {
    let p = param("track.gain");
    let bend = Envelope::new(vec![Pt { t: 0, v: -60.0, c: 0.6 }, Pt::new(3840, 0.0)]);
    let e = Envelope::new((0..=48).map(|k| Pt::new(k * 80, bend.value_at((k * 80) as f64).unwrap())).collect());
    let s = simplify(&e, &p, 0, 3840).unwrap();
    assert_eq!(s.len(), 2, "{:?}", s.points);
    assert!((s.points[0].c - 0.6).abs() < 0.05, "{}", s.points[0].c);
    assert!(deviation(&e, &s) / range(&p) <= TOLERANCE);
}

/// A held value longer than the search looks ahead still becomes two points.
#[test]
fn a_long_hold_becomes_two_points() {
    let e = Envelope::new((0..5000).map(|k| Pt::new(k * 80, -6.0)).collect());
    assert_eq!(simplify(&e, &param("track.gain"), 0, u32::MAX).unwrap().len(), 2);
    let d = Envelope::new((0..5000).map(|k| Pt::new(k * 80, 2.0)).collect());
    assert_eq!(simplify(&d, &param("chip.duty"), 0, u32::MAX).unwrap().len(), 2);
}

/// Eleven minutes of one control recorded without a pause: the time it takes
/// (a limit in release builds only), and the tolerance still holds.
#[test]
fn a_long_recording_is_quick() {
    let p = param("track.gain");
    let e = recording(&mut Rng(3), &p, 20_000);
    let t = std::time::Instant::now();
    let s = simplify(&e, &p, 0, u32::MAX).unwrap();
    let took = t.elapsed();
    println!("{} points -> {} in {took:?}", e.len(), s.len());
    assert!(deviation(&e, &s) / range(&p) <= TOLERANCE);
    if !cfg!(debug_assertions) {
        assert!(took.as_secs_f32() < 2.0, "{took:?}");
    }
}

/// An empty range, a range with no points, a single point, two points and
/// envelopes that are simple already: nothing happens.
#[test]
fn nothing_to_do_changes_nothing() {
    let p = param("track.gain");
    let zigzag = Envelope::new((0..20).map(|k| Pt::new(k * 240, if k % 2 == 0 { 0.0 } else { -20.0 })).collect());
    let curve = Envelope::new(vec![Pt { t: 0, v: -30.0, c: 0.7 }, Pt::new(960, 0.0)]);
    let jump = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(960, 0.0), Pt::new(960, -20.0), Pt::new(1920, -20.0)]);
    for e in [Envelope::default(), Envelope::new(vec![Pt::new(480, -3.0)]), curve, jump, zigzag] {
        assert_eq!(simplify(&e, &p, 0, u32::MAX), None, "{:?}", e.points);
    }
    let e = recording(&mut Rng(5), &p, 100);
    assert!(simplify(&e, &p, 0, u32::MAX).is_some());
    let mid = e.points[50].t;
    for (t0, t1) in [(mid, mid), (mid + 1, mid + 2), (mid, mid + 1), (u32::MAX - 1, u32::MAX), (mid, mid - 1)] {
        assert_eq!(simplify(&e, &p, t0, t1), None, "{t0} .. {t1}");
    }
}

fn song(main: bool) -> (ui::file::Project, LaneTime, Envelope) {
    let mut p = ui::file::Project::new_empty();
    let n = p.arrangement.lanes.len();
    let l = p.arrangement.insert_track(n, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x4FA8E0));
    let owner = if main { AutoOwner::Main } else { AutoOwner::Track(p.arrangement.lanes[l].id) };
    let id = if main { "main.gain" } else { "track.gain" };
    let e = recording(&mut Rng(77), &param(id), 200);
    *p.arrangement.automation.edit(&(owner, id.to_string())) = e.clone();
    let end = e.points.last().unwrap().t;
    (p, LaneTime { owner, param: 0, t0: 0, t1: end }, e)
}

/// The command is one undo step and undo restores every bit; redo gives the
/// simplified envelope back. On a track and on Main. A selection with no
/// points changes nothing: no undo step, the same shared envelope.
#[test]
fn one_undo_step_restores_exactly() {
    for main in [false, true] {
        let (mut p, at, e) = song(main);
        let doc = |a: &ui::state::Arrangement| Doc::of(a, 150.0, a.console_params(ui::state::Target::FamicomVrc6));
        let key = (at.owner, if main { "main.gain" } else { "track.gain" }.to_string());
        let mut h = History::new(doc(&p.arrangement));
        let same = p.arrangement.automation.envs[&key].clone();
        assert_eq!(apply(&mut p.arrangement, LaneTime { t0: 1, t1: 2, ..at }), None);
        assert!(std::sync::Arc::ptr_eq(&same, &p.arrangement.automation.envs[&key]));
        assert!(!h.commit(doc(&p.arrangement)), "no undo step for nothing");

        let (before, after) = apply(&mut p.arrangement, at).expect("points to lose");
        assert!(before == e.len() && after < before);
        let simple = p.arrangement.automation.envs[&key].clone();
        assert_eq!(simple.len(), after);
        assert!(h.commit(doc(&p.arrangement)));
        assert_eq!(h.steps().0, 1);
        h.undo(doc(&p.arrangement)).unwrap().apply_to(&mut p.arrangement);
        assert_eq!(bits(&p.arrangement.automation.envs[&key].points), bits(&e.points));
        h.redo(doc(&p.arrangement)).unwrap().apply_to(&mut p.arrangement);
        assert_eq!(bits(&p.arrangement.automation.envs[&key].points), bits(&simple.points));
    }
}

/// A parameter or track that is gone (a stale menu) does nothing.
#[test]
fn a_parameter_that_is_gone_does_nothing() {
    let (mut p, at, e) = song(false);
    assert_eq!(apply(&mut p.arrangement, LaneTime { param: 999, ..at }), None);
    assert_eq!(apply(&mut p.arrangement, LaneTime { owner: AutoOwner::Track(u32::MAX), ..at }), None);
    assert_eq!(p.arrangement.automation.envs.values().next().unwrap().points, e.points);
}

/// The menu belongs to the selection: a right-click inside it, in its own
/// lane, and nowhere else. Its command is off with fewer than three points.
#[test]
fn the_menu_is_the_selections() {
    use ui::simplify::{menu, selection_at};
    use ui::views::autolanes::{lanes, LaneSel};
    let (mut p, at, e) = song(false);
    let a = &mut p.arrangement;
    a.set_auto_mode(true);
    let i = a.lanes.len() - 1;
    a.auto_lanes_only(i, vec!["track.gain".into(), "track.pan".into()]);
    let g = lanes(a);
    let (gain, pan) = (g.iter().find(|g| g.track == i && g.k == 0).unwrap(), g.iter().find(|g| g.track == i && g.k == 1).unwrap());
    let sel = LaneSel { key: gain.key.clone(), t0: 960, t1: 3840 };
    let hit = |t: f64, y: f32| selection_at(a, &g, Some(&sel), t, y);
    let want = LaneTime { owner: at.owner, param: 0, t0: 960, t1: 3840 };
    assert_eq!(hit(960.0, gain.top + 5.0), Some(want));
    assert_eq!(hit(3839.0, gain.top + 5.0), Some(want));
    assert_eq!(hit(3840.0, gain.top + 5.0), None, "past its end");
    assert_eq!(hit(959.0, gain.top + 5.0), None, "before its start");
    assert_eq!(hit(2000.0, pan.top + 5.0), None, "another lane");
    assert_eq!(hit(2000.0, gain.top - 5.0), None, "the track's row");
    assert_eq!(selection_at(a, &g, None, 2000.0, gain.top + 5.0), None, "no selection");
    let m = menu(a, want);
    assert!(m[0].label == "Simplify Envelope" && m[0].enabled);
    let (t0, t1) = (e.points[10].t, e.points[11].t);
    assert!(!menu(a, LaneTime { t0, t1, ..want })[0].enabled, "two points");
    assert!(!menu(a, LaneTime { t0: 1, t1: 2, ..want })[0].enabled, "none");
}

/// What is heard: a recorded fader ride over a held note, rendered before and
/// after. In 20 ms windows the level differs by no more than the tolerance
/// (0.38 dB); a discrete parameter renders bit for bit.
#[test]
fn renders_differ_by_no_more_than_the_tolerance() {
    use ui::notes::{Note, NoteFx};
    use ui::state::{Clip, TICKS_PER_BAR};
    let make = |id: &str, e: &Envelope| {
        let mut p = ui::file::Project::new_empty();
        p.loop_start_ticks = 0;
        p.loop_end_ticks = 4 * TICKS_PER_BAR;
        let n = p.arrangement.lanes.len();
        let lane = p.arrangement.insert_track(n, chip::voice::VoiceKind::Pulse, ui::theme::tokens::Rgba::hex(0x4FA8E0));
        let note = Note { id: 1, start: 0, len: 4 * TICKS_PER_BAR, pitch: 69, volume: None, fx: NoteFx::default() };
        p.arrangement.clips.push(std::sync::Arc::new(Clip::new(1, lane, 0, 4 * TICKS_PER_BAR, "s".into(), vec![note])));
        let t = p.arrangement.lanes[lane].id;
        *p.arrangement.automation.edit(&(AutoOwner::Track(t), id.into())) = e.clone();
        ui::export::render_channels(&p)
    };
    let p = param("track.gain");
    let mut e = recording(&mut Rng(2024), &p, 190);
    e.points.iter_mut().for_each(|q| q.v = q.v.clamp(-40.0, 6.0));
    let s = simplify(&e, &p, 0, u32::MAX).unwrap();
    let ((x, ch), (y, ch2)) = (make("track.gain", &e), make("track.gain", &s));
    assert_eq!((ch, x.len()), (ch2, y.len()));
    let w = 960 * ch as usize;
    let rms = |b: &[f32]| (b.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / b.len() as f64).sqrt();
    let (mut worst, mut heard) = (0.0f64, 0);
    for (a, b) in x.chunks_exact(w).zip(y.chunks_exact(w)) {
        let (ra, rb) = (rms(a), rms(b));
        if ra > 1e-4 {
            worst = worst.max((20.0 * (rb / ra).log10()).abs());
            heard += 1;
        }
    }
    println!("{} -> {} points: {heard} windows of 20 ms, greatest level difference {worst:.3} dB", e.len(), s.len());
    assert!(heard > 100, "the note sounds: {heard}");
    assert!(s.len() < e.len() && x != y, "the test has something to compare");
    assert!(worst <= TOLERANCE * range(&p) + 0.02, "{worst} dB");

    let d = param("macro.volume");
    let e = recording(&mut Rng(11), &d, 190);
    let s = simplify(&e, &d, 0, u32::MAX).unwrap();
    assert!(s.len() < e.len());
    assert!(make("macro.volume", &e).0 == make("macro.volume", &s).0, "discrete: bit for bit");
}
