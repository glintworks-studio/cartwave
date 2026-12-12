//! MT5 (batch 5 spec §2.4): the display's METER cell, driven through the
//! whole app laid out without a window, with real pointer events (press,
//! move, release; the wheel). It reads the signature in force at the
//! playhead; a drag on its left number changes the beats in a bar, the wheel
//! on its right number the beat's note; each is one undo step, and an edit
//! changes the signature in force, never adds a change.

use std::sync::Once;

use ui::state::meter::Change;
use ui::state::{Arrangement, Sig, TimeSel};
use ui::views::topbar::{DisplayText, DisplayWell, CELL_W};
use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;

const W: f32 = 1440.0;
const H: f32 = 920.0;

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
}

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

impl App {
    fn new(song: impl FnOnce(&mut Arrangement)) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-mt5-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::env::set_var("CARTWAVE_DATA_DIR", &dir);
        });
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(W as u32, H as u32), 1.0);
        cx.set_window_size(Entity::root(), W, H);
        let mut app = App { cx, ev: EventManager::new(), s };
        app.s.arrangement.update(|a| {
            *a = Arrangement::empty();
            song(a);
        });
        app.send(AppEvent::Commit);
        app.send(AppEvent::Tick);
        app
    }

    fn frame(&mut self) {
        for _ in 0..3 {
            self.ev.flush_events(self.cx.context(), |_| {});
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.context().with_current(Entity::root(), |cx| cx.emit(e));
        self.frame();
    }

    fn window(&mut self, e: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), e);
        self.frame();
    }

    /// The METER cell's left or right number (window px).
    fn meter_point(&mut self, right: bool) -> (f32, f32) {
        let cx = self.cx.context();
        let e = EventContext::new(cx).resolve_entity_identifier("display").expect("the display");
        let b = self.cx.cache().get_bounds(e);
        let l = DisplayWell::cell_lefts()[6];
        let x = b.x + l + CELL_W[6] * if right { 0.75 } else { 0.25 };
        (x, b.y + b.h * 0.5)
    }

    fn drag(&mut self, (x, y): (f32, f32), dy: f32) {
        self.window(WindowEvent::MouseMove(x, y));
        self.window(WindowEvent::MouseDown(MouseButton::Left));
        for k in 1..=4 {
            self.window(WindowEvent::MouseMove(x, y + dy * k as f32 / 4.0));
        }
        self.window(WindowEvent::MouseUp(MouseButton::Left));
        self.send(AppEvent::Tick);
    }

    fn wheel(&mut self, (x, y): (f32, f32), lines: f32) {
        self.window(WindowEvent::MouseMove(x, y));
        self.window(WindowEvent::MouseScroll(0.0, lines));
        self.send(AppEvent::Tick);
    }

    fn shown(&self) -> String {
        DisplayText::of(&self.s).meter
    }

    fn changes(&self) -> Vec<(u32, Sig)> {
        self.s.arrangement.with_untracked(|a| a.meter.changes().iter().map(|c| (c.tick, c.sig)).collect())
    }

    fn song_sig(&self) -> Sig {
        self.s.arrangement.with_untracked(|a| a.meter.song())
    }

    fn playhead(&mut self, tick: f64) {
        self.send(AppEvent::SetPlayhead(tick));
        self.send(AppEvent::Tick);
    }
}

#[test]
fn the_cell_shows_the_signature_at_the_playhead() {
    let mut app = App::new(|a| a.meter.insert(Change { tick: 4 * 3840, sig: sig(3, 4) }));
    assert_eq!(app.shown(), "4/4");
    let bar5 = app.s.arrangement.with_untracked(|a| a.meter.bar_start(5));
    app.playhead(bar5 as f64 + 10.0);
    assert_eq!(app.shown(), "3/4");
    app.playhead(bar5 as f64 - 1.0);
    assert_eq!(app.shown(), "4/4");
}

#[test]
fn a_drag_on_the_left_number_is_one_undo_step() {
    let mut app = App::new(|_| {});
    let p = app.meter_point(false);
    // 16 px up, in four moves: two steps, one undo step.
    app.drag(p, -16.0);
    assert_eq!(app.song_sig(), sig(6, 4));
    assert_eq!(app.shown(), "6/4");
    assert!(app.changes().is_empty(), "an edit never adds a change");
    app.send(AppEvent::Undo);
    assert_eq!(app.song_sig(), sig(4, 4), "one undo step undoes the whole drag");
    app.send(AppEvent::Redo);
    assert_eq!(app.song_sig(), sig(6, 4));
}

#[test]
fn the_wheel_on_the_right_number_changes_the_beat_note() {
    let mut app = App::new(|_| {});
    let p = app.meter_point(true);
    app.wheel(p, 1.0);
    let once = app.song_sig();
    assert_eq!(once.num(), 4, "the right number leaves the beats alone");
    assert!(once == sig(4, 8) || once == sig(4, 2), "one note value: {once:?}");
    app.wheel(p, -1.0);
    assert_eq!(app.song_sig(), sig(4, 4));
    app.send(AppEvent::Undo);
    assert_eq!(app.song_sig(), once, "each wheel step is its own undo step");
    app.send(AppEvent::Undo);
    assert_eq!(app.song_sig(), sig(4, 4));
}

#[test]
fn an_edit_changes_the_change_in_force_not_the_song() {
    let mut app = App::new(|a| a.meter.insert(Change { tick: 4 * 3840, sig: sig(3, 4) }));
    let bar6 = app.s.arrangement.with_untracked(|a| a.meter.bar_start(6));
    app.playhead(bar6 as f64);
    let p = app.meter_point(false);
    app.drag(p, 8.0);
    assert_eq!(app.changes(), vec![(4 * 3840, sig(2, 4))], "the change at bar 5 is now 2/4");
    assert_eq!(app.song_sig(), sig(4, 4), "the song's own signature is unchanged");
    assert_eq!(app.shown(), "2/4");
    app.send(AppEvent::Undo);
    assert_eq!(app.changes(), vec![(4 * 3840, sig(3, 4))]);
}

#[test]
fn a_click_opens_the_field_and_a_typed_meter_is_one_undo_step() {
    let mut app = App::new(|a| a.meter.insert(Change { tick: 4 * 3840, sig: sig(3, 4) }));
    let bar6 = app.s.arrangement.with_untracked(|a| a.meter.bar_start(6));
    app.playhead(bar6 as f64);
    let p = app.meter_point(false);
    app.drag(p, 2.0);
    let spec = app.s.rename.get_untracked().expect("a click opens the METER's field");
    assert_eq!(spec.target, ui::edit::RenameTarget::Meter);
    assert_eq!(spec.text, "3/4", "it starts with the signature at the playhead");
    assert_eq!(app.changes(), vec![(4 * 3840, sig(3, 4))], "a click changes nothing");
    app.send(AppEvent::RenameText("7 8".into()));
    app.send(AppEvent::RenameCommit(false));
    assert_eq!(app.changes(), vec![(4 * 3840, sig(7, 8))], "the change in force is now 7/8");
    assert_eq!(app.song_sig(), sig(4, 4));
    assert_eq!(app.shown(), "7/8");
    app.send(AppEvent::Undo);
    assert_eq!(app.changes(), vec![(4 * 3840, sig(3, 4))], "one undo step");
}

#[test]
fn a_meter_out_of_range_is_refused_in_words() {
    let mut app = App::new(|_| {});
    let p = app.meter_point(true);
    app.drag(p, 0.0);
    assert!(app.s.rename.get_untracked().is_some());
    app.send(AppEvent::RenameText("5/3".into()));
    app.send(AppEvent::RenameCommit(false));
    assert_eq!(app.song_sig(), sig(4, 4));
    let status = app.s.status.get_untracked();
    assert!(status.contains("isn't a time signature"), "{status:?}");
}

/// d-2026-12-10-55: START and LENGTH fit their widest value, "99.4.4" (the
/// cell sizes are checked against it in `topbar_meter_cell_tests`; the
/// stills are `mt5_topbar_shots`'s `-99-4-4`).
#[test]
fn start_and_length_can_both_read_99_4_4() {
    let (start, len) = (98 * 9600 + 3 * 1920 + 3 * 240, 99 * 9600 + 4 * 1920 + 4 * 240);
    let mut app = App::new(|a| a.meter.set_song(sig(5, 2)));
    app.s.time_sel.set(Some(TimeSel { start, end: start + len, lane0: 0, lane1: 0 }));
    app.send(AppEvent::Tick);
    let t = DisplayText::of(&app.s);
    assert_eq!((t.start.as_str(), t.length.as_str()), ("99.4.4", "99.4.4"));
}
