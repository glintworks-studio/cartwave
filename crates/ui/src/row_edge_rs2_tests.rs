//! RS2: the band over the line between two track rows (RS1) has no view of
//! its own; the header views it lies on find it. Its place in lane space
//! (`edge_at`), the too-loud light's notch from the fader's side, and the
//! real interface built with no window: no view per track beside the rows,
//! the line shown by the right row whichever way the pointer comes, the
//! notch's arrow. The interface test runs in a process of its own (the
//! model reads its folders from the environment), as `row_edge_tests`.

use std::cell::Cell;

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::state::{self, Arrangement, ROW_HAIRLINE};
use crate::views::chrome::TrackRow;
use crate::views::header_layout::{HeaderLayout, COL_B_W};
use crate::views::row_edge::{band_top, clip_mark_hit, edge_at, BAND_H, CLIP_NOTCH_W, GRAB};
use crate::{AppEvent, AppState};

fn song(heights: &[f32]) -> Arrangement {
    let mut a = Arrangement::empty();
    a.lanes.truncate(heights.len());
    for (l, &h) in a.lanes.iter_mut().zip(heights) {
        l.height = h;
    }
    a
}

#[test]
fn edge_at_finds_each_band_and_nothing_between() {
    let l = HeaderLayout::default().with_tracks(8);
    let x = 12.0;
    for h in (state::ROW_H_MIN as i32..=state::ROW_H_MAX as i32).step_by(state::ROW_H_STEP as usize).map(|h| h as f32) {
        let a = song(&[h, 72.0, h]);
        for i in 0..3 {
            let top = band_top(&a, i);
            assert_eq!(edge_at(&a, &l, x, top - 0.5), None, "{h} px, row {i}: just above its band");
            assert_eq!(edge_at(&a, &l, x, top), Some(i), "{h} px, row {i}: the band's top");
            assert_eq!(edge_at(&a, &l, x, top + BAND_H - 0.01), Some(i), "{h} px, row {i}: the band's bottom");
            assert_eq!(edge_at(&a, &l, x, top + BAND_H), None, "{h} px, row {i}: just under its band");
        }
        assert_eq!(edge_at(&a, &l, -1.0, band_top(&a, 0) + GRAB), None, "left of the header");
        assert_eq!(edge_at(&a, &l, l.row_w(), band_top(&a, 0) + GRAB), None, "right of the header");
    }
}

#[test]
fn the_notch_is_the_lights_from_both_sides() {
    let l = HeaderLayout::default().with_tracks(8);
    let mid = l.col_b() + COL_B_W * 0.5;
    let a = song(&[72.0, 72.0]);
    // Under the line, on the next full row's light: no band; beside it: the band.
    let under = a.lane_top(1) + 1.0;
    assert_eq!(edge_at(&a, &l, mid, under), None);
    assert_eq!(edge_at(&a, &l, mid + CLIP_NOTCH_W * 0.5 + 0.5, under), Some(0));
    // The fader's own side (x across its view, COL_B_W wide) agrees.
    let w = COL_B_W;
    assert!(clip_mark_hit(&a, 1, w * 0.5, w, 1.0));
    assert!(clip_mark_hit(&a, 1, w * 0.5 + CLIP_NOTCH_W * 0.5 - 0.5, w, 1.0));
    assert!(!clip_mark_hit(&a, 1, w * 0.5 + CLIP_NOTCH_W * 0.5 + 0.5, w, 1.0), "beside the notch: the band");
    assert!(!clip_mark_hit(&a, 1, w * 0.5, w, 4.0), "under the light's 4 px");
    // The first track has no band above: its light takes the whole column.
    assert!(clip_mark_hit(&a, 0, 2.0, w, 1.0));
    // Over the line: always the band.
    assert_eq!(edge_at(&a, &l, mid, a.lane_top(1) - ROW_HAIRLINE - 1.0), Some(0));
}

// ── the real interface ─────────────────────────────────────────────────────────────

const CHILD: &str = "CARTWAVE_TEST_ROW_EDGE_RS2_CHILD";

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
}

thread_local! {
    static CURSOR: Cell<CursorIcon> = const { Cell::new(CursorIcon::Default) };
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    fn open() -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), 1440.0, 920.0);
        app.cx.context().add_global_listener(|_, event| {
            event.map(|we: &WindowEvent, _| {
                if let WindowEvent::SetCursor(c) = we {
                    CURSOR.with(|cur| cur.set(*c));
                }
            });
        });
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
        self.lay_out();
    }

    fn move_to(&mut self, x: f32, y: f32) {
        self.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x, y));
        self.flush();
    }

    fn cursor(&self) -> CursorIcon {
        CURSOR.with(|c| c.get())
    }

    fn line(&mut self) -> Option<usize> {
        self.cx.context().data::<AppState>().s.row_edge.get_untracked()
    }

    /// Every track row: (its entity, its layout parent).
    fn rows(&mut self) -> Vec<(Entity, Entity)> {
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let parents: Vec<Option<Entity>> = all.iter().map(|e| c.tree.get_layout_parent(*e)).collect();
        let ecx = EventContext::new(c);
        all.iter()
            .zip(parents)
            .filter(|(e, _)| ecx.get_view_with::<TrackRow>(**e).is_some())
            .map(|(e, p)| (*e, p.expect("a row has a parent")))
            .collect()
    }

    /// The views laid out in `parent` (bindings don't count).
    fn laid_out_in(&mut self, parent: Entity) -> usize {
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        all.into_iter().filter(|e| !c.tree.is_ignored(*e) && c.tree.get_layout_parent(*e) == Some(parent)).count()
    }
}

#[test]
fn no_view_per_track_and_the_line_follows_the_band() {
    in_child("row_edge_rs2_tests::interface_in_its_own_process");
}

#[test]
fn interface_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    for lane in 0..3 {
        app.send(AppEvent::SetLaneHeight(lane, 72.0));
    }
    // The rows' container holds the rows and nothing else (RS1 added a view
    // per track there; outside Automation Mode no other header view is).
    let rows = app.rows();
    assert!(rows.len() >= 3, "{} rows", rows.len());
    let parent = rows[0].1;
    let children = app.laid_out_in(parent);
    assert_eq!(children, rows.len(), "the rows' container: one view per track, the row");

    let b = app.cx.cache().get_bounds(rows[0].0);
    let line = b.y + 72.0;
    let l = app.cx.context().data::<AppState>().s.header.get_untracked();
    let x = b.x + l.name_x() + 8.0;
    // From the middle of track 1 (the row under the line) up to 2 px under the
    // line: ↕ and track 0's line, though the pointer is in track 1's row.
    app.move_to(x, line + 36.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::Default, None));
    app.move_to(x, line + 3.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::NsResize, Some(0)), "coming up from below");
    // Across the line into track 0's row (a leave arrives after the move): kept.
    app.move_to(x, line - 2.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::NsResize, Some(0)), "over the line");
    // Out into track 0's middle: the arrow and no line.
    app.move_to(x, line - 36.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::Default, None), "off the band");
    // A quick pass from the band into the row below (both moves in one go).
    app.move_to(x, line - 2.0);
    app.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x, line));
    app.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x, line + 36.0));
    app.flush();
    assert_eq!((app.cursor(), app.line()), (CursorIcon::Default, None), "through the band in one go");
    // Under the line on track 1's too-loud light: the arrow, no line; beside it ↕.
    let mid = b.x + l.col_b() + COL_B_W * 0.5;
    app.move_to(mid, line + 36.0);
    app.move_to(mid, line + 2.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::Default, None), "the light's notch");
    app.move_to(mid + CLIP_NOTCH_W * 0.5 + 2.0, line + 2.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::NsResize, Some(0)), "beside the notch");
    // Straight onto the light from outside the fader (one move): its own line
    // (AR-98 at 150 % found the fader's line there).
    app.move_to(x, line + 36.0);
    app.move_to(mid, line + 2.0);
    let help = app.cx.context().data::<AppState>().s.hover_help.get_untracked();
    assert_eq!(help, crate::views::chrome::VolumeFader::CLIP_HELP, "onto the light in one move");
    // Straight out into the lanes, level with the line: no line left behind.
    app.move_to(b.x + b.w + 200.0, line + 2.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::Default, None), "out of the header");

    // Under the last row (the rows' viewport, no row there): its band too.
    let n = rows.len();
    for lane in 0..n {
        app.send(AppEvent::SetLaneHeight(lane, 24.0));
    }
    let last = app.rows()[n - 1].0;
    let b = app.cx.cache().get_bounds(last);
    let line = b.y + 24.0;
    let vp = app.cx.context().tree.get_layout_parent(parent).unwrap();
    let viewport = app.cx.cache().get_bounds(vp);
    assert!(viewport.y + viewport.h > line + 10.0, "room under {n} rows of 24 px");
    app.move_to(x, line + 20.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::Default, None), "well under the last row");
    app.move_to(x, line + 3.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::NsResize, Some(n - 1)), "just under the last row");
    app.move_to(x, line - 2.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::NsResize, Some(n - 1)), "over the last line");
    app.move_to(x, line + 20.0);
    assert_eq!((app.cursor(), app.line()), (CursorIcon::Default, None), "off it, under the rows");
    // A drag from under the last row: it grows.
    app.move_to(x, line + 2.0);
    app.cx.emit_window_event(Entity::root(), WindowEvent::MouseDown(MouseButton::Left));
    app.flush();
    for i in 1..=6 {
        app.move_to(x, line + 2.0 + 4.0 * i as f32);
        app.lay_out();
    }
    app.cx.emit_window_event(Entity::root(), WindowEvent::MouseUp(MouseButton::Left));
    app.flush();
    app.lay_out();
    let h = app.cx.context().data::<AppState>().s.arrangement.with_untracked(|a| a.lanes[n - 1].height);
    assert_eq!(h, 48.0, "dragged 24 px down from under the last row");
}
