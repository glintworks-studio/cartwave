//! Tests of the automation shapes (manual 26.6.3), on the real app model.

use super::*;
use crate::history::{Doc, History};
use crate::state::Snap;

/// A studio track's lane of `id` (or Main's), grid 1/4.
fn setup(id: &str, pts: &[(u32, f32, f32)]) -> (Arrangement, LaneGeo) {
    let mut a = Arrangement::new_project();
    a.snap = Snap::Quarter;
    a.grid_opts.adaptive = false;
    let owner = AutoOwner::Track(a.lanes[0].id);
    if id != "main.gain" {
        a.automation.shown.insert(owner, vec![id.into()]);
    }
    a.set_auto_mode(true);
    let g = if id == "main.gain" { autolanes::main_lanes(&a).into_iter().next().map(|g| autolanes::LaneGeo { top: 2.0, h: 40.0, ..g }) } else { autolanes::lanes(&a).into_iter().find(|g| g.track == 0 && g.param.id == id) };
    let g = g.expect("the lane");
    if !pts.is_empty() {
        *a.automation.edit(&g.key) = Envelope::new(pts.iter().map(|&(t, v, c)| Pt { t, v, c }).collect());
    }
    (a, g)
}

fn site(a: &Arrangement, g: &LaneGeo, sel: Option<(u32, u32)>) -> ShapeAt {
    let sel = sel.map(|(t0, t1)| LaneSel { key: g.key.clone(), t0, t1 });
    site_at(a, std::slice::from_ref(g), sel.as_ref(), None, g.top + 5.0).expect("a site")
}

/// Pan flat at 10, with `shape` in 960 .. 1920: its points there.
fn inserted(shape: Shape) -> Vec<(u32, f32)> {
    let (mut a, g) = setup("track.pan", &[(0, 10.0, 0.0), (9600, 10.0, 0.0)]);
    let at = site(&a, &g, Some((960, 1920)));
    assert!(apply(&mut a, (0.0, 120.0), at, shape));
    a.automation.get(&g.key).unwrap().points.iter().filter(|p| (960..=1920).contains(&p.t)).map(|p| (p.t, p.v)).collect()
}

/// 26.6.3: each shape's points, with the jumps that keep the outside.
/// Pan is -50 .. 50.
#[test]
fn every_shapes_points() {
    let (e0, e1) = ((960, 10.0), (1920, 10.0));
    let all = |mid: &[(u32, f32)]| [&[e0][..], mid, &[e1][..]].concat();
    assert_eq!(inserted(Shape::Triangle), all(&[(960, -50.0), (1440, 50.0), (1920, -50.0)]));
    assert_eq!(inserted(Shape::Sawtooth), all(&[(960, -50.0), (1920, 50.0)]));
    assert_eq!(inserted(Shape::InverseSawtooth), all(&[(960, 50.0), (1920, -50.0)]));
    assert_eq!(inserted(Shape::Square), all(&[(960, 50.0), (1440, 50.0), (1440, -50.0), (1920, -50.0)]));
    // The second row joins the values on either side: no jumps.
    assert_eq!(inserted(Shape::Adsr), [e0, (1200, 50.0), (1440, 0.0), (1680, 0.0), e1]);
    assert_eq!(inserted(Shape::RampToTop), [e0, (1680, 50.0), e1]);
    assert_eq!(inserted(Shape::RampToBottom), [e0, (1680, -50.0), e1]);
    assert_eq!(inserted(Shape::RampFromBottom), [e0, (1200, -50.0), e1]);
    assert_eq!(inserted(Shape::RampFromTop), [e0, (1200, 50.0), e1]);
}

/// 26.6.3: the waveforms are as they are, whatever is beside them.
#[test]
fn waveforms_ignore_their_surroundings() {
    for shape in [Shape::Sine, Shape::Triangle, Shape::Sawtooth, Shape::InverseSawtooth, Shape::Square] {
        let inside = |v: f32| -> Vec<Pt> {
            let (mut a, g) = setup("track.pan", &[(0, v, 0.0), (9600, v, 0.0)]);
            let at = site(&a, &g, Some((960, 1920)));
            assert!(apply(&mut a, (0.0, 120.0), at, shape));
            a.automation.get(&g.key).unwrap().points.iter().filter(|p| p.t > 960 && p.t < 1920).copied().collect()
        };
        assert_eq!(inside(-33.0), inside(17.0), "{shape:?}");
    }
}

/// One cycle of a sine within 1.5 % of the range, at its extremes exactly.
#[test]
fn the_sine_is_a_sine() {
    let (mut a, g) = setup("track.pan", &[]);
    let at = site(&a, &g, Some((960, 4800)));
    assert!(apply(&mut a, (0.0, 120.0), at, Shape::Sine));
    let e = a.automation.get(&g.key).unwrap();
    let mut worst = 0.0f64;
    for t in 961..4800 {
        let want = 50.0 * ((t - 960) as f64 / 3840.0 * std::f64::consts::TAU).sin();
        worst = worst.max((e.value_at(t as f64).unwrap() as f64 - want).abs() / 100.0);
    }
    println!("sine: greatest deviation {:.3} % of the range, {} points", worst * 100.0, e.len());
    assert!(worst < 0.015, "{worst}");
    assert_eq!((e.value_at(1920.0), e.value_at(3840.0)), (Some(50.0), Some(-50.0)));
}

/// The lane's range (a fader's bottom is -70, stored for -inf).
#[test]
fn shapes_fill_the_parameters_range() {
    for id in ["track.gain", "track.pan", "main.gain"] {
        for shape in Shape::ALL {
            let (mut a, g) = setup(id, &[(0, 0.0, 0.0)]);
            let (lo, hi) = (au::denorm(&g.param, 0.0), au::denorm(&g.param, 1.0));
            let at = site(&a, &g, Some((960, 1920)));
            assert!(apply(&mut a, (0.0, 120.0), at, shape), "{id} {shape:?}");
            let pts = &a.automation.get(&g.key).unwrap().points;
            let range = pts.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.v), h.max(p.v)));
            let want = match shape {
                Shape::RampToTop | Shape::RampFromTop => (0.0, hi),
                Shape::RampToBottom | Shape::RampFromBottom => (lo, 0.0),
                Shape::Adsr => (au::denorm(&g.param, 0.5).min(0.0), hi),
                _ => (lo, hi),
            };
            assert_eq!(range, want, "{id} {shape:?}");
        }
    }
}

/// Ramps read the envelope on their own side, across existing jumps.
#[test]
fn ramps_take_their_end_from_the_envelope_beside_them() {
    let pts = [(0, -20.0, 0.0), (960, -20.0, 0.0), (960, 5.0, 0.0), (1920, 5.0, 0.0), (1920, 30.0, 0.0), (3840, 30.0, 0.0)];
    // Halfway along each ramp's long part, between its end and the extreme.
    for (shape, t, v0, v1) in [(Shape::RampToTop, 1320.0, -20.0, 50.0), (Shape::RampToBottom, 1320.0, -20.0, -50.0), (Shape::RampFromBottom, 1560.0, -50.0, 30.0), (Shape::RampFromTop, 1560.0, 50.0, 30.0)] {
        let (mut a, g) = setup("track.pan", &pts);
        let at = site(&a, &g, Some((960, 1920)));
        assert!(apply(&mut a, (0.0, 120.0), at, shape));
        let e = a.automation.get(&g.key).unwrap();
        let mid = e.value_at(t).unwrap();
        assert!((mid - (v0 + v1) / 2.0).abs() < 1e-3, "{shape:?}: {mid}");
        assert_eq!((e.value_at(500.0), e.value_at(3000.0)), (Some(-20.0), Some(30.0)), "{shape:?}: outside");
    }
    // Inside a slope: the value the slope has there.
    let (mut a, g) = setup("track.pan", &[(0, 0.0, 0.0), (3840, 40.0, 0.0)]);
    let at = site(&a, &g, Some((960, 1920)));
    assert!(apply(&mut a, (0.0, 120.0), at, Shape::RampToTop));
    let e = a.automation.get(&g.key).unwrap();
    assert!((e.value_at(1320.0).unwrap() - 30.0).abs() < 1e-3, "10 to 50");
}

/// Nothing outside the shape changes, curved segments included.
#[test]
fn the_outside_stays() {
    for c in [0.0, 0.8, -0.6] {
        for (t0, t1) in [(960, 1920), (0, 960), (3000, 4200), (4800, 5760), (100, 6000), (480, 2880)] {
            for shape in Shape::ALL {
                let (mut a, g) = setup("track.pan", &[(480, -30.0, c), (2880, 40.0, c), (3840, -10.0, c)]);
                let before = a.automation.get(&g.key).unwrap().clone();
                let at = site(&a, &g, Some((t0, t1)));
                assert!(apply(&mut a, (0.0, 120.0), at, shape));
                let e = a.automation.get(&g.key).unwrap();
                for t in (0..7000).step_by(20).filter(|t| *t < t0 || *t > t1) {
                    let (w, v) = (before.value_at(t as f64).unwrap(), e.value_at(t as f64).unwrap());
                    assert!((w - v).abs() < 0.01, "{shape:?} {c} {t0}..{t1} at {t}: {w} -> {v}");
                }
            }
        }
    }
}

/// A lane without automation: outside, it stays at the control's value.
#[test]
fn a_lane_without_automation_keeps_its_value_outside() {
    for (id, v) in [("track.gain", -12.0), ("main.gain", -6.0)] {
        let (mut a, g) = setup(id, &[]);
        a.lanes[0].vol_db = -12.0;
        let at = site(&a, &g, Some((960, 1920)));
        assert!(apply(&mut a, (-6.0, 120.0), at, Shape::RampToTop));
        let e = a.automation.get(&g.key).unwrap();
        for t in [0.0, 900.0, 2000.0, 50000.0] {
            assert_eq!(e.value_at(t), Some(v), "{id} at {t}");
        }
        assert_eq!(e.points[0], Pt::new(960, v));
    }
}

/// Discrete parameters: the square, on whole steps; nothing else.
#[test]
fn discrete_parameters_take_only_the_square() {
    for id in ["voice.unison", "macro.volume", "track.active", "chip.duty"] {
        for shape in Shape::ALL {
            let (mut a, g) = setup(id, &[(0, 1.0, 0.0)]);
            let before = a.automation.envs.clone();
            let at = site(&a, &g, Some((960, 1920)));
            assert_eq!(apply(&mut a, (0.0, 120.0), at, shape), shape == Shape::Square, "{id} {shape:?}");
            if shape != Shape::Square {
                assert_eq!(a.automation.envs, before, "untouched");
                continue;
            }
            let e = a.automation.get(&g.key).unwrap();
            assert!(e.points.iter().all(|p| p.v == p.v.round()), "{id}");
            assert!(e.points.windows(2).all(|w| w[0].t == w[1].t || w[0].v == w[1].v), "{id}: a diagonal");
            assert_eq!((e.value_at(1000.0), e.value_at(1500.0)), (Some(g.param.max), Some(g.param.min)), "{id}");
        }
        let (a, g) = setup(id, &[]);
        let m = menu(&a, site(&a, &g, None));
        assert_eq!(m.iter().filter(|i| i.enabled && i.action != MenuAction::Separator).count(), 1, "{id}");
        assert!(m.iter().filter(|i| !i.enabled).all(|i| i.reason == WHY_DISCRETE));
    }
}

/// The menu: text items, all on for a continuous parameter.
#[test]
fn the_menu_lists_the_shapes() {
    let (a, g) = setup("track.gain", &[]);
    let at = site(&a, &g, None);
    let m = menu(&a, at);
    let items: Vec<_> = m.iter().filter(|i| i.action != MenuAction::Separator).collect();
    assert_eq!(items.len(), 10);
    for (i, s) in items.iter().zip(Shape::ALL) {
        assert_eq!((i.action, i.label.as_str(), i.enabled), (MenuAction::InsertShape(at, s), s.name(), true));
        assert!(i.swatch.is_none() && !i.grid);
    }
    assert_eq!(m[5].action, MenuAction::Separator, "two rows of five");
    let (w, h) = crate::views::chrome::menu_size_of(&m);
    println!("shape menu {w} x {h}");
    assert_eq!(w % 4.0, 0.0);
}

/// Every label and the disabled reason fit the 240 px menu (12 px in from
/// the rows, 4 px in from the edge; 12 and 11 px text) on one line.
#[test]
fn the_texts_fit_the_menu() {
    use crate::views::gfx::{self, Face};
    let room = 240.0 - 2.0 * (4.0 + 12.0);
    let label = gfx::font(Face::Medium, 12.0);
    let reason = gfx::font(Face::Medium, 11.0);
    let widest = Shape::ALL.iter().map(|s| gfx::text_width(&label, s.name())).fold(0.0, f32::max);
    let why = gfx::text_width(&reason, WHY_DISCRETE);
    println!("widest label {widest:.1} px, reason {why:.1} px, room {room} px");
    assert!(widest > 0.0 && widest <= room && why > 0.0 && why <= room);
}

/// Without a selection: at the marker, one grid step, at any grid.
#[test]
fn at_the_marker_it_is_one_grid_step() {
    for snap in Snap::ALL {
        for triplet in [false, true] {
            let (mut a, g) = setup("track.pan", &[]);
            (a.snap, a.grid_opts.triplet) = (snap, triplet);
            a.insert = (1234, 0);
            let step = a.grid().ticks;
            let at = site(&a, &g, None);
            assert_eq!((at.t0, at.t1), (1234, 1234 + step), "{snap:?}");
        }
    }
}

/// Where it goes: this lane's selection, a clip-area selection that covers
/// the track, else the marker. Outside the lanes: nowhere.
#[test]
fn the_site_is_the_selection_or_the_marker() {
    let (mut a, g) = setup("track.pan", &[]);
    a.insert = (3840, 0);
    let l = std::slice::from_ref(&g);
    let y = g.top + 5.0;
    let marker = (3840, 3840 + a.grid().ticks);
    let own = LaneSel { key: g.key.clone(), t0: 100, t1: 300 };
    let other = LaneSel { key: (g.key.0, "track.gain".into()), ..own.clone() };
    let ts = TimeSel { start: 0, end: 3840, lane0: 0, lane1: 0 };
    let get = |sel: Option<&LaneSel>, ts: Option<TimeSel>| site_at(&a, l, sel, ts, y).map(|s| (s.t0, s.t1));
    assert_eq!(get(Some(&own), None), Some((100, 300)));
    assert_eq!(get(Some(&own), Some(ts)), Some((100, 300)));
    assert_eq!(get(Some(&other), None), Some(marker));
    assert_eq!(get(None, Some(ts)), Some((0, 3840)));
    assert_eq!(get(None, Some(TimeSel { lane0: 1, lane1: 2, ..ts })), Some(marker));
    assert_eq!(site_at(&a, l, None, None, g.top - 1.0), None);
    assert_eq!(site_at(&a, l, None, None, y).unwrap().lane(&a).unwrap().1, g.key);
}

/// 26.6.3: both ends of every ramp, and of the ADSR, are the values beside
/// it, without a jump, whatever they are (also across jumps at the edges);
/// on the way it reaches the parameter's range.
#[test]
fn ramps_and_the_adsr_join_the_values_on_either_side() {
    for id in ["track.pan", "track.gain"] {
        for (u, w) in [(-20.0f32, 30.0f32), (5.0, -35.0), (0.0, 0.0), (-45.0, -45.0), (-30.0, -10.0)] {
            // (Within the fader's range.)
            let (u, w) = if id == "track.gain" { (u * 0.5 - 20.0, w * 0.5 - 20.0) } else { (u, w) };
            for jumps in [false, true] {
                let pts = if jumps {
                    vec![(0, u, 0.0), (960, u, 0.0), (960, -2.0, 0.0), (1920, -3.0, 0.0), (1920, w, 0.0), (3840, w, 0.0)]
                } else {
                    vec![(0, u, 0.0), (960, u, 0.0), (1920, w, 0.0), (3840, w, 0.0)]
                };
                for shape in [Shape::RampToTop, Shape::RampToBottom, Shape::RampFromBottom, Shape::RampFromTop, Shape::Adsr] {
                    let (mut a, g) = setup(id, &pts);
                    let at = site(&a, &g, Some((960, 1920)));
                    assert!(apply(&mut a, (0.0, 120.0), at, shape));
                    let p: Vec<Pt> = a.automation.get(&g.key).unwrap().points.iter().filter(|p| (960..=1920).contains(&p.t)).copied().collect();
                    let what = format!("{id} {shape:?} {u} {w} {jumps}: {p:?}");
                    let jump = p.windows(2).any(|q| q[0].t == q[1].t && q[0].v != q[1].v);
                    assert!(!jump, "{what}");
                    assert_eq!((p[0].t, p[0].v), (960, u), "{what}");
                    let last = p.last().unwrap();
                    assert_eq!((last.t, last.v), (1920, w), "{what}");
                    let (lo, hi) = (au::denorm(&g.param, 0.0), au::denorm(&g.param, 1.0));
                    let reach = if matches!(shape, Shape::RampToBottom | Shape::RampFromBottom) { lo } else { hi };
                    assert!(p[1..p.len() - 1].iter().any(|q| q.v == reach), "{what}");
                }
            }
        }
    }
}

/// The same ramp looks different next to other values: rising, falling.
#[test]
fn the_same_ramp_follows_its_surroundings() {
    let shape = |u: f32, w: f32| {
        let (mut a, g) = setup("track.pan", &[(0, u, 0.0), (960, u, 0.0), (1920, w, 0.0)]);
        let at = site(&a, &g, Some((960, 1920)));
        assert!(apply(&mut a, (0.0, 120.0), at, Shape::RampToTop));
        a.automation.get(&g.key).unwrap().clone()
    };
    let (low, high) = (shape(-40.0, -40.0), shape(40.0, 40.0));
    assert!(low.value_at(1000.0) < high.value_at(1000.0) && low.value_at(1900.0) < high.value_at(1900.0));
}

/// The song's last cell: the shape ends with the song; and the first one.
#[test]
fn the_last_cell_of_the_lane() {
    for t in [MAX_SONG_TICKS - 960, MAX_SONG_TICKS - 100, MAX_SONG_TICKS] {
        let (mut a, g) = setup("track.pan", &[(0, 0.0, 0.0)]);
        a.insert = (t, 0);
        let at = site(&a, &g, None);
        assert!(at.t0 < at.t1 && at.t1 <= MAX_SONG_TICKS, "{at:?}");
        for shape in Shape::ALL {
            let mut b = a.clone();
            assert!(apply(&mut b, (0.0, 120.0), at, shape));
            let e = b.automation.get(&g.key).unwrap();
            assert!(e.points.iter().all(|p| p.t <= MAX_SONG_TICKS));
            assert_eq!(e.value_at((at.t0 - 1) as f64), Some(0.0), "{shape:?}");
        }
    }
    let (mut a, g) = setup("track.pan", &[(0, 0.0, 0.0)]);
    a.insert = (0, 0);
    let at = site(&a, &g, None);
    assert!(apply(&mut a, (0.0, 120.0), at, Shape::Square));
    assert_eq!(a.automation.get(&g.key).unwrap().value_at(0.0), Some(50.0));
}

/// A selection of a few ticks (grid bypassed) stays in order and in range.
#[test]
fn a_tiny_selection_is_safe() {
    for len in 1..6 {
        for shape in Shape::ALL {
            let (mut a, g) = setup("track.pan", &[(0, 0.0, 0.0)]);
            let at = site(&a, &g, Some((960, 960 + len)));
            assert!(apply(&mut a, (0.0, 120.0), at, shape));
            let p = &a.automation.get(&g.key).unwrap().points;
            assert!(p.windows(2).all(|w| w[0].t <= w[1].t) && p.iter().all(|p| p.v.abs() <= 50.0 && p.c.abs() <= 0.98));
        }
    }
}

/// One undo step; undo gives back what was there, also an empty lane.
#[test]
fn one_undo_step() {
    for pts in [&[][..], &[(0, 5.0, 0.4), (3840, -5.0, 0.0)][..]] {
        for shape in Shape::ALL {
            let (mut a, g) = setup("track.pan", pts);
            let doc = |a: &Arrangement| Doc::of(a, 120.0, crate::instruments::default_params());
            let before = doc(&a);
            let mut h = History::new(before.clone());
            let at = site(&a, &g, Some((960, 1920)));
            assert!(apply(&mut a, (0.0, 120.0), at, shape));
            assert!(h.commit(doc(&a)), "{shape:?}");
            assert!(!h.commit(doc(&a)));
            let back = h.undo(doc(&a)).expect("a step");
            assert_eq!(back, before);
            assert!(!h.can_undo(), "one");
        }
    }
}

/// A neighbour in the next cell leaves the first shape as it was.
#[test]
fn two_cells_side_by_side() {
    let (mut a, g) = setup("track.pan", &[(0, 10.0, 0.0)]);
    for t in [960, 1920] {
        let at = site(&a, &g, Some((t, t + 960)));
        assert!(apply(&mut a, (0.0, 120.0), at, Shape::Sawtooth));
    }
    let pts: Vec<_> = a.automation.get(&g.key).unwrap().points.iter().map(|p| (p.t, p.v)).collect();
    assert_eq!(pts, [(0, 10.0), (960, 10.0), (960, -50.0), (1920, 50.0), (1920, -50.0), (2880, 50.0), (2880, 10.0)]);
}
