//! RS1: a track's height is grabbed by a band over the line under its row,
//! a few px on both sides, with ↕ whichever way the pointer comes in
//! (`views::row_edge`). The band's geometry, then the real interface built
//! with no window (as `arr_view_tests`), sent pointer moves, a drag and the
//! wheel. The interface tests run in a process of their own (the model reads
//! its folders from the environment).

use std::cell::Cell;

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::state::{self, Arrangement, ROW_HAIRLINE};
use crate::views::chrome::{compact_meter_rect, mute_key_rect, pan_box_rect, solo_key_rect, vol_box_rect, CLIP_HIT_H};
use crate::theme::tokens::KEY_SIZE;
use crate::views::header_layout::{row, HeaderLayout, COL_B_W};
use crate::views::chrome::TrackRow;
use crate::views::row_edge::{band_top, part_at, Part, BAND_H, CLIP_NOTCH_W, GRAB};
use crate::{AppEvent, AppState};

fn song(heights: &[f32]) -> Arrangement {
    let mut a = Arrangement::empty();
    a.lanes.truncate(heights.len());
    for (l, &h) in a.lanes.iter_mut().zip(heights) {
        l.height = h;
    }
    a
}

/// Every height a row can have.
fn heights() -> impl Iterator<Item = f32> {
    (state::ROW_H_MIN as i32..=state::ROW_H_MAX as i32).step_by(state::ROW_H_STEP as usize).map(|h| h as f32)
}

// A person finds a band of a few px on each side.
const _: () = assert!(GRAB >= 3.0);

#[test]
fn the_band_reaches_four_px_each_side_of_the_line_at_every_height() {
    for h in heights() {
        let a = song(&[h, 72.0, h]);
        for i in 0..3 {
            let line = a.lane_top(i) + a.lanes[i].height; // the hairline's top
            let top = band_top(&a, i);
            assert_eq!(line - top, GRAB, "{h} px, row {i}: above the line");
            assert_eq!(top + BAND_H - (line + ROW_HAIRLINE), GRAB, "{h} px, row {i}: below the line");
        }
    }
}

/// The band covers the row's bottom 4 px and the next row's top 4 px: no
/// control of a compact row is there (they sit 4 px inside), nor a full
/// row's keys, pan or fader thumb's travel.
#[test]
fn the_band_covers_no_control() {
    for right in [false, true] {
        for by_clips in [false, true] {
            for w in [crate::file::HEADER_W_MIN, crate::file::HEADER_W_MAX] {
                let l = HeaderLayout { w, right, by_clips, ..Default::default() }.with_tracks(64);
                for h in heights() {
                    let clear = |what: &str, (_, y, _, rh): (f32, f32, f32, f32)| {
                        assert!(y >= GRAB, "{h} px: {what} starts {y} px from the row's top, under the band");
                        assert!(y + rh <= h - GRAB + ROW_HAIRLINE, "{h} px: {what} ends {} px from the row's bottom", h - (y + rh));
                    };
                    if !row::parts(h).full {
                        clear("M", mute_key_rect(&l));
                        clear("S", solo_key_rect(&l));
                        clear("the pan box", pan_box_rect(&l));
                        clear("the volume box", vol_box_rect(&l));
                        clear("the meter", compact_meter_rect(&l, h));
                    } else {
                        clear("the keys", (0.0, row::KEYS_Y, 0.0, KEY_SIZE));
                        clear("the pan slider", (0.0, row::PAN_WELL_Y + row::PAN_WELL_H * 0.5 - row::HTHUMB_H * 0.5, 0.0, row::HTHUMB_H));
                        // The fader view: from its too-loud light at the top
                        // (the band's notch) to its dB value.
                        clear("the fader's travel and dB value", (0.0, CLIP_HIT_H, 0.0, row::db_value_y(h) - CLIP_HIT_H));
                    }
                }
            }
        }
    }
}

#[test]
fn under_the_line_a_full_rows_too_loud_light_keeps_its_click() {
    let l = HeaderLayout::default().with_tracks(8);
    let mid = l.col_b() + COL_B_W * 0.5;
    let below = GRAB + ROW_HAIRLINE + 1.0;
    // A full row under: its light (centred in the fader column) takes a 16 px notch.
    let a = song(&[72.0, 72.0]);
    assert_eq!(part_at(&a, &l, 0, mid, below), Part::ClipMark(1));
    assert_eq!(part_at(&a, &l, 0, mid + CLIP_NOTCH_W * 0.5 - 0.5, below), Part::ClipMark(1));
    assert_eq!(part_at(&a, &l, 0, mid + CLIP_NOTCH_W * 0.5 + 0.5, below), Part::Resize, "the rest of the fader column resizes");
    assert_eq!(part_at(&a, &l, 0, l.col_b() + 2.0, below), Part::Resize);
    assert_eq!(part_at(&a, &l, 0, mid, GRAB - 1.0), Part::Resize, "above the line: always the height");
    assert_eq!(part_at(&a, &l, 0, mid, GRAB), Part::Resize, "on the line");
    assert_eq!(part_at(&a, &l, 1, mid, below), Part::Resize, "under the last row: nothing");
    // A compact row under: no light up there.
    let a = song(&[72.0, 24.0]);
    assert_eq!(part_at(&a, &l, 0, mid, below), Part::Resize);
}

// ── the real interface ─────────────────────────────────────────────────────────────

const CHILD: &str = "CARTWAVE_TEST_ROW_EDGE_CHILD";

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

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

thread_local! {
    /// The pointer shape last set (as the window would show it).
    static CURSOR: Cell<CursorIcon> = const { Cell::new(CursorIcon::Default) };
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    fn open(scale: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(scale as f64);
        app.cx.set_window_size(Entity::root(), 1440.0 * scale, 920.0 * scale);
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

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.flush();
    }

    /// The pointer to (x, y) logical px.
    fn move_to(&mut self, x: f32, y: f32) {
        let k = self.cx.context().scale_factor();
        self.window(WindowEvent::MouseMove(x * k, y * k));
    }

    fn heights(&mut self) -> Vec<f32> {
        self.cx.context().data::<AppState>().s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.height).collect())
    }

    /// The window y of the hairline under track `lane` (logical px), and
    /// the band's left and width: from the track's row (RS2: the band has no
    /// view of its own; it spans the row).
    fn line_y(&mut self, lane: usize) -> (f32, f32, f32) {
        let k = self.cx.context().scale_factor();
        let h = self.heights()[lane];
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<TrackRow>(*e).is_some_and(|r| r.lane() == lane)).expect("the row is built");
        let b = self.cx.cache().get_bounds(e);
        (b.y / k + h, b.x / k, b.w / k)
    }

    fn cursor(&self) -> CursorIcon {
        CURSOR.with(|c| c.get())
    }

    /// Slowly from `from` to `to` (logical y) at x, 1 device px a step:
    /// the logical offsets from the line's top where the pointer was ↕.
    fn sweep(&mut self, x: f32, from: f32, to: f32, line: f32) -> Vec<f32> {
        let k = self.cx.context().scale_factor();
        let n = ((to - from).abs() * k).round() as i32;
        let dir = (to - from).signum();
        let mut on = vec![];
        for i in 0..=n {
            let y = from + dir * i as f32 / k;
            self.move_to(x, y);
            if self.cursor() == CursorIcon::NsResize {
                on.push(y - line);
            }
        }
        on
    }
}

/// From either side, at five places along the header, on full and compact
/// rows, at 100 % and 150 %: ↕ from 4 px above the line to 4 px under it, and
/// nowhere further; then a drag from under the line moves it.
#[test]
fn the_line_between_rows_shows_its_arrows_from_either_side_and_drags() {
    in_child("row_edge_tests::sweep_in_its_own_process");
}

#[test]
fn sweep_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0, 1.5] {
        for h in [72.0, 24.0] {
            let mut app = App::open(scale);
            for lane in 0..3 {
                app.send(AppEvent::SetLaneHeight(lane, h));
            }
            let (line, x0, w) = app.line_y(0);
            let l = app.cx.context().data::<AppState>().s.header.get_untracked();
            // The strip, the name, column A and column B left of the light's notch.
            for x in [x0 + 12.0, x0 + l.name_x() + 8.0, x0 + l.col_a() + 6.0, x0 + l.col_b() + 2.0] {
                assert!(x < x0 + w);
                let (top, bottom) = (line - h * 0.5, line + 1.0 + h * 0.5);
                for (way, on) in [("down", app.sweep(x, top, bottom, line)), ("up", app.sweep(x, bottom, top, line))] {
                    let what = format!("{h} px rows at {scale}, x {x}, moving {way}: ↕ at {on:?}");
                    let (lo, hi) = (on.iter().cloned().fold(f32::MAX, f32::min), on.iter().cloned().fold(f32::MIN, f32::max));
                    assert!(!on.is_empty(), "{what}");
                    // One device px of sampling and layout rounding either way.
                    let px = 1.0 / scale + 0.01;
                    assert!((lo + GRAB).abs() <= px, "{what}: from {lo} above");
                    assert!((hi - (ROW_HAIRLINE + GRAB - 1.0 / scale)).abs() <= px, "{what}: to {hi} below");
                    let steps = ((hi - lo) * scale).round() as usize + 1;
                    assert_eq!(on.len(), steps, "{what}: no gap");
                }
            }
            // A quick pass through the band (two moves the toolkit handles in
            // one go): out in the row, the arrow is back, not a stale ↕.
            let x = x0 + l.name_x() + 8.0;
            let k = app.cx.context().scale_factor();
            app.move_to(x, line - h * 0.5);
            assert_eq!(app.cursor(), CursorIcon::Default);
            app.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x * k, line * k));
            app.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x * k, (line + 1.0 + h * 0.5) * k));
            app.flush();
            assert_eq!(app.cursor(), CursorIcon::Default, "{h} px at {scale}: through the band in one go, then in the row below");
            // Drag from 2 px under the line: track 1 grows by what the pointer moved.
            app.move_to(x, line + 3.0);
            app.move_to(x, line + 2.0);
            assert_eq!(app.cursor(), CursorIcon::NsResize);
            app.window(WindowEvent::MouseDown(MouseButton::Left));
            for i in 1..=6 {
                app.move_to(x, line + 2.0 + 4.0 * i as f32);
                app.lay_out();
                assert_eq!(app.cursor(), CursorIcon::NsResize, "{h} px at {scale}: while dragging");
            }
            app.window(WindowEvent::MouseUp(MouseButton::Left));
            app.lay_out();
            let hs = app.heights();
            assert_eq!(hs[0], h + 24.0, "{h} px at {scale}: dragged 24 px down: {hs:?}");
            assert_eq!(hs[1], h, "only the track above the line");
            // Alt+wheel over the band: the track above, one step.
            let (line, _, _) = app.line_y(0);
            app.move_to(x, line - 2.0);
            *app.cx.modifiers() = Modifiers::ALT;
            app.window(WindowEvent::MouseScroll(0.0, 1.0));
            *app.cx.modifiers() = Modifiers::empty();
            app.lay_out();
            assert_eq!(app.heights()[0], h + 24.0 + 12.0, "{h} px at {scale}: Alt+wheel over the band");
        }
    }
}
