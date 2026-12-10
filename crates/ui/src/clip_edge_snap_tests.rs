//! A dragged clip's edges snap to other clips' edges as well as to the grid
//! (Live 12 manual 6.7: "Clips snap to the editing grid, as well as ... the
//! edges of other clips"; F2). The rule on its own, then the whole app built
//! with no window and sent the window events a mouse sends (as
//! `clip_title_tests`), at 100 % and 150 %.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::snap::EDGE_SNAP_PX;
use crate::state::{Arrangement, TICKS_PER_BAR};
use crate::theme::tokens::{CLIP_HEADER_HEIGHT, CLIP_V_INSET};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_CLIP_EDGE_SNAP_CHILD";
const BAR: u32 = TICKS_PER_BAR;

fn arr() -> Arrangement {
    let mut a = Arrangement::new_project();
    a.grid_opts.snap = true;
    a
}

/// Ticks in `px` logical px at this zoom.
fn ticks(a: &Arrangement, px: f64) -> i64 {
    (px / a.view.px_per_tick).round() as i64
}

#[test]
fn an_edge_near_another_clips_edge_snaps_to_it() {
    let a = arr();
    let g = a.grid().ticks as i64;
    let other = 2 * BAR as i64 + g / 3; // off the grid
    let near = other + ticks(&a, EDGE_SNAP_PX * 0.5);
    assert_eq!(a.snap_shift(&[near], &[other], false), other - near, "near: onto the clip's edge");
    // Any dragged edge may meet it (a moved clip's end, not only its start).
    let start = 5 * BAR as i64 + 37;
    assert_eq!(a.snap_shift(&[start, near], &[other], false), other - near, "the end snaps");
}

#[test]
fn far_from_any_clip_the_grid_snaps_the_first_edge() {
    let a = arr();
    let g = a.grid().ticks as i64;
    let other = 2 * BAR as i64 + g / 3;
    let far = other + ticks(&a, EDGE_SNAP_PX * 3.0);
    let s = a.snap_shift(&[far], &[other], false);
    assert_eq!((far + s) % g, 0, "on a grid line");
    assert_eq!(a.snap_shift(&[far], &[], false), a.grid().round(far) - far);
}

#[test]
fn the_bypass_key_or_no_grid_snaps_to_nothing() {
    let a = arr();
    let other = 2 * BAR as i64 + a.grid().ticks as i64 / 3;
    let near = other + ticks(&a, EDGE_SNAP_PX * 0.5);
    assert_eq!(a.snap_shift(&[near], &[other], true), 0, "the key held");
    let mut off = arr();
    off.grid_opts.snap = false;
    assert_eq!(off.snap_shift(&[near], &[other], false), 0, "Snap to Grid off");
}

/// Every clip's start and end but the dragged ones'.
#[test]
fn the_edges_are_the_other_clips() {
    let mut a = arr();
    let x = a.add_clip(0, 0, BAR);
    let y = a.add_clip(2, 3 * BAR + 5, 7);
    let mut e = a.clip_edges(&[x]);
    e.sort();
    assert_eq!(e, vec![(3 * BAR + 5) as i64, (3 * BAR + 12) as i64]);
    assert!(a.clip_edges(&[x, y]).is_empty());
}

#[test]
fn a_dragged_clip_snaps_to_other_clips_edges() {
    in_child("clip_edge_snap_tests::drags_in_its_own_process");
}

fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env("CARTWAVE_AUDIO", "0")
        .env_remove("CARTWAVE_NO_AUTO_KEYS")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    println!("{text}");
}

struct App {
    cx: BackendContext,
    ev: EventManager,
    scale: f32,
}

impl App {
    fn open(scale: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new(), scale };
        app.cx.set_scale_factor(scale as f64);
        app.cx.set_window_size(Entity::root(), 1440.0 * scale, 920.0 * scale);
        app.lay_out();
        app.send(AppEvent::Tick);
        app.lay_out();
        app
    }

    fn flush(&mut self) {
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.flush();
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.flush();
    }

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.flush();
    }

    fn arr<R>(&mut self, f: impl FnOnce(&mut Arrangement) -> R) -> R {
        let mut out = None;
        self.cx.context().data::<AppState>().s.arrangement.update(|a| out = Some(f(a)));
        self.lay_out();
        out.unwrap()
    }

    fn lanes(&mut self) -> BoundingBox {
        let s = self.scale;
        let cx = EventContext::new(self.cx.context());
        let e = cx.resolve_entity_identifier("arrangement").expect("the arrangement is built");
        let b = cx.cache.get_bounds(e);
        BoundingBox { x: b.x / s, y: b.y / s, w: b.w / s, h: b.h / s }
    }

    /// The window point (logical px) at `tick` (fractional) on `lane`, `dy` px below its top.
    fn at(&mut self, tick: f64, lane: usize, dy: f32) -> (f32, f32) {
        let b = self.lanes();
        let (x, top) = self.arr(|a| (a.view.tick_to_x(tick) as f32, a.lane_top(lane)));
        (b.x + x, b.y + top + dy)
    }

    fn point(&mut self, (x, y): (f32, f32)) {
        let s = self.scale;
        self.window(WindowEvent::MouseMove(x * s, y * s));
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32), mods: Modifiers) {
        *self.cx.modifiers() = mods;
        self.point(from);
        self.window(WindowEvent::MouseDown(MouseButton::Left));
        for i in 1..=4 {
            let t = i as f32 / 4.0;
            self.point((from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
        }
        self.window(WindowEvent::MouseUp(MouseButton::Left));
        *self.cx.modifiers() = Modifiers::empty();
        self.lay_out();
    }

    fn span(&mut self, id: u32) -> (i64, i64) {
        self.arr(|a| a.clip(id).map(|c| (c.start_ticks as i64, c.end_ticks() as i64)).unwrap())
    }
}

const TITLE_DY: f32 = CLIP_V_INSET + CLIP_HEADER_HEIGHT * 0.5;

#[test]
fn drags_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let alt = if cfg!(target_os = "macos") { Modifiers::SUPER } else { Modifiers::ALT };
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(scale);
        // A ends off the grid on track 1; C starts off the grid on track 3;
        // B, one bar long, is dragged on track 2.
        let (g, ppt) = app.arr(|a| (a.grid().ticks, a.view.px_per_tick));
        let off = g / 3;
        let near = 0.5 * EDGE_SNAP_PX / ppt; // ticks, inside the snap distance
        let (ia, ib, ic) = app.arr(|a| {
            a.clips.clear();
            a.selection.clear();
            a.view.scroll_ticks = 0.0;
            (a.add_clip(0, 0, 2 * BAR + off), a.add_clip(1, 4 * BAR, BAR), a.add_clip(2, 6 * BAR + off, BAR))
        });
        let a_end = app.span(ia).1;
        let (c0, c1) = app.span(ic);

        // Move B so its start comes just after A's end: it lands on A's end.
        let grab = 4.0 * BAR as f64 + BAR as f64 / 2.0;
        let (p, q) = (app.at(grab, 1, TITLE_DY), app.at(grab - (4 * BAR) as f64 + a_end as f64 + near, 1, TITLE_DY));
        app.drag(p, q, Modifiers::empty());
        assert_eq!(app.span(ib).0, a_end, "{scale}: B's start snaps to A's end");

        // Move B so its end comes just before C's start: its end lands on it.
        let (b0, _) = app.span(ib);
        let grab = b0 as f64 + BAR as f64 / 2.0;
        let to = grab + (c0 - BAR as i64 - b0) as f64 - near;
        let (p, q) = (app.at(grab, 1, TITLE_DY), app.at(to, 1, TITLE_DY));
        app.drag(p, q, Modifiers::empty());
        assert_eq!(app.span(ib).1, c0, "{scale}: B's end snaps to C's start");

        // Its right edge, dragged near C's end, lands on it.
        let (_, b1) = app.span(ib);
        let edge = b1 as f64 - 1.0 / ppt;
        let (p, q) = (app.at(edge, 1, TITLE_DY), app.at(edge + (c1 - b1) as f64 - near, 1, TITLE_DY));
        app.drag(p, q, Modifiers::empty());
        assert_eq!(app.span(ib).1, c1, "{scale}: B's right edge snaps to C's end");

        // With the bypass key held nothing snaps: B's start stays off A's end.
        let (b0, _) = app.span(ib);
        let grab = b0 as f64 + BAR as f64 / 2.0;
        let to = grab - b0 as f64 + a_end as f64 + 2.0 * near;
        let (p, q) = (app.at(grab, 1, TITLE_DY), app.at(to, 1, TITLE_DY));
        app.drag(p, q, alt);
        let s = app.span(ib).0;
        assert!(s != a_end && (s - a_end - (2.0 * near) as i64).abs() <= (2.0 / ppt) as i64 + 1, "{scale}: unsnapped, {s} vs {a_end}");
    }
}
