//! A clip's title strip moves it; its body selects time (F3), and Shift-click
//! extends the clip selection (F7), as in Live (12 manual 6.7, 6.9). The whole
//! app built with no window, sent the window events a mouse sends (as
//! `ruler_scrub_tests`), at 100 % and 150 %.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::state::TICKS_PER_BAR;
use crate::theme::tokens::{CLIP_HEADER_HEIGHT, CLIP_V_INSET};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_CLIP_TITLE_CHILD";
const BAR: u32 = TICKS_PER_BAR;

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
fn a_clips_body_selects_time_and_its_title_strip_moves_it() {
    in_child("clip_title_tests::body_and_title_in_its_own_process");
}

#[test]
fn shift_click_adds_to_the_clip_selection() {
    in_child("clip_title_tests::shift_click_in_its_own_process");
}

/// The point tests: a clip's title strip is its border and 16 px header; a
/// name-strip row's clip is all title strip.
#[test]
fn the_title_strip_is_the_header_and_a_short_clip_is_all_strip() {
    use crate::views::arrangement::in_title_strip;
    let h = crate::state::LANE_H_NORMAL;
    assert!(in_title_strip(h, CLIP_V_INSET + 1.0));
    assert!(in_title_strip(h, CLIP_V_INSET + CLIP_HEADER_HEIGHT));
    assert!(!in_title_strip(h, CLIP_V_INSET + CLIP_HEADER_HEIGHT + 2.0));
    assert!(!in_title_strip(h, h - 8.0));
    // A 24 px row (+ its hairline): the body is 3 px, too short to drag in.
    assert!(in_title_strip(25.0, 20.0));
}

/// The body's hover line fits the narrowest status bar with a clip's longest
/// name (as `help_words`' own check for its lines).
#[test]
fn the_body_help_fits_the_narrowest_status_bar() {
    use crate::views::gfx::{self, Face};
    let room = crate::views::statusbar::help_room(crate::MIN_WINDOW_SIZE.0 as f32);
    let f = gfx::font(Face::Medium, crate::views::statusbar::TEXT_PX);
    let h = crate::help_words::clip_body(&"W".repeat(crate::user_presets::MAX_NAME));
    let w = gfx::text_width(&f, &h);
    assert!(w <= room, "{w:.0} > {room:.0}: {h}");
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

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    /// The arrangement's lanes, in logical px.
    fn lanes(&mut self) -> BoundingBox {
        let s = self.scale;
        let cx = EventContext::new(self.cx.context());
        let e = cx.resolve_entity_identifier("arrangement").expect("the arrangement is built");
        let b = cx.cache.get_bounds(e);
        BoundingBox { x: b.x / s, y: b.y / s, w: b.w / s, h: b.h / s }
    }

    /// An empty song but for clips of `bars` bars at bar 1 on `lanes`; the
    /// view at the song's start. Their ids, in lane order.
    fn clips(&mut self, lanes: &[usize], bars: u32) -> Vec<u32> {
        let ids = self.state(|s| {
            let mut ids = Vec::new();
            s.s.arrangement.update(|a| {
                a.clips.clear();
                a.selection.clear();
                a.view.scroll_ticks = 0.0;
                for &l in lanes {
                    ids.push(a.add_clip(l, 0, bars * BAR));
                }
            });
            s.s.time_sel.set(None);
            s.s.lane_scroll.set(0.0);
            ids
        });
        self.lay_out();
        ids
    }

    /// The window point (logical px) at `tick` on `lane`, `dy` px below the lane's top.
    fn at(&mut self, tick: u32, lane: usize, dy: f32) -> (f32, f32) {
        let b = self.lanes();
        let (x, top) = self.state(|s| s.s.arrangement.with_untracked(|a| (a.view.tick_to_x(tick as f64) as f32, a.lane_top(lane))));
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

    fn click(&mut self, at: (f32, f32), mods: Modifiers) {
        self.drag(at, at, mods);
    }

    fn key_cmd(&mut self, code: Code, k: &str) {
        let m = if cfg!(target_os = "macos") { Modifiers::SUPER } else { Modifiers::CTRL };
        *self.cx.modifiers() = m;
        self.window(WindowEvent::KeyDown(code, Some(Key::Character(k.into()))));
        self.window(WindowEvent::KeyUp(code, Some(Key::Character(k.into()))));
        *self.cx.modifiers() = Modifiers::empty();
        self.lay_out();
    }

    fn start(&mut self, id: u32) -> (u32, usize) {
        self.state(|s| s.s.arrangement.with_untracked(|a| a.clip(id).map(|c| (c.start_ticks, c.lane)).unwrap()))
    }

    fn selection(&mut self) -> Vec<u32> {
        let mut v = self.state(|s| s.s.arrangement.with_untracked(|a| a.selection.clone()));
        v.sort();
        v
    }

    fn help(&mut self) -> String {
        self.state(|s| s.s.hover_help.get_untracked())
    }
}

/// Inside a lane's body and title strip (px below the lane's top).
const BODY_DY: f32 = 48.0;
const TITLE_DY: f32 = CLIP_V_INSET + CLIP_HEADER_HEIGHT * 0.5;

#[test]
fn body_and_title_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(scale);
        let ids = app.clips(&[0], 8);
        let id = ids[0];

        // Hover help says which part does what.
        let p = app.at(BAR * 3 + BAR / 2, 0, TITLE_DY);
        app.point(p);
        let h = app.help();
        assert!(h.contains("drag to move") && !h.contains("select time"), "{scale}: title strip help: {h}");
        let p = app.at(BAR * 3 + BAR / 2, 0, BODY_DY);
        app.point(p);
        let h = app.help();
        assert!(h.contains("drag to select time") && h.contains("name strip to move"), "{scale}: body help: {h}");

        // F3: a drag across the body from bar 3 to bar 5 selects that time
        // and leaves the clip where it was; Ctrl+L loops it.
        let (a, b) = (app.at(2 * BAR, 0, BODY_DY), app.at(4 * BAR, 0, BODY_DY));
        app.drag(a, b, Modifiers::empty());
        assert_eq!(app.start(id), (0, 0), "{scale}: a body drag doesn't move the clip");
        let ts = app.state(|s| s.s.time_sel.get_untracked()).expect("a body drag selects time");
        assert_eq!((ts.start, ts.end, ts.lane0, ts.lane1), (2 * BAR, 4 * BAR, 0, 0), "{scale}: the time selected");
        assert!(app.selection().is_empty(), "{scale}: the time selection replaces the clip selection");
        app.key_cmd(Code::KeyL, "l");
        let lp = app.state(|s| s.s.transport.with_untracked(|t| (t.loop_start_ticks, t.loop_end_ticks)));
        assert_eq!(lp, ((2 * BAR) as f64, (4 * BAR) as f64), "{scale}: Ctrl+L loops the selected time");

        // A click in the body selects the clip (no time selection, no move).
        let p = app.at(BAR * 5, 0, BODY_DY);
        app.click(p, Modifiers::empty());
        assert_eq!(app.selection(), vec![id], "{scale}: a body click selects the clip");
        assert!(app.state(|s| s.s.time_sel.get_untracked()).is_none(), "{scale}: no time selection");
        assert_eq!(app.start(id), (0, 0));

        // The title strip moves it, two bars later.
        let (a, b) = (app.at(BAR * 3, 0, TITLE_DY), app.at(BAR * 5, 0, TITLE_DY));
        app.drag(a, b, Modifiers::empty());
        assert_eq!(app.start(id), (2 * BAR, 0), "{scale}: the title strip drags the clip");
        assert!(app.state(|s| s.s.time_sel.get_untracked()).is_none(), "{scale}: a move selects no time");

        // A name-strip row (24 px): the whole clip is its title strip.
        app.state(|s| s.s.arrangement.update(|a| a.lanes[0].height = 24.0));
        app.lay_out();
        let (a, b) = (app.at(BAR * 4, 0, 20.0), app.at(BAR * 5, 0, 20.0));
        app.drag(a, b, Modifiers::empty());
        assert_eq!(app.start(id), (3 * BAR, 0), "{scale}: a name-strip row's clip moves from anywhere on it");
    }
}

#[test]
fn shift_click_in_its_own_process() {
    if !is_child() {
        return;
    }
    let shift = Modifiers::SHIFT;
    let toggle = if cfg!(target_os = "macos") { Modifiers::SUPER } else { Modifiers::CTRL };
    for scale in [1.0f32, 1.5] {
        for dy in [TITLE_DY, BODY_DY] {
            let mut app = App::open(scale);
            // Three clips on tracks 1, 2 and 4 (track 3 empty), so a range from
            // the second to the third alone can't reach the first.
            let ids = app.clips(&[0, 1, 3], 2);
            let at = |app: &mut App, i: usize| {
                let lane = [0, 1, 3][i];
                app.at(BAR, lane, dy)
            };
            let p = at(&mut app, 0);
            app.click(p, Modifiers::empty());
            assert_eq!(app.selection(), vec![ids[0]]);
            let p = at(&mut app, 1);
            app.click(p, shift);
            assert_eq!(app.selection(), vec![ids[0], ids[1]], "{scale} {dy}: Shift adds the second");
            let p = at(&mut app, 2);
            app.click(p, shift);
            assert_eq!(app.selection(), ids, "{scale} {dy}: Shift adds the third and keeps the first (F7)");
            for &id in &ids {
                assert_eq!(app.start(id).0, 0, "{scale} {dy}: no clip moved");
            }
            // Ctrl/Cmd-click toggles one off, and on again.
            let p = at(&mut app, 1);
            app.click(p, toggle);
            assert_eq!(app.selection(), vec![ids[0], ids[2]], "{scale} {dy}: Ctrl-click toggles off");
            // (Elsewhere on the clip: a second click on the same spot is a double-click.)
            let p = (p.0 + 40.0, p.1);
            app.click(p, toggle);
            assert_eq!(app.selection(), ids, "{scale} {dy}: Ctrl-click toggles on");
        }
    }
}
