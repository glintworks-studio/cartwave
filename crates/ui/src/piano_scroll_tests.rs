//! The piano roll's scrolling and header on the real interface (R13): the
//! whole app built with no window, laid out by the toolkit, sent the window
//! events a wheel, a trackpad and a mouse send, and read back. The model reads
//! its folders from the environment, so each test runs in a process of its own
//! (as `barfit_tests`).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::views::piano_roll::{RULER_H, VOL_GAP, VOL_H};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_PIANO_SCROLL_CHILD";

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

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

#[test]
fn the_wheel_scrolls_pitch_and_shift_scrolls_time() {
    in_child("piano_scroll_tests::wheel_in_its_own_process");
}

#[test]
fn the_scroll_bar_drags_the_rows() {
    in_child("piano_scroll_tests::bar_in_its_own_process");
}

#[test]
fn the_rows_are_the_channels_and_zoom() {
    in_child("piano_scroll_tests::rows_in_its_own_process");
}

#[test]
fn time_stops_at_the_clip_and_the_ruler_navigates() {
    in_child("piano_scroll_tests::time_in_its_own_process");
}

#[test]
fn the_header_keeps_its_buttons() {
    in_child("piano_scroll_tests::header_in_its_own_process");
}

struct App {
    cx: BackendContext,
    ev: EventManager,
    scale: f32,
}

impl App {
    /// The app in a `w` x `h` logical px window at `scale`, with the first
    /// clip of the first track open in the piano roll.
    fn open(w: f32, h: f32, scale: f32) -> App {
        let cx = crate::headless::app();
        let mut app = App { cx: BackendContext::new(cx), ev: EventManager::new(), scale };
        app.size(w, h);
        let id = app.state(|s| {
            s.s.arrangement.with_untracked(|a| a.clips.iter().filter(|c| c.lane == 0).min_by_key(|c| c.start_ticks).map(|c| c.id))
        });
        app.send(AppEvent::OpenPiano(id.expect("a clip on the first track")));
        app.lay_out();
        app
    }

    fn size(&mut self, w: f32, h: f32) {
        self.cx.set_scale_factor(self.scale as f64);
        self.cx.set_window_size(Entity::root(), w * self.scale, h * self.scale);
        self.lay_out();
        // The model reads the window's size on its tick.
        self.send(AppEvent::Tick);
        self.lay_out();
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

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    /// (top, scroll ticks, px per tick) of the piano roll's view.
    fn view(&mut self) -> (f32, f64, f64) {
        self.state(|s| s.s.piano.with_untracked(|p| (p.top, p.scroll_ticks, p.px_per_tick)))
    }

    /// The box of the view with `id`, in logical px.
    fn bounds(&mut self, id: &str) -> BoundingBox {
        let s = self.scale;
        let cx = EventContext::new(self.cx.context());
        let e = cx.resolve_entity_identifier(id).unwrap_or_else(|| panic!("no {id}"));
        let b = cx.cache.get_bounds(e);
        BoundingBox { x: b.x / s, y: b.y / s, w: b.w / s, h: b.h / s }
    }

    /// The pointer to (x, y) logical px of the window.
    fn point(&mut self, x: f32, y: f32) {
        let s = self.scale;
        self.window(WindowEvent::MouseMove(x * s, y * s));
    }

    fn mods(&mut self, m: Modifiers) {
        *self.cx.modifiers() = m;
    }

    /// A piano-roll command, as the Edit menu or a key sends it.
    fn cmd(&mut self, a: crate::shortcuts::Action) {
        self.cx.with_current(Entity::root(), |cx| {
            cx.emit_custom(Event::new(crate::PianoCmd(a)).target(Entity::root()).propagate(Propagation::Subtree))
        });
        self.flush();
    }

    /// The hover read-out (the row under the pointer).
    fn hover(&mut self) -> String {
        self.state(|s| s.s.piano.with_untracked(|p| p.hover.clone()))
    }

    /// (row height, clip length) of the open clip.
    fn rows_and_len(&mut self) -> (f32, u32) {
        self.state(|s| {
            let p = s.s.piano.get_untracked();
            let len = s.s.arrangement.with_untracked(|a| a.clip(p.clip.unwrap()).map(|c| c.len_ticks)).unwrap();
            (p.row_h, len)
        })
    }

    /// The largest `top` for this pane: rows minus the rows that fit.
    fn max_top(&mut self) -> f32 {
        // Scroll far down; the view stops at the last row.
        self.window(WindowEvent::MouseScroll(0.0, -1000.0));
        let (top, ..) = self.view();
        self.window(WindowEvent::MouseScroll(0.0, 1000.0));
        top
    }
}

#[test]
fn wheel_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(1440.0, 920.0, scale);
        let roll = app.bounds("piano-roll");
        assert!(roll.w > 600.0 && roll.h > 200.0, "the piano roll is open: {roll:?}");
        // BA2: time scrolls only while the clip is wider than the view (the
        // first clip, 4 bars, fits at the opening zoom): zoom in first.
        for _ in 0..3 {
            app.cmd(crate::shortcuts::Action::ZoomIn);
        }
        // Over the note grid.
        app.point(roll.x + roll.w * 0.5, roll.y + roll.h * 0.4);
        let (top0, t0, ppt) = app.view();
        assert!(top0 > 3.0, "{scale}: opened mid-range ({top0})");

        // The wheel down one notch: 3 rows lower, time unchanged.
        app.window(WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(app.view(), (top0 + 3.0, t0, ppt), "{scale}: wheel down");
        // Up one notch: back.
        app.window(WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(app.view(), (top0, t0, ppt), "{scale}: wheel up");

        // The edges: no further than the first and last row, and back at once.
        app.window(WindowEvent::MouseScroll(0.0, 1000.0));
        assert_eq!(app.view().0, 0.0, "{scale}: stops at the highest row");
        app.window(WindowEvent::MouseScroll(0.0, -1.0));
        assert_eq!(app.view().0, 3.0, "{scale}: no overshoot to scroll back from at the top");
        let max = app.max_top();
        assert!(max > 3.0, "{scale}: the rows overflow ({max})");
        app.window(WindowEvent::MouseScroll(0.0, -1000.0));
        assert_eq!(app.view().0, max, "{scale}: stops at the lowest row");
        app.window(WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(app.view().0, max - 3.0, "{scale}: no overshoot to scroll back from at the bottom");
        app.window(WindowEvent::MouseScroll(0.0, -1.0));

        // Shift + wheel down: later in time, rows unchanged (60 px a notch).
        app.mods(Modifiers::SHIFT);
        app.window(WindowEvent::MouseScroll(0.0, -2.0));
        let (top, t, _) = app.view();
        assert_eq!(top, max, "{scale}: Shift keeps the rows");
        assert!((t - (t0 + 120.0 / ppt)).abs() < 1e-6, "{scale}: Shift+wheel down scrolls later: {t}");
        // Shift with a sideways delta (macOS sends Shift+wheel that way).
        app.window(WindowEvent::MouseScroll(2.0, 0.0));
        assert!((app.view().1 - t0).abs() < 1e-6, "{scale}: Shift+sideways back");
        app.mods(Modifiers::empty());

        // A trackpad: pixel deltas arrive as fractions of a notch, both axes
        // in one event (left and up: content moves right and down).
        let (top, t, _) = app.view();
        app.window(WindowEvent::MouseScroll(-0.5, 0.25));
        let (top2, t2, _) = app.view();
        assert!((top2 - (top - 0.75)).abs() < 1e-5, "{scale}: a swipe scrolls rows smoothly: {top} -> {top2}");
        assert!((t2 - (t + 30.0 / ppt)).abs() < 1e-6, "{scale}: and time at once: {t} -> {t2}");

        // Ctrl / Cmd + wheel still zooms time.
        app.mods(Modifiers::CTRL);
        app.window(WindowEvent::MouseScroll(0.0, 1.0));
        let (top3, _, ppt3) = app.view();
        assert!((ppt3 / ppt - 1.15).abs() < 1e-9, "{scale}: Ctrl+wheel zooms: {ppt} -> {ppt3}");
        assert_eq!(top3, top2, "{scale}: zoom keeps the rows");
        app.mods(Modifiers::empty());
    }
}

#[test]
fn bar_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(1440.0, 920.0, scale);
        let roll = app.bounds("piano-roll");
        // From the top.
        app.point(roll.x + roll.w * 0.5, roll.y + roll.h * 0.4);
        app.window(WindowEvent::MouseScroll(0.0, 1000.0));
        let max = app.max_top();
        let (_, t0, _) = app.view();

        // The bar: 4 px wide, 4 px in from the grid's right edge, from 4 px
        // under the ruler (18) to 4 px over the grid's bottom (the volume
        // lane, 56 + 6, is below it).
        let x = roll.x + roll.w - 6.0;
        let (y0, y1) = (roll.y + RULER_H + 4.0, roll.y + roll.h - VOL_H - VOL_GAP - 4.0);
        let len = y1 - y0;
        // The thumb is at the top: grab it and drag it all the way down.
        app.point(x, y0 + 2.0);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.point(x, y0 + len * 0.5);
        let mid = app.view().0;
        assert!(mid > 0.0 && mid < max, "{scale}: half way: {mid} of {max}");
        app.point(x, y1 + 200.0);
        assert_eq!(app.view().0, max, "{scale}: the thumb stops at the lowest row");
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        assert_eq!(app.view().1, t0, "{scale}: the bar doesn't scroll time");
        let notes = app.state(|s| {
            let id = s.s.piano.with_untracked(|p| p.clip).unwrap();
            s.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.notes.len()))
        });

        // A press on the track above the thumb jumps there.
        app.point(x, y0 + 4.0);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        assert!(app.view().0 < max * 0.25, "{scale}: a press on the track jumps: {}", app.view().0);
        // A double-click on the bar adds no note.
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        app.window(WindowEvent::MouseDoubleClick(MouseButton::Left));
        let after = app.state(|s| {
            let id = s.s.piano.with_untracked(|p| p.clip).unwrap();
            s.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.notes.len()))
        });
        assert_eq!(after, notes, "{scale}: the bar takes presses, not the grid");
    }
}

#[test]
fn header_in_its_own_process() {
    if !is_child() {
        return;
    }
    // The longest read-outs: a piano row's and the noise rows' note.
    let long = [
        "C#3   period 1234   +12.3 cents".to_string(),
        "noise period index 15   (the Period control overrides the row)".to_string(),
    ];
    for scale in [1.0f32, 1.5] {
        for w in [crate::MIN_WINDOW_SIZE.0 as f32, 1280.0, 1440.0, 1920.0] {
            let mut app = App::open(w, 920.0, scale);
            for text in long.iter().chain([&String::new()]) {
                app.state(|s| s.s.piano.update(|p| p.hover = text.clone()));
                app.lay_out();
                let panel = app.bounds("piano-roll");
                let close = app.bounds("piano-close");
                let readout = app.bounds("piano-readout");
                let hint = app.bounds("piano-hint");
                let eps = 1.0 / scale + 0.01;
                let at = format!("{w} px at {scale} with {text:?}");
                // Close is whole and inside the panel, on the roll's right edge.
                assert!(close.w >= 40.0, "{at}: Close is squeezed: {close:?}");
                assert!(close.x + close.w <= panel.x + panel.w + eps, "{at}: Close is cut: {close:?} panel {panel:?}");
                // Left to right, nothing overlaps.
                assert!(readout.x + readout.w <= hint.x + eps, "{at}: read-out {readout:?} over hint {hint:?}");
                assert!(hint.x + hint.w <= close.x + eps, "{at}: hint {hint:?} over Close {close:?}");
                assert!(readout.w <= 280.0 + eps, "{at}: read-out wider than its slot: {readout:?}");
                println!("{at}: readout {:.0}+{:.0} hint {:.0}+{:.0} close {:.0}+{:.0}", readout.x, readout.w, hint.x, hint.w, close.x, close.w);
            }
        }
    }
}

/// BA2: the rows are the notes the channel plays (scrolling stops on a
/// playable row at both ends); Alt + wheel zooms them in 4 px steps around
/// the pointer; H fits the notes; Page Up / Down scroll an octave or a row.
#[test]
fn rows_in_its_own_process() {
    if !is_child() {
        return;
    }
    use crate::shortcuts::Action;
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(1440.0, 920.0, scale);
        let roll = app.bounds("piano-roll");
        let (gy0, gy1) = (roll.y + RULER_H, roll.y + roll.h - VOL_H - VOL_GAP);
        let x = roll.x + roll.w * 0.5;
        // The top edge: the highest row shown is one the channel plays.
        app.point(x, gy0 + 40.0);
        app.window(WindowEvent::MouseScroll(0.0, 1000.0));
        app.point(x, gy0 + 1.0);
        let top_row = app.hover();
        assert!(top_row.contains("period"), "{scale}: the top row plays: {top_row:?}");
        // The bottom edge, the same.
        app.window(WindowEvent::MouseScroll(0.0, -1000.0));
        app.point(x, gy1 - 1.0);
        let bottom_row = app.hover();
        assert!(bottom_row.contains("period"), "{scale}: the bottom row plays: {bottom_row:?}");
        assert!(bottom_row.starts_with("A1"), "{scale}: Pulse's lowest note is A1: {bottom_row:?}");

        // Alt + wheel up: rows 4 px taller, the row under the pointer stays.
        app.point(x, gy0 + 200.0);
        let under = app.hover();
        assert_eq!(app.rows_and_len().0, 12.0, "{scale}: default row height");
        app.mods(Modifiers::ALT);
        app.window(WindowEvent::MouseScroll(0.0, 1.0));
        assert_eq!(app.rows_and_len().0, 16.0, "{scale}: one notch, one 4 px step");
        app.point(x, gy0 + 200.0);
        assert_eq!(app.hover(), under, "{scale}: the row under the pointer stays put");
        app.window(WindowEvent::MouseScroll(0.0, 20.0));
        assert_eq!(app.rows_and_len().0, 32.0, "{scale}: stops at 32");
        // Down: never shorter than what fills the grid (76 rows in ~840 px: 12).
        app.window(WindowEvent::MouseScroll(0.0, -20.0));
        let small = app.rows_and_len().0;
        assert_eq!(small, 8.0, "{scale}: stored at the smallest step");
        // A trackpad's fractions add up to whole steps.
        app.window(WindowEvent::MouseScroll(0.0, 0.5));
        assert_eq!(app.rows_and_len().0, 8.0, "{scale}: half a notch: no step yet");
        app.window(WindowEvent::MouseScroll(0.0, 0.5));
        assert_eq!(app.rows_and_len().0, 12.0, "{scale}: the second half: one step");
        app.mods(Modifiers::empty());

        // Page Down: an octave lower; Shift: one row; Up: back.
        app.window(WindowEvent::MouseScroll(0.0, 1000.0));
        let (t0, ..) = app.view();
        app.cmd(Action::PageOctaveDown);
        assert_eq!(app.view().0, t0 + 12.0, "{scale}: Page Down: an octave");
        app.cmd(Action::PageRowDown);
        assert_eq!(app.view().0, t0 + 13.0, "{scale}: Shift+Page Down: a row");
        app.cmd(Action::PageRowUp);
        app.cmd(Action::PageOctaveUp);
        assert_eq!(app.view().0, t0, "{scale}: and back up");

        // H: the notes fit the height, centred: every note's row is in view.
        app.cmd(Action::FitHeight);
        let h = app.rows_and_len().0;
        assert!((8.0..=32.0).contains(&h) && h % 4.0 == 0.0, "{scale}: H picks a 4 px step: {h}");
        let (in_view, total) = app.state(|s| {
            let p = s.s.piano.get_untracked();
            let c = s.s.arrangement.with_untracked(|a| a.clip(p.clip.unwrap()).cloned()).unwrap();
            let kind = crate::notes::RowKind::for_lane(0);
            let (_, hi) = kind.playable_rows();
            let rows = (gy1 - gy0) / p.row_h;
            let shown = |r: u32| {
                let from_top = (hi - r) as f32;
                from_top >= p.top && from_top + 1.0 <= p.top + rows
            };
            let n: Vec<_> = c.audible_notes().collect();
            (n.iter().filter(|n| shown(kind.row_of(n.pitch))).count(), n.len())
        });
        assert!(total > 0 && in_view == total, "{scale}: H shows every note: {in_view} of {total}");

        // PR-60: Esc / Close and reopen keep the selection.
        app.cmd(Action::SelectAll);
        let (cid, sel) = app.state(|s| s.s.piano.with_untracked(|p| (p.clip.unwrap(), p.sel.clone())));
        assert!(!sel.is_empty());
        app.send(AppEvent::ClosePiano);
        app.send(AppEvent::OpenPiano(cid));
        app.lay_out();
        assert_eq!(app.state(|s| s.s.piano.with_untracked(|p| p.sel.clone())), sel, "{scale}: reopening keeps the selection");
        app.state(|s| s.s.piano.update(|p| p.sel.clear()));

        // PR-54: a drag down across two volume bars paints: the first keeps
        // the higher value it was given, the second gets the lower one.
        let (notes2, t, ppt) = app.state(|s| {
            let p = s.s.piano.get_untracked();
            let c = s.s.arrangement.with_untracked(|a| a.clip(p.clip.unwrap()).cloned()).unwrap();
            let mut n: Vec<_> = c.audible_notes().copied().collect();
            n.sort_by_key(|n| n.start);
            (n, p.scroll_ticks, p.px_per_tick)
        });
        let (a, b) = (notes2[0], notes2.iter().find(|n| n.start >= notes2[0].end() + 2 * crate::state::PPQ).copied().unwrap());
        let nx = |n: &crate::notes::Note| roll.x + 64.0 + ((n.start as f64 + n.len as f64 * 0.3 - t) * ppt) as f32;
        let (v0, v1) = (roll.y + roll.h - VOL_H, roll.y + roll.h);
        app.point(nx(&a), v0 + (v1 - v0) * 0.2);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        for i in 1..=10 {
            let f = i as f32 / 10.0;
            app.point(nx(&a) + (nx(&b) - nx(&a)) * f, v0 + (v1 - v0) * (0.2 + 0.5 * f));
        }
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        let vol = |app: &mut App, id: u32| app.state(|s| {
            let cid = s.s.piano.with_untracked(|p| p.clip.unwrap());
            s.s.arrangement.with_untracked(|ar| ar.clip(cid).and_then(|c| c.notes.iter().find(|n| n.id == id).and_then(|n| n.volume)))
        });
        let (va, vb) = (vol(&mut app, a.id), vol(&mut app, b.id));
        assert!(va.is_some() && vb.is_some() && va > vb, "{scale}: the volumes follow the pointer: {va:?} {vb:?}");
        app.send(AppEvent::Run(Action::Undo));

        // PR-50: → many times never pushes a note past the clip's end.
        for _ in 0..200 {
            app.cmd(Action::NudgeRight);
        }
        let past = app.state(|s| {
            let id = s.s.piano.with_untracked(|p| p.clip.unwrap());
            s.s.arrangement.with_untracked(|a| a.clip(id).map(|c| c.notes.iter().filter(|n| n.end() > c.len_ticks).count()))
        });
        assert_eq!(past, Some(0), "{scale}: → stops at the clip's end");
        app.send(AppEvent::Run(Action::Undo));

        // Ctrl+Alt+E: the piano roll takes all the height but one track; again, back.
        let pane = app.state(|s| s.s.piano_pane_h.get_untracked());
        let h0 = app.bounds("piano-roll").h;
        app.send(AppEvent::Run(Action::FullClipView));
        app.lay_out();
        assert_eq!(app.state(|s| s.s.piano_pane_h.get_untracked()), crate::state::PIANO_PANE_MIN, "{scale}: full size");
        let h1 = app.bounds("piano-roll").h;
        assert!(h1 >= h0 + pane - crate::state::PIANO_PANE_MIN - 1.0, "{scale}: the piano roll grew: {h0} -> {h1}");
        app.send(AppEvent::Run(Action::FullClipView));
        app.lay_out();
        assert_eq!(app.state(|s| s.s.piano_pane_h.get_untracked()), pane, "{scale}: and back");
    }
}

/// BA2: time stops at the clip's start and a little after its end, both
/// ways at once; the ruler zooms (drag up / down), scrolls (sideways),
/// places the playhead (click) and fits (double-click), as the arrangement's.
#[test]
fn time_in_its_own_process() {
    if !is_child() {
        return;
    }
    use crate::shortcuts::Action;
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(1440.0, 920.0, scale);
        let roll = app.bounds("piano-roll");
        let grid_w = roll.w - 64.0;
        app.point(roll.x + roll.w * 0.5, roll.y + roll.h * 0.4);
        let (_, len) = app.rows_and_len();
        // At the opening zoom the clip fits: nothing to scroll, so no
        // scroll bar (not a bar with a few px of travel).
        app.mods(Modifiers::SHIFT);
        app.window(WindowEvent::MouseScroll(0.0, -5.0));
        let (_, t, ppt) = app.view();
        assert!(len as f64 <= grid_w as f64 / ppt, "{scale}: the opening clip fits ({len} ticks)");
        assert_eq!(t, 0.0, "{scale}: a clip that fits doesn't scroll");
        app.mods(Modifiers::empty());
        for _ in 0..3 {
            app.cmd(Action::ZoomIn);
        }

        // Shift + wheel far right: stops with the clip's end at 3/4 width.
        app.mods(Modifiers::SHIFT);
        app.window(WindowEvent::MouseScroll(0.0, -1000.0));
        let (_, t, ppt) = app.view();
        let end_x = (len as f64 - t) * ppt;
        assert!((end_x - grid_w as f64 * 0.75).abs() < 1.0, "{scale}: the end stops at 3/4 width: {end_x} of {grid_w}");
        // One notch back moves at once.
        app.window(WindowEvent::MouseScroll(0.0, 1.0));
        assert!((app.view().1 - (t - 60.0 / ppt)).abs() < 1e-6, "{scale}: no dead notches at the right");
        app.window(WindowEvent::MouseScroll(0.0, 1000.0));
        assert_eq!(app.view().1, 0.0, "{scale}: stops at the clip's start");
        app.mods(Modifiers::empty());

        // Ctrl + wheel out, many notches: stops with the whole clip in view.
        app.mods(Modifiers::CTRL);
        app.window(WindowEvent::MouseScroll(0.0, -100.0));
        let (_, _, ppt_min) = app.view();
        let fit = (grid_w as f64 / (len as f64 * 1.08)).min(256.0 / crate::state::TICKS_PER_BAR as f64);
        assert!((ppt_min - fit).abs() < 1e-9, "{scale}: widest zoom: the clip fits (or the opening zoom): {ppt_min} vs {fit}");
        app.mods(Modifiers::SHIFT);
        app.window(WindowEvent::MouseScroll(0.0, -5.0));
        assert_eq!(app.view().1, 0.0, "{scale}: at the widest zoom nothing scrolls (no bar)");
        app.mods(Modifiers::empty());
        app.cmd(Action::ZoomIn);
        app.cmd(Action::ZoomIn);

        // The ruler: drag down 100 px zooms in around the grabbed beat.
        // The ruler's zoom part, above its 12 px scrub band (MS10; was its middle, y 10).
        let ry = roll.y + (RULER_H - crate::theme::tokens::RULER_SCRUB_H) * 0.5;
        let gx = roll.x + 64.0;
        let px = gx + 300.0;
        let (_, t0, ppt0) = app.view();
        let grabbed = t0 + 300.0 / ppt0;
        let playhead0 = app.state(|s| s.s.transport.with_untracked(|t| t.playhead_ticks));
        app.point(px, ry);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.point(px, ry + 100.0);
        let (_, t1, ppt1) = app.view();
        assert!((ppt1 / ppt0 - (100.0 * 0.012f64).exp()).abs() < 1e-6, "{scale}: drag down zooms in: {ppt0} -> {ppt1}");
        assert!((t1 + 300.0 / ppt1 - grabbed).abs() < 1.0, "{scale}: the grabbed beat stays under the pointer");
        // Sideways: the grabbed beat follows the pointer.
        app.point(px - 100.0, ry + 100.0);
        let (_, t2, ppt2) = app.view();
        assert!((t2 + 200.0 / ppt2 - grabbed).abs() < 1.0, "{scale}: sideways scrolls with the pointer");
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        let playhead1 = app.state(|s| s.s.transport.with_untracked(|t| t.playhead_ticks));
        assert_eq!(playhead1, playhead0, "{scale}: a drag doesn't move the playhead");

        // A click places the playhead.
        app.point(gx + 100.0, ry);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        let playhead2 = app.state(|s| s.s.transport.with_untracked(|t| t.playhead_ticks));
        assert_ne!(playhead2, playhead0, "{scale}: a click places the playhead");
        // PR-47: copy the selected notes, click the ruler, paste: they land
        // at the click (not after the selection).
        let first = app.state(|s| {
            let id = s.s.piano.with_untracked(|p| p.clip.unwrap());
            s.s.arrangement.with_untracked(|a| a.clip(id).and_then(|c| c.audible_notes().min_by_key(|n| n.start).map(|n| n.id)))
        });
        app.state(|s| s.s.piano.update(|p| p.sel = vec![first.unwrap()]));
        app.cmd(Action::Copy);
        let at = app.state(|s| s.s.transport.with_untracked(|t| t.playhead_ticks)) as u32;
        let before = app.state(|s| s.s.piano.with_untracked(|p| p.paste_at));
        assert!(before.is_some(), "{scale}: the ruler click set the paste point");
        app.cmd(Action::Paste);
        let pasted = app.state(|s| {
            let p = s.s.piano.get_untracked();
            s.s.arrangement.with_untracked(|a| a.clip(p.clip.unwrap()).map(|c| (c.start_ticks, c.notes.iter().filter(|n| p.sel.contains(&n.id)).map(|n| n.start).min())))
        });
        let (cs, start) = pasted.unwrap();
        assert_eq!(start, Some(at - cs), "{scale}: pasted at the ruler click");
        app.send(AppEvent::Run(Action::Undo));
        app.state(|s| s.s.piano.update(|p| p.sel.clear()));

        // A double-click fits the clip (nothing selected): a second press at
        // the same place in time (the toolkit makes it the double-click).
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        let (_, t3, ppt3) = app.view();
        let exact = grid_w as f64 / (len as f64 * 1.08);
        assert!((ppt3 - exact).abs() < 1e-6 && t3 == 0.0, "{scale}: double-click fits the clip: {ppt3} vs {exact}, {t3}");
        // X goes back.
        app.cmd(Action::ZoomBack);
        assert_eq!(app.view().2, ppt2, "{scale}: X goes back");

        // The horizontal scroll bar (PR-09), zoomed in: a press near the
        // track's right end and a drag past it: the clip's end room; a press
        // at its left end: back to the start. The rows stay.
        for _ in 0..3 {
            app.cmd(Action::ZoomIn);
        }
        let bar_y = roll.y + roll.h - VOL_H - VOL_GAP - 6.0;
        let (rows0, ..) = app.view();
        app.point(roll.x + roll.w - 20.0, bar_y);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.point(roll.x + roll.w + 200.0, bar_y);
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        let (rows1, t5, ppt5) = app.view();
        let want = len as f64 - 0.75 * grid_w as f64 / ppt5;
        assert!((t5 - want).abs() < 1e-6, "{scale}: the bar drags to the end room: {t5} vs {want}");
        assert_eq!(rows1, rows0, "{scale}: the bar keeps the rows");
        app.point(roll.x + 64.0 + 6.0, bar_y);
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        assert!(app.view().1 < want * 0.25, "{scale}: a press at the left end jumps back: {}", app.view().1);

        // Ctrl / Cmd + Page Down: about a screen later.
        let (_, t4, ppt4) = app.view();
        app.cmd(Action::PageTimeRight);
        let moved = (app.view().1 - t4) * ppt4;
        assert!(moved > 0.0 && moved <= grid_w as f64 * 0.9 + 0.5, "{scale}: a screen later: {moved}");
    }
}
