//! The arrangement's view on the real interface (BA13): the whole app built
//! with no window, sent the wheel and the view keys, and read back. Each test
//! runs in a process of its own, as `piano_scroll_tests` (the model reads its
//! folders from the environment).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::shortcuts::Action;
use crate::state::{self, TICKS_PER_BAR};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_ARR_VIEW_CHILD";

fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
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
fn the_wheel_scrolls_over_the_ruler_overview_and_main_and_pauses_follow() {
    in_child("arr_view_tests::wheel_in_its_own_process");
}

#[test]
fn fit_shows_the_whole_song_and_h_fits_the_tracks() {
    in_child("arr_view_tests::fit_in_its_own_process");
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    /// The app (the demo song) in a `w` x `h` logical px window.
    fn open(w: f32, h: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), w, h);
        app.lay_out();
        // The model reads the window's size on its tick.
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

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    fn view(&mut self) -> state::Viewport {
        self.state(|s| s.s.arrangement.with_untracked(|a| a.view))
    }

    /// The bounds of the first view of type `V` (logical px).
    fn bounds_of<V: View>(&mut self) -> BoundingBox {
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<V>(*e).is_some()).expect("the view is built");
        self.cx.cache().get_bounds(e)
    }

    /// The centre of the first view of type `V` (logical px).
    fn centre<V: View>(&mut self) -> (f32, f32) {
        let b = self.bounds_of::<V>();
        assert!(b.w > 0.0 && b.h > 0.0, "laid out: {b:?}");
        (b.x + b.w * 0.5, b.y + b.h * 0.5)
    }

    fn wheel_at(&mut self, (x, y): (f32, f32), sy: f32) {
        self.window(WindowEvent::MouseMove(x, y));
        self.window(WindowEvent::MouseScroll(0.0, sy));
    }

    fn paused(&mut self) -> bool {
        self.state(|s| s.s.follow_paused.get_untracked())
    }
}

#[test]
fn compact_rows_keep_the_number_pan_and_volume_as_controls() {
    in_child("arr_view_tests::compact_controls_in_its_own_process");
}

#[test]
fn wheel_in_its_own_process() {
    if !is_child() {
        return;
    }
    use crate::views::{main_track::MainLane, overview::Overview, ruler::Ruler};
    let mut app = App::open(1440.0, 920.0);
    // Zoomed in, so there is time to scroll to.
    app.state(|s| s.s.arrangement.update(|a| a.view = state::Viewport { px_per_tick: 160.0 / TICKS_PER_BAR as f64, scroll_ticks: 0.0 }));
    let places = [("ruler", app.centre::<Ruler>()), ("overview", app.centre::<Overview>()), ("main", app.centre::<MainLane>())];
    for (name, at) in places {
        assert!(!app.paused(), "{name}: Follow isn't paused before");
        let t0 = app.view().scroll_ticks;
        // A notch down scrolls later, as over the lanes.
        app.wheel_at(at, -2.0);
        assert!(app.view().scroll_ticks > t0, "{name}: the wheel scrolled in time");
        assert!(app.paused(), "{name}: a hand scroll pauses Follow");
        // Switching Follow (off and on) ends the pause.
        app.send(AppEvent::TogglePianoFollow);
        app.send(AppEvent::TogglePianoFollow);
    }
    // Ctrl + wheel up over the ruler zooms in, as over the lanes.
    let z0 = app.view().px_per_bar();
    *app.cx.modifiers() = Modifiers::CTRL;
    app.wheel_at(places[0].1, 2.0);
    *app.cx.modifiers() = Modifiers::empty();
    assert!(app.view().px_per_bar() > z0, "Ctrl + wheel over the ruler zooms in");
}

#[test]
fn fit_in_its_own_process() {
    if !is_child() {
        return;
    }
    // A narrow window: the song (the demo, 32 bars) has to zoom out past
    // the old floor of 24 px a bar to fit (AR-20, AR-23: bars 3.7 .. 30.3).
    let mut app = App::open(1000.0, 920.0);
    let (end, w) = app.state(|s| (s.song_fit_end(), s.s.arrangement.with_untracked(|a| a.view_w)));
    assert!(end >= 16 * TICKS_PER_BAR && w < end as f32 / TICKS_PER_BAR as f32 * 24.0, "the song doesn't fit at 24 px a bar: {end} ticks, {w} px");
    for a in [Action::ZoomToFit, Action::FitSong] {
        app.state(|s| s.s.arrangement.update(|a| a.view = state::Viewport { px_per_tick: 160.0 / TICKS_PER_BAR as f64, scroll_ticks: 3.0 * TICKS_PER_BAR as f64 }));
        app.send(AppEvent::Run(a));
        let v = app.view();
        assert_eq!(v.scroll_ticks, 0.0, "{a:?}: from the song's start");
        assert!(v.x_to_tick(w as f64) >= end as f64, "{a:?}: to its end ({} of {end})", v.x_to_tick(w as f64));
    }

    // H is the arrangement's key for it (the piano roll's H fits its notes).
    use crate::shortcuts::{lookup, Ctx};
    assert_eq!(lookup(Code::KeyH, &Modifiers::empty(), Ctx::Arrangement), Some(Action::FitTracks));
    assert_eq!(lookup(Code::KeyH, &Modifiers::empty(), Ctx::PianoRoll), Some(Action::FitHeight));

    // H: the eight tracks share the height (taller than the smallest row);
    // H again, the heights before.
    let heights = |app: &mut App| app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.height).collect::<Vec<f32>>()));
    let before = heights(&mut app);
    app.state(|s| s.s.arrangement.update(|a| a.lanes[1].height = 120.0));
    let tall = heights(&mut app);
    app.send(AppEvent::Run(Action::FitTracks));
    let fit = heights(&mut app);
    assert!(fit.iter().all(|h| *h == fit[0]) && fit[0] > state::ROW_H_MIN, "every track the same height: {fit:?} (before {before:?})");
    let (sum, space) = app.state(|s| (s.s.arrangement.with_untracked(|a| a.lanes_height()), s.lane_viewport_h()));
    assert!(sum <= space && sum > space - fit.len() as f32 * (state::ROW_H_STEP + state::ROW_HAIRLINE), "they fill the height: {sum} of {space}");
    assert_eq!(app.state(|s| s.s.lane_scroll_max.get_untracked()), 0.0, "nothing to scroll");
    app.send(AppEvent::Run(Action::FitTracks));
    assert_eq!(heights(&mut app), tall, "H again: back");
}

#[test]
fn h_fits_many_tracks_as_compact_rows_and_follow_shows_its_pause() {
    in_child("arr_view_tests::compact_in_its_own_process");
}

#[test]
fn compact_in_its_own_process() {
    if !is_child() {
        return;
    }
    // BA16 / AR-24: more tracks than fit at 72 px; H shrinks them under the
    // old 72 px floor until every one fits, as Live's Optimize Arrangement
    // Height does, and a new track still comes at 72 px.
    let mut app = App::open(1000.0, 1200.0);
    // The Studio side: no banner (SN4 job 2), so the lanes keep the whole
    // height this test measures H against.
    app.send(AppEvent::SetSide(crate::parts::Side::Studio));
    for _ in 0..12 {
        app.send(AppEvent::Run(Action::InsertTrack));
    }
    let n = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.len()));
    assert!(n >= 20, "{n} tracks");
    let last = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.last().map(|l| l.height)));
    assert_eq!(last, Some(state::ROW_H_DEFAULT), "a new track is 72 px");
    app.lay_out();
    app.send(AppEvent::Tick);
    assert!(app.state(|s| s.s.lane_scroll_max.get_untracked()) > 0.0, "setup: the tracks overflow");
    app.send(AppEvent::Run(Action::FitTracks));
    let h = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].height));
    assert!((state::ROW_H_MIN..state::ROW_H_DEFAULT).contains(&h) && h % state::ROW_H_STEP == 0.0, "compact: {h}");
    let (sum, space) = app.state(|s| (s.s.arrangement.with_untracked(|a| a.lanes_height()), s.lane_viewport_h()));
    assert_eq!(app.state(|s| s.s.lane_scroll_max.get_untracked()), 0.0, "every track fits: {n} x {h}: {sum} of {space}");

    // Follow paused by a hand scroll: the switch takes it back up rather
    // than turning it off (Live's greyed Follow switch).
    app.state(|s| s.s.piano.update(|p| p.follow = true));
    app.state(|s| s.s.follow_paused.set(true));
    assert!(crate::follow_help(true, true).starts_with("Follow is paused"), "the hover line says so");
    app.send(AppEvent::TogglePianoFollow);
    assert!(!app.paused() && app.state(|s| s.s.piano.with_untracked(|p| p.follow)), "un-paused, still on");
    app.send(AppEvent::TogglePianoFollow);
    assert!(!app.state(|s| s.s.piano.with_untracked(|p| p.follow)), "not paused: the switch turns it off");
}

#[test]
fn compact_controls_in_its_own_process() {
    use crate::views::chrome::{BoxKind, ValueBox};
    if !is_child() {
        return;
    }
    // BA17: the owner's call on BA16's name strip: a compact row keeps the
    // number, pan and volume, the pan and volume as value boxes that take
    // the full row's gestures.
    let mut app = App::open(1000.0, 1200.0);
    let boxes = |app: &mut App, kind: BoxKind, lane: usize| {
        let c = app.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<ValueBox>(*e).is_some_and(|v| v.what() == (kind, lane))).expect("built");
        app.cx.cache().get_bounds(e)
    };
    let at = |app: &mut App, lane: usize| app.state(|s| s.s.arrangement.with_untracked(|a| (a.lanes[lane].pan, a.lanes[lane].vol_db, a.lanes[lane].height)));
    let mid = |b: BoundingBox| (b.x + b.w * 0.5, b.y + b.h * 0.5);
    for _ in 0..12 {
        app.send(AppEvent::Run(Action::InsertTrack));
    }
    app.lay_out();
    app.send(AppEvent::Tick);
    app.send(AppEvent::Run(Action::FitTracks));
    app.lay_out();
    // A studio track (a console track's values can't be typed, §5.3).
    let lane = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.iter().position(|l| !l.locked()))).expect("a studio track");
    let (pan0, db0, h) = at(&mut app, lane);
    assert!(h < state::ROW_H_DEFAULT, "compact: {h}");
    assert_eq!((pan0, db0), (0, 0.0), "a new track");

    // The boxes sit on the row's line, their own size.
    let (pb, vb) = (boxes(&mut app, BoxKind::Pan, lane), boxes(&mut app, BoxKind::Volume, lane));
    assert_eq!((pb.w, pb.h, vb.w, vb.h), (28.0, 16.0, 40.0, 16.0), "{pb:?} {vb:?}");
    assert_eq!(vb.x - (pb.x + pb.w), 4.0);
    assert_eq!(pb.y, vb.y);

    // The hover line says what the box is, in plain words.
    app.window(WindowEvent::MouseMove(mid(pb).0, mid(pb).1));
    assert_eq!(app.state(|s| s.s.hover_help.get_untracked()), crate::help_words::pan_box());

    // A press alone changes nothing; a drag right pans right, 1 step a px;
    // one undo step takes it back.
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    assert_eq!(at(&mut app, lane).0, 0, "a click doesn't move it");
    app.window(WindowEvent::MouseMove(mid(pb).0 + 1.0, mid(pb).1));
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseMove(mid(pb).0 + 11.0, mid(pb).1 + 3.0));
    app.window(WindowEvent::MouseMove(mid(pb).0 + 13.0, mid(pb).1 - 3.0));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    assert_eq!(at(&mut app, lane).0, 12, "sideways only");
    assert!(app.state(|s| s.s.status.get_untracked()).contains("pan: 12R"), "the status bar says the value");
    app.send(AppEvent::Undo);
    assert_eq!(at(&mut app, lane).0, 0, "one undo step");

    // The volume: up is louder (0.5 dB a px); the wheel steps 1 dB.
    app.window(WindowEvent::MouseMove(mid(vb).0, mid(vb).1));
    assert_eq!(app.state(|s| s.s.hover_help.get_untracked()), crate::help_words::volume_box());
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseMove(mid(vb).0 + 30.0, mid(vb).1 + 10.0));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    let db = at(&mut app, lane).1;
    assert!((db - -5.0).abs() < 0.01, "10 px down: {db}");
    app.wheel_at(mid(vb), 1.0);
    let db = at(&mut app, lane).1;
    assert!((db - -4.0).abs() < 0.01, "a notch up: {db}");

    // Where the full row's fader stood, the compact row has no fader.
    // (A taller compact row: 56 px, line 2 under the line.)
    app.send(AppEvent::SetLaneHeight(lane, 56.0));
    app.lay_out();
    let vb = boxes(&mut app, BoxKind::Volume, lane);
    let (x, y) = (vb.x + 20.0, vb.y + vb.h + 16.0);
    {
        app.window(WindowEvent::MouseMove(x, y));
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        assert!((at(&mut app, lane).1 - -4.0).abs() < 0.01, "no hidden fader took the press");
    }

    // A double-click types the value, over its box.
    let rb = {
        let c = app.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<crate::views::chrome::TrackRow>(*e).is_some_and(|r| r.lane() == lane)).expect("a row");
        app.cx.cache().get_bounds(e)
    };
    crate::views::browser::register_lane_row(lane, rb);
    app.window(WindowEvent::MouseMove(mid(vb).0, mid(vb).1));
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    app.flush();
    let spec = app.state(|s| s.s.rename.get_untracked()).expect("the value field opened");
    assert_eq!(spec.target, crate::edit::RenameTarget::Volume(lane));
    assert!(spec.y <= vb.y + 2.0 && spec.y + 20.0 >= vb.y + vb.h - 2.0, "over the box: {} vs {vb:?}", spec.y);
    assert!((-4.0..=-3.9).contains(&at(&mut app, lane).1), "a double-click doesn't move it");
}

#[test]
fn a_double_click_types_a_value_and_delete_resets_it() {
    in_child("arr_view_tests::values_in_its_own_process");
}

#[test]
fn values_in_its_own_process() {
    use crate::views::chrome::{db_value_rect, pan_value_rect, PanSlider, TrackRow, VolumeFader};
    if !is_child() {
        return;
    }
    // BA18 (Run 14 §1.1): the help says a double-click on a value types it.
    // The demo song's tracks are console tracks, where the field didn't
    // open (a status line instead). Reset is Delete on the pressed value,
    // as Live's "Return to Default" (manual 42.6).
    let mut app = App::open(1400.0, 1000.0);
    let lane = 0;
    assert!(app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[lane].locked())), "a console track");
    let at = |app: &mut App| app.state(|s| s.s.arrangement.with_untracked(|a| (a.lanes[lane].pan, a.lanes[lane].vol_db, a.lanes.len())));
    let rb = {
        let c = app.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<TrackRow>(*e).is_some_and(|r| r.lane() == lane)).expect("a row");
        app.cx.cache().get_bounds(e)
    };
    crate::views::browser::register_lane_row(lane, rb);
    let l = app.state(|s| s.s.header.get_untracked());
    let mid = |r: (f32, f32, f32, f32)| (rb.x + r.0 + r.2 * 0.5, rb.y + r.1 + r.3 * 0.5);
    let dbl = |app: &mut App, (x, y): (f32, f32)| {
        // Clear of the last click (a third click in time is a triple click).
        std::thread::sleep(std::time::Duration::from_millis(600));
        app.window(WindowEvent::MouseMove(x, y));
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        app.flush();
    };
    let press = |app: &mut App, (x, y): (f32, f32)| {
        std::thread::sleep(std::time::Duration::from_millis(600));
        app.window(WindowEvent::MouseMove(x, y));
        app.window(WindowEvent::MouseDown(MouseButton::Left));
        app.window(WindowEvent::MouseUp(MouseButton::Left));
        app.flush();
    };
    let key = |app: &mut App, code: Code, k: Key| {
        app.window(WindowEvent::KeyDown(code, Some(k.clone())));
        app.window(WindowEvent::KeyUp(code, Some(k)));
        app.flush();
    };

    // The volume: a double-click on the number opens the field; Enter sets.
    dbl(&mut app, mid(db_value_rect(&l, rb.h)));
    let spec = app.state(|s| s.s.rename.get_untracked()).expect("the volume field opened on a console track");
    assert_eq!(spec.target, crate::edit::RenameTarget::Volume(lane));
    assert_eq!(at(&mut app).1, 0.0, "a double-click doesn't change it");
    app.send(AppEvent::RenameText("2".into()));
    app.send(AppEvent::RenameCommit(false));
    assert_eq!(at(&mut app).1, 2.0, "typed");
    // Esc cancels.
    dbl(&mut app, mid(db_value_rect(&l, rb.h)));
    assert!(app.state(|s| s.s.rename.get_untracked()).is_some());
    app.send(AppEvent::RenameText("-9".into()));
    app.send(AppEvent::RenameCancel);
    assert_eq!(at(&mut app).1, 2.0, "Esc keeps it");

    // The pan, the same.
    dbl(&mut app, mid(pan_value_rect(&l)));
    let spec = app.state(|s| s.s.rename.get_untracked()).expect("the pan field opened on a console track");
    assert_eq!(spec.target, crate::edit::RenameTarget::Pan(lane));
    app.send(AppEvent::RenameText("12L".into()));
    app.send(AppEvent::RenameCommit(false));
    assert_eq!(at(&mut app).0, -12, "typed");

    // Delete on a pressed value resets it (one undo step); the track stays.
    let n = at(&mut app).2;
    press(&mut app, mid(db_value_rect(&l, rb.h)));
    key(&mut app, Code::Delete, Key::Delete);
    assert_eq!((at(&mut app).1, at(&mut app).2), (0.0, n), "Delete on the number: 0 dB, no track deleted");
    app.send(AppEvent::Undo);
    assert_eq!(at(&mut app).1, 2.0, "one undo step");
    press(&mut app, mid(pan_value_rect(&l)));
    key(&mut app, Code::Backspace, Key::Backspace);
    assert_eq!((at(&mut app).0, at(&mut app).2), (0, n), "Backspace on the pan's number: C");
    // The fader and the pan slider themselves.
    app.send(AppEvent::SetLanePan(lane, 20));
    // The row's own fader and pan (not Main's): the views inside the row.
    fn inside<V: View>(app: &mut App, rb: BoundingBox) -> (f32, f32) {
        let c = app.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let views: Vec<Entity> = all.into_iter().filter(|e| ecx.get_view_with::<V>(*e).is_some()).collect();
        let b = views.into_iter().map(|e| app.cx.cache().get_bounds(e)).find(|b| b.w > 0.0 && b.y >= rb.y && b.y + b.h <= rb.y + rb.h);
        let b = b.expect("in the row");
        (b.x + b.w * 0.5, b.y + b.h * 0.5)
    }
    let pan = inside::<PanSlider>(&mut app, rb);
    app.window(WindowEvent::MouseMove(pan.0, pan.1));
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    assert_ne!(at(&mut app).0, 20, "the press set it");
    key(&mut app, Code::Delete, Key::Delete);
    assert_eq!(at(&mut app).0, 0, "Delete on the pan slider: C");
    let f = inside::<VolumeFader>(&mut app, rb);
    press(&mut app, f);
    assert_ne!(at(&mut app).1, 0.0, "the press set it");
    key(&mut app, Code::Delete, Key::Delete);
    assert_eq!((at(&mut app).1, at(&mut app).2), (0.0, n), "Delete on the fader: 0 dB");

    // Elsewhere on the row, Delete still deletes the track (R86).
    let name = (rb.x + l.name_x() + 8.0, rb.y + 16.0);
    press(&mut app, name);
    key(&mut app, Code::Delete, Key::Delete);
    assert_eq!(at(&mut app).2, n - 1, "Delete on the selected track deletes it");
}

#[test]
fn the_status_line_names_what_paused_follow_and_what_w_did_and_the_empty_clip_panel_asks_for_a_clip() {
    in_child("arr_view_tests::ba19_in_its_own_process");
}

#[test]
fn ba19_in_its_own_process() {
    use crate::views::ruler::Ruler;
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 920.0);
    let status = |app: &mut App| app.state(|s| s.s.status.get_untracked());
    // The model's tick runs at most every 50 ms when no frame was presented.
    let tick = |app: &mut App| {
        std::thread::sleep(std::time::Duration::from_millis(60));
        app.send(AppEvent::Tick);
    };

    // BA19 item 5: a hand zoom (Ctrl+wheel) pauses Follow and says "zoomed",
    // not "scrolled" ...
    app.state(|s| s.s.piano.update(|p| p.follow = true));
    let at = app.centre::<Ruler>();
    app.cx.modifiers().set(Modifiers::CTRL, true);
    app.wheel_at(at, 2.0);
    app.cx.modifiers().set(Modifiers::CTRL, false);
    tick(&mut app);
    assert!(app.paused(), "a hand zoom pauses Follow");
    let st = status(&mut app);
    assert!(st.starts_with("Follow paused: you zoomed"), "{st}");
    // ... and W then says what W did (the line a person read after W was the
    // zoom's, "you scrolled").
    let end = app.state(|s| s.song_fit_end());
    app.send(AppEvent::Run(Action::FitSong));
    tick(&mut app);
    assert_eq!(status(&mut app), crate::edit::fit_song_words(&crate::state::MeterMap::default(), Some(end)));
    assert!(status(&mut app).starts_with("The whole song in view: bars 1 to "));
    app.send(AppEvent::Run(Action::FitSong));
    tick(&mut app);
    assert_eq!(status(&mut app), crate::edit::fit_song_words(&crate::state::MeterMap::default(), None), "W again: back");
    // A plain wheel after Follow came back says "scrolled".
    app.send(AppEvent::TogglePianoFollow);
    tick(&mut app);
    assert!(!app.paused());
    app.wheel_at(at, -2.0);
    tick(&mut app);
    assert!(status(&mut app).starts_with("Follow paused: you scrolled"), "{}", status(&mut app));

    // Item 6: the Clip panel with no clip says how to select one, and shows
    // no name, rename line or buttons; with a clip, all of them.
    let shown = |app: &mut App, id: &str| {
        let c = app.cx.context();
        let e = EventContext::new(c).resolve_entity_identifier(id).expect("built");
        let b = app.cx.cache().get_bounds(e);
        b.w > 0.0 && b.h > 0.0
    };
    let first = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.first().map(|c| c.id))).expect("the demo has clips");
    app.state(|s| s.s.inspector.set(true));
    app.state(|s| s.s.arrangement.update(|a| a.selection.clear()));
    app.lay_out();
    assert!(!shown(&mut app, "clip-actions") && !shown(&mut app, "clip-name"), "no buttons, no name with no clip");
    assert!(shown(&mut app, "clip-hint"));
    app.state(|s| s.s.arrangement.update(|a| a.selection = vec![first]));
    app.lay_out();
    assert!(shown(&mut app, "clip-actions") && shown(&mut app, "clip-name"), "a clip: its name and buttons");
    let buttons = {
        let c = app.cx.context();
        EventContext::new(c).resolve_entity_identifier("clip-actions").unwrap()
    };
    let b = app.cx.cache().get_bounds(buttons);
    let over = |app: &mut App| {
        app.window(WindowEvent::MouseMove(b.x + 8.0, b.y + 8.0));
        let c = app.cx.context();
        let h = EventContext::new(c).hovered();
        h == buttons || h.is_descendant_of(&c.tree, buttons)
    };
    assert!(over(&mut app), "setup: the pointer finds the buttons");
    app.state(|s| s.s.arrangement.update(|a| a.selection.clear()));
    app.lay_out();
    // (A hidden view keeps its last bounds; the pointer no longer finds it.)
    assert!(!over(&mut app), "gone again: the pointer finds no button there");
    let none = crate::clip_hint(false);
    assert!(none.contains("click a clip") && !none.contains("Rename"), "{none}");
    assert!(crate::clip_hint(true).contains("Rename"));

    // Item 8: a row's hover line ends when the pointer leaves the window
    // over it (the faithful wheel's notches leave and come back; so does a
    // person leaving by the headers' edge).
    let row = app.centre::<crate::views::chrome::TrackRow>();
    app.window(WindowEvent::MouseMove(row.0, row.1));
    assert!(!app.state(|s| s.s.hover_help.get_untracked()).is_empty(), "setup: the row explains itself");
    app.window(WindowEvent::MouseLeave);
    app.flush();
    assert_eq!(app.state(|s| s.s.hover_help.get_untracked()), "", "the line ends with the pointer gone");
}

#[test]
fn a_pressed_device_knob_takes_delete_and_the_arrows() {
    in_child("arr_view_tests::device_knob_keys_in_its_own_process");
}

/// BA21 (DV-05, DV-06): a pressed device knob takes Delete (its default) and
/// ↑/↓ (Shift: a bigger step); the selected track and its clips stay.
#[test]
fn device_knob_keys_in_its_own_process() {
    use crate::views::device::{knob_at, DeviceView};
    if !is_child() {
        return;
    }
    let mut app = App::open(1400.0, 1000.0);
    app.send(AppEvent::SelectTrack(0, crate::edit::TrackPick::Only));
    app.state(|s| s.s.inspector.set(true));
    app.lay_out();
    let db = {
        let c = app.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<DeviceView>(*e).is_some()).expect("the device view");
        app.cx.cache().get_bounds(e)
    };
    assert!(db.w > 0.0, "the device view shows: {db:?}");
    let counts = |app: &mut App| app.state(|s| s.s.arrangement.with_untracked(|a| (a.lanes.len(), a.clips.len())));
    let knob = |app: &mut App| app.state(|s| knob_at(&s.s, "VIB DEPTH")).expect("VIB DEPTH");
    let key = |app: &mut App, code: Code, k: Key, shift: bool| {
        *app.cx.modifiers() = if shift { Modifiers::SHIFT } else { Modifiers::empty() };
        app.window(WindowEvent::KeyDown(code, Some(k.clone())));
        app.window(WindowEvent::KeyUp(code, Some(k)));
        *app.cx.modifiers() = Modifiers::empty();
        app.flush();
    };
    let ((kx, ky), v0, def) = knob(&mut app);
    let (x, y) = (db.x + kx, db.y + ky);
    let n = counts(&mut app);
    app.window(WindowEvent::MouseMove(x, y));
    app.window(WindowEvent::MouseDown(MouseButton::Left));
    app.window(WindowEvent::MouseUp(MouseButton::Left));
    key(&mut app, Code::ArrowUp, Key::ArrowUp, false);
    assert_eq!(knob(&mut app).1, v0 + 1, "Up steps it");
    key(&mut app, Code::ArrowUp, Key::ArrowUp, true);
    assert_eq!(knob(&mut app).1, v0 + 11, "Shift+Up: a tenth of 0..100");
    key(&mut app, Code::ArrowDown, Key::ArrowDown, false);
    assert_eq!(knob(&mut app).1, v0 + 10, "Down steps it back");
    assert_eq!(counts(&mut app), n, "the arrows moved nothing else");
    key(&mut app, Code::Delete, Key::Delete, false);
    assert_eq!(knob(&mut app).1, def, "Delete: its default");
    assert_eq!(counts(&mut app), n, "Delete on a pressed knob deletes no track or clip");
    app.send(AppEvent::Undo);
    assert_eq!(knob(&mut app).1, v0 + 10, "the reset is one undo step");
}

/// BA23 (Run 15 §3.3): every status line about a project file names the
/// file only, never its folders: Save, Open (Open Recent), a recent file
/// that has gone.
#[test]
fn the_status_line_names_a_file_without_its_folders() {
    in_child("arr_view_tests::file_names_in_its_own_process");
}

#[test]
fn file_names_in_its_own_process() {
    if !is_child() {
        return;
    }
    let dir = std::path::PathBuf::from(std::env::var_os("CARTWAVE_DATA_DIR").unwrap()).join("Music").join("Songs");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("ba23.cartwave");
    let mut app = App::open(1440.0, 920.0);
    let status = |app: &mut App| app.state(|s| s.s.status.get_untracked());
    let folders = dir.display().to_string();

    app.send(AppEvent::SetFilePath(path.display().to_string()));
    app.send(AppEvent::SaveProject);
    let st = status(&mut app);
    assert_eq!(st, "Saved ba23.cartwave");
    // The project still knows where it lives.
    assert_eq!(app.state(|s| s.s.file_path.get_untracked()), path.display().to_string());

    app.send(AppEvent::OpenRecent(0));
    let st = status(&mut app);
    assert_eq!(st, "Opened ba23.cartwave");

    std::fs::remove_file(&path).unwrap();
    app.send(AppEvent::OpenRecent(0));
    let st = status(&mut app);
    assert!(st.starts_with("ba23.cartwave was moved or deleted") && !st.contains(&folders), "{st}");
}

/// BA23 (Run 16, owner d-2026-12-07-5): no floating tooltips. Hovering a
/// track row's name says which track it is in the status line (the full
/// name, kind and preset the row truncates) and opens no tooltip.
#[test]
fn a_track_row_helps_in_the_status_line_and_opens_no_tooltip() {
    in_child("arr_view_tests::track_row_help_in_its_own_process");
}

#[test]
fn track_row_help_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 920.0);
    app.lay_out();
    let (name, who) = app.state(|s| {
        s.s.arrangement.with_untracked(|a| {
            let l = &a.lanes[0];
            (l.name.clone(), a.instruments.lane(0).map(|i| i.label()).unwrap_or_default())
        })
    });
    let name_x = app.state(|s| s.s.header.get_untracked().name_x());
    let b = app.bounds_of::<crate::views::chrome::TrackRow>();
    let (x, y) = (b.x + name_x + 4.0, b.y + 12.0);
    app.window(WindowEvent::MouseMove(x, y));
    let help = app.state(|s| s.s.hover_help.get_untracked());
    assert!(help.starts_with(&name) && help.contains(&who) && help.contains("click to select"), "{help}");
    let c = app.cx.context();
    let all: Vec<Entity> = (&c.tree).into_iter().collect();
    let ecx = EventContext::new(c);
    assert!(all.iter().all(|e| ecx.get_view_with::<Tooltip>(*e).is_none()), "no tooltip opens");
}

/// FX1 (Run 16 basics CL-03): hovering Make Unique or Use Track Instrument
/// explains it in the status line, enabled or not. The line sat on the
/// button's wrapper (there for a disabled button, which is never hovered),
/// so an enabled button, hovered itself, said nothing.
#[test]
fn the_clip_buttons_explain_themselves_enabled_or_not() {
    in_child("arr_view_tests::clip_buttons_help_in_its_own_process");
}

#[test]
fn clip_buttons_help_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 920.0);
    let first = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.first().map(|c| c.id))).expect("the demo has clips");
    app.state(|s| s.s.inspector.set(true));
    app.state(|s| s.s.arrangement.update(|a| a.selection = vec![first]));
    app.lay_out();
    let mut enabled = vec![];
    for (id, words) in [("make-unique", "Make Unique"), ("use-track-instrument", "track's instrument")] {
        let b = {
            let c = app.cx.context();
            let e = EventContext::new(c).resolve_entity_identifier(id).expect("built");
            app.cx.cache().get_bounds(e)
        };
        // The buttons' own rule (`device_panel`): Make Unique is off for a
        // clip with an instrument of its own, Use Track Instrument for one
        // that plays its track's.
        let disabled = app.state(|s| {
            let a = s.s.arrangement.get_untracked();
            let c = a.clip(first).expect("the clip");
            match id {
                "make-unique" => c.instrument.is_some_and(|i| a.instruments.users(i, &a.clips) == 1),
                _ => c.instrument.is_none(),
            }
        });
        assert!(b.w > 0.0 && b.h > 0.0, "{id} laid out: {b:?}");
        enabled.push(!disabled);
        // From empty space onto the button's centre.
        app.window(WindowEvent::MouseMove(1.0, 1.0));
        app.window(WindowEvent::MouseMove(b.x + b.w * 0.5, b.y + b.h * 0.5));
        let help = app.state(|s| s.s.hover_help.get_untracked());
        let own = app.state(|s| {
            let a = s.s.arrangement.get_untracked();
            let c = a.clip(first).expect("the clip");
            match id {
                "make-unique" if c.instrument.is_some_and(|i| a.instruments.users(i, &a.clips) == 1) => crate::edit::WHY_NOT_UNIQUE.to_string(),
                "make-unique" => "Give the selected clip(s) their own copy".into(),
                _ if c.instrument.is_none() => crate::edit::WHY_TRACK_INST.to_string(),
                _ => "go back to the track's instrument".into(),
            }
        });
        assert!(help.contains(&own), "hovering {words} ({}): '{help}'", if disabled { "disabled" } else { "enabled" });
    }
    assert!(enabled.contains(&true) && enabled.contains(&false), "both kinds tested: {enabled:?}");
}

/// FX1 (Run 16 basics CL-07): a clip truncates a long name with "…";
/// hovering it shows the whole name in the status line (no tooltip).
#[test]
fn hovering_a_clip_shows_its_whole_name() {
    in_child("arr_view_tests::clip_name_on_hover_in_its_own_process");
}

#[test]
fn clip_name_on_hover_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 920.0);
    // The longest name a clip keeps (`user_presets::MAX_NAME`), on every clip.
    let name = "A very long clip name that goes on and on past s";
    assert_eq!(name.chars().count(), crate::user_presets::MAX_NAME);
    app.state(|s| s.s.arrangement.update(|a| a.clips.iter_mut().for_each(|c| std::sync::Arc::make_mut(c).name = name.into())));
    app.lay_out();
    let b = app.bounds_of::<crate::views::arrangement::Arrangement>();
    let mut found = None;
    'scan: for j in 0..(b.h / 12.0) as i32 {
        for i in 0..(b.w / 24.0) as i32 {
            app.window(WindowEvent::MouseMove(b.x + 4.0 + i as f32 * 24.0, b.y + 4.0 + j as f32 * 12.0));
            let help = app.state(|s| s.s.hover_help.get_untracked());
            if help.starts_with("Clip ") {
                found = Some(help);
                break 'scan;
            }
        }
    }
    let help = found.expect("some point over the lanes is over a clip and says so");
    assert!(help.contains(name), "{help}");
    // Off the clips (the lanes' bottom right corner): the clip's line ends.
    app.window(WindowEvent::MouseMove(b.x + b.w - 2.0, b.y + b.h - 2.0));
    let after = app.state(|s| s.s.hover_help.get_untracked());
    assert!(!after.starts_with("Clip "), "{after}");
}

/// The open context menus, top level first: (submenu, highlighted row's label).
fn menus(app: &mut App) -> Vec<(bool, Option<String>)> {
    use crate::views::chrome::ContextMenu;
    let c = app.cx.context();
    let all: Vec<Entity> = (&c.tree).into_iter().collect();
    let ecx = EventContext::new(c);
    let mut v: Vec<(bool, Option<String>)> = all.iter().filter_map(|e| ecx.get_view_with::<ContextMenu>(*e)).map(|m| (m.nested(), m.hot_label())).collect();
    v.sort_by_key(|m| m.0);
    v
}

fn press(app: &mut App, code: Code, k: Key, mods: Modifiers) {
    *app.cx.modifiers() = mods;
    app.window(WindowEvent::KeyDown(code, Some(k.clone())));
    app.window(WindowEvent::KeyUp(code, Some(k)));
    *app.cx.modifiers() = Modifiers::empty();
    app.flush();
    app.lay_out();
}

#[test]
fn a_context_menu_takes_the_arrows_tab_enter_and_esc() {
    in_child("arr_view_tests::menu_keys_in_its_own_process");
}

/// MN-09 (FX3): ↑/↓ move the highlight over the enabled rows (a dimmed row
/// and the separators are skipped) and wrap round; Tab is ↓ and Shift+Tab ↑;
/// Enter runs the lit row. A pointer that hasn't moved doesn't take the
/// highlight away (the toolkit re-sends its position after every relayout:
/// that was the bug). → opens a submenu, ← and Esc close only the submenu.
#[test]
fn menu_keys_in_its_own_process() {
    use crate::edit::MenuSite;
    if !is_child() {
        return;
    }
    let mut app = App::open(1400.0, 1000.0);
    let none = Modifiers::empty();
    let hot = |app: &mut App| menus(app).first().and_then(|m| m.1.clone());
    let lit = |s: &str| Some(s.to_string());
    let id = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips[0].id));
    app.state(|s| s.s.arrangement.update(|a| a.selection = vec![id]));
    // Near the arrangement's top-left, so the menu opens right and down of the point.
    let ab = app.bounds_of::<crate::views::arrangement::Arrangement>();
    let (x, y) = (ab.x + 40.0, ab.y + 40.0);
    // A right-click: the menu opens at the pointer, which rests just inside it.
    app.window(WindowEvent::MouseMove(x + 2.0, y + 2.0));
    app.send(AppEvent::ContextMenu(MenuSite::Clip(id), x, y));
    assert_eq!(app.state(|s| s.s.menu.with_untracked(|m| m.as_ref().map(|m| (m.x, m.y)))), Some((x, y)), "setup: the clip's menu, at the point");
    assert_eq!(hot(&mut app), None, "nothing lit at first");
    press(&mut app, Code::ArrowDown, Key::ArrowDown, none);
    assert_eq!(hot(&mut app), lit("Cut"), "↓ lights the first row");
    app.window(WindowEvent::MouseMove(x + 2.0, y + 2.0));
    assert_eq!(hot(&mut app), lit("Cut"), "the pointer's position re-sent (it didn't move) keeps the highlight");
    press(&mut app, Code::ArrowDown, Key::ArrowDown, none);
    assert_eq!(hot(&mut app), lit("Copy"));
    press(&mut app, Code::ArrowDown, Key::ArrowDown, none);
    assert_eq!(hot(&mut app), lit("Duplicate"), "Paste is dimmed (nothing to paste): skipped");
    press(&mut app, Code::ArrowUp, Key::ArrowUp, none);
    press(&mut app, Code::ArrowUp, Key::ArrowUp, none);
    assert_eq!(hot(&mut app), lit("Cut"));
    press(&mut app, Code::ArrowUp, Key::ArrowUp, none);
    assert_eq!(hot(&mut app), lit("Save Instrument as Preset"), "↑ from the first row wraps to the last");
    press(&mut app, Code::Tab, Key::Tab, none);
    assert_eq!(hot(&mut app), lit("Cut"), "Tab is ↓ (and wraps)");
    press(&mut app, Code::Tab, Key::Tab, Modifiers::SHIFT);
    assert_eq!(hot(&mut app), lit("Save Instrument as Preset"), "Shift+Tab is ↑");
    assert!(app.state(|s| s.s.menu_open() && !s.s.view_mixer.get_untracked()), "Tab didn't switch the view");
    let marker = |app: &mut App| app.state(|s| s.s.arrangement.with_untracked(|a| (a.insert, a.selection.clone())));
    let before = marker(&mut app);
    press(&mut app, Code::ArrowLeft, Key::ArrowLeft, none);
    press(&mut app, Code::ArrowRight, Key::ArrowRight, none);
    assert_eq!(marker(&mut app), before, "← / → stay in the menu: nothing behind it moved");
    assert_eq!(hot(&mut app), lit("Save Instrument as Preset"), "and the highlight stayed");
    press(&mut app, Code::Tab, Key::Tab, none);
    // A nudge of the pointer in the padding (the checklist's own pointer
    // does that) or off the menu keeps the keys' highlight; a pointer over
    // a row takes it, and the keys go on from there.
    app.window(WindowEvent::MouseMove(x + 3.0, y + 2.0));
    assert_eq!(hot(&mut app), lit("Cut"), "a nudge in the padding keeps the highlight");
    app.window(WindowEvent::MouseMove(x - 30.0, y - 30.0));
    assert_eq!(hot(&mut app), lit("Cut"), "and so does a pointer off the menu");
    app.window(WindowEvent::MouseMove(x + 40.0, y + 4.0 + 28.0 * 1.5));
    assert_eq!(hot(&mut app), lit("Copy"), "a pointer over a row lights it");
    press(&mut app, Code::ArrowUp, Key::ArrowUp, none);
    assert_eq!(hot(&mut app), lit("Cut"), "↑ from the pointer's row");
    let n = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.len()));
    press(&mut app, Code::Enter, Key::Enter, none);
    assert!(!app.state(|s| s.s.menu_open()), "Enter ran the row and closed the menu");
    assert_eq!(app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.len())), n - 1, "Cut took the clip out");

    // A track's menu: → opens the lit submenu, its rows take the keys,
    // ← closes it (the row stays lit), Esc closes one level at a time.
    app.send(AppEvent::ContextMenu(MenuSite::Track(0), x, y));
    for _ in 0..3 {
        press(&mut app, Code::ArrowDown, Key::ArrowDown, none);
    }
    assert_eq!(hot(&mut app), lit("Insert Track"), "Rename, Color, Insert Track");
    press(&mut app, Code::ArrowRight, Key::ArrowRight, none);
    assert!(app.state(|s| s.s.menu.with_untracked(|m| m.as_ref().is_some_and(|m| m.sub.is_some()))), "→ opened the submenu");
    press(&mut app, Code::ArrowDown, Key::ArrowDown, none);
    let m = menus(&mut app);
    assert_eq!(m.len(), 2, "{m:?}");
    assert!(m[1].1.is_some(), "↓ lit the submenu's first row: {m:?}");
    assert_eq!(m[0].1, lit("Insert Track"), "the parent row stays lit");
    press(&mut app, Code::ArrowLeft, Key::ArrowLeft, none);
    assert_eq!(menus(&mut app), vec![(false, lit("Insert Track"))], "← closed only the submenu");
    press(&mut app, Code::Enter, Key::Enter, none);
    assert_eq!(menus(&mut app).len(), 2, "Enter on a submenu's row opens it");
    press(&mut app, Code::Escape, Key::Escape, none);
    assert_eq!(menus(&mut app), vec![(false, lit("Insert Track"))], "Esc closed only the submenu");
    press(&mut app, Code::Escape, Key::Escape, none);
    assert!(!app.state(|s| s.s.menu_open()), "Esc again closes the menu");
}

#[test]
fn shift_f10_and_the_menu_key_open_the_selection_s_menu_at_it() {
    in_child("arr_view_tests::keyboard_menu_in_its_own_process");
}

/// MN-13 (FX3): Shift+F10 and the Menu key open the context menu of the
/// selection, placed at it (not at the pointer): the selected clip's, else
/// the selected track's, else the empty lane's at the insert marker; in the
/// piano roll, the selected note's.
#[test]
fn keyboard_menu_in_its_own_process() {
    use crate::views::arrangement::Arrangement;
    if !is_child() {
        return;
    }
    let mut app = App::open(1400.0, 1000.0);
    let none = Modifiers::empty();
    let spec = |app: &mut App| app.state(|s| s.s.menu.get_untracked());
    let labels = |m: &crate::state::ContextMenuSpec| m.items.iter().map(|i| i.label.clone()).collect::<Vec<_>>();
    // The pointer is far from everything: the menu must not open there.
    app.window(WindowEvent::MouseMove(2.0, 2.0));
    let ab = app.bounds_of::<Arrangement>();
    // The first clip in view on the first track (near the left: the menu
    // opens right of its anchor).
    let (id, lane, x0, x1) = app.state(|s| {
        s.s.arrangement.with_untracked(|a| {
            let c = a.clips.iter().filter(|c| c.lane == 0 && a.view.tick_to_x(c.start_ticks as f64) >= 0.0).min_by_key(|c| c.start_ticks).expect("a clip on track 1");
            (c.id, c.lane, a.view.tick_to_x(c.start_ticks as f64) as f32, a.view.tick_to_x(c.end_ticks() as f64) as f32)
        })
    });
    let (top, h) = app.state(|s| s.s.arrangement.with_untracked(|a| (a.lane_top(lane), a.lanes[lane].height)));
    let scroll = app.state(|s| s.s.lane_scroll.get_untracked());
    let (cx0, cx1) = (ab.x + x0, ab.x + x1.min(ab.w));
    let (cy0, cy1) = (ab.y + top - scroll, ab.y + top - scroll + h);
    app.state(|s| s.s.arrangement.update(|a| a.selection = vec![id]));
    press(&mut app, Code::F10, Key::F10, Modifiers::SHIFT);
    let m = spec(&mut app).expect("Shift+F10 opens the clip's menu");
    assert!(labels(&m).contains(&"Make Instrument Unique".to_string()), "the clip's menu: {:?}", labels(&m));
    assert!(m.x >= cx0 && m.x < cx1 && m.y >= cy0 && m.y < cy1, "at the clip ({cx0}..{cx1}, {cy0}..{cy1}): {},{}", m.x, m.y);
    press(&mut app, Code::Escape, Key::Escape, none);
    assert!(spec(&mut app).is_none(), "Esc closes it");
    // As X11 sends it since the fork names the Menu key's physical code (MK1).
    press(&mut app, Code::ContextMenu, Key::ContextMenu, none);
    if crate::shortcuts::MACOS {
        // The Mac has no Menu key binding (KEYBOARD_FOCUS §1: Shift+F10 or
        // Ctrl-click): it opens nothing, and Shift+F10 again is the same menu.
        assert!(spec(&mut app).is_none(), "the Menu key isn't a Mac key");
        press(&mut app, Code::F10, Key::F10, Modifiers::SHIFT);
    }
    let m2 = spec(&mut app).expect("the Menu key opens it too (the Mac: Shift+F10 again)");
    assert_eq!((m2.x, m2.y), (m.x, m.y), "at the same place");
    press(&mut app, Code::Escape, Key::Escape, none);
    assert!(app.state(|s| s.s.arrangement.with_untracked(|a| a.selection == vec![id])), "the selection stays");

    // No clip selected, a track selected: the track's menu, beside its row.
    app.state(|s| s.s.arrangement.update(|a| a.selection.clear()));
    app.send(AppEvent::SelectTrack(lane, crate::edit::TrackPick::Only));
    app.state(|s| s.s.arrangement.update(|a| a.selection.clear()));
    press(&mut app, Code::F10, Key::F10, Modifiers::SHIFT);
    let m = spec(&mut app).expect("the track's menu");
    assert!(labels(&m).contains(&"Insert Track".to_string()), "{:?}", labels(&m));
    assert!(m.y >= cy0 && m.y < cy1, "on its row ({cy0}..{cy1}): {}", m.y);
    press(&mut app, Code::Escape, Key::Escape, none);

    // Nothing selected: the empty lane's menu, at the insert marker.
    app.state(|s| s.s.arrangement.update(|a| {
        a.selection.clear();
        a.track_sel.clear();
        a.insert = (2 * TICKS_PER_BAR, lane);
    }));
    let ix = app.state(|s| s.s.arrangement.with_untracked(|a| a.view.tick_to_x(2.0 * TICKS_PER_BAR as f64) as f32));
    press(&mut app, Code::F10, Key::F10, Modifiers::SHIFT);
    let m = spec(&mut app).expect("the empty lane's menu");
    assert!(labels(&m).contains(&"Insert Silence".to_string()), "{:?}", labels(&m));
    assert!((m.x - (ab.x + ix)).abs() <= 8.0 && m.y >= cy0 && m.y < cy1, "at the marker ({}, {cy0}..{cy1}): {},{}", ab.x + ix, m.x, m.y);
    press(&mut app, Code::Escape, Key::Escape, none);

    // The piano roll: the selected note's menu, at the note.
    app.send(AppEvent::OpenPiano(id));
    app.send(AppEvent::EditorFocus(crate::shortcuts::Ctx::PianoRoll));
    app.lay_out();
    let note = app.state(|s| s.s.arrangement.with_untracked(|a| a.clip(id).and_then(|c| c.notes.first().map(|n| n.id)))).expect("the clip has notes");
    app.state(|s| s.s.piano.update(|p| p.sel = vec![note]));
    let pb = app.bounds_of::<crate::views::piano_roll::PianoRoll>();
    if crate::shortcuts::MACOS {
        press(&mut app, Code::F10, Key::F10, Modifiers::SHIFT);
    } else {
        press(&mut app, Code::ContextMenu, Key::ContextMenu, none);
    }
    let m = spec(&mut app).expect("the note's menu");
    assert!(labels(&m).contains(&"Quantize".to_string()), "{:?}", labels(&m));
    assert!(m.items.iter().find(|i| i.label == "Delete").is_some_and(|i| i.enabled), "on a note: Delete is on");
    assert!(m.x >= pb.x && m.x < pb.x + pb.w && m.y >= pb.y && m.y < pb.y + pb.h, "in the piano roll {pb:?}: {},{}", m.x, m.y);
    press(&mut app, Code::Escape, Key::Escape, none);
}
