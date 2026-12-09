//! Setting the playhead from the rulers (PH1): the bottom band of the piano
//! roll's ruler and of the arrangement's ruler is a scrub area, as Live's
//! scrub area under its beat-time ruler. A press there puts the playhead under
//! the pointer at once, stopped or playing (playback jumps there and goes on),
//! and a drag moves it continuously; the view doesn't zoom or scroll. Above it
//! the ruler still navigates (BA2, AR-16, AR-17). The whole app built with no
//! window, sent the window events a mouse sends (as `piano_scroll_tests`).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::theme::tokens::{RULER_HEIGHT, RULER_SCRUB_H};
use crate::views::piano_roll::{KEYS_W, RULER_H};
use crate::views::ruler::{Ruler, SCRUB_HELP};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_RULER_SCRUB_CHILD";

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
fn the_piano_rolls_scrub_area_sets_and_drags_the_playhead() {
    in_child("ruler_scrub_tests::piano_in_its_own_process");
}

#[test]
fn the_arrangements_scrub_area_sets_and_drags_the_playhead() {
    in_child("ruler_scrub_tests::arrangement_in_its_own_process");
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

    fn open_piano(&mut self) {
        let id = self.state(|s| {
            s.s.arrangement.with_untracked(|a| a.clips.iter().filter(|c| c.lane == 0).min_by_key(|c| c.start_ticks).map(|c| c.id))
        });
        self.send(AppEvent::OpenPiano(id.expect("a clip on the first track")));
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

    /// The box of the view with `id`, in logical px.
    fn bounds(&mut self, id: &str) -> BoundingBox {
        let s = self.scale;
        let cx = EventContext::new(self.cx.context());
        let e = cx.resolve_entity_identifier(id).unwrap_or_else(|| panic!("no {id}"));
        let b = cx.cache.get_bounds(e);
        BoundingBox { x: b.x / s, y: b.y / s, w: b.w / s, h: b.h / s }
    }

    /// The arrangement's ruler, in logical px.
    fn ruler(&mut self) -> BoundingBox {
        let s = self.scale;
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let ecx = EventContext::new(c);
        let e = all.into_iter().find(|e| ecx.get_view_with::<Ruler>(*e).is_some()).expect("the ruler is built");
        let b = self.cx.cache().get_bounds(e);
        BoundingBox { x: b.x / s, y: b.y / s, w: b.w / s, h: b.h / s }
    }

    fn point(&mut self, x: f32, y: f32) {
        let s = self.scale;
        self.window(WindowEvent::MouseMove(x * s, y * s));
    }

    fn down(&mut self) {
        self.window(WindowEvent::MouseDown(MouseButton::Left));
    }

    fn up(&mut self) {
        self.window(WindowEvent::MouseUp(MouseButton::Left));
    }

    /// (playhead, insert marker, playing).
    fn transport(&mut self) -> (f64, u32, bool) {
        self.state(|s| {
            let (ph, playing) = s.s.transport.with_untracked(|t| (t.playhead_ticks, t.playing));
            (ph, s.s.arrangement.with_untracked(|a| a.insert.0), playing)
        })
    }

    fn help(&mut self) -> String {
        self.state(|s| s.s.hover_help.get_untracked())
    }
}

/// Grid steps the drag may round to (the piano roll snaps to its grid, the
/// arrangement to its own): within one bar of the pointer.
const BAR: f64 = crate::state::TICKS_PER_BAR as f64;

#[test]
fn piano_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(scale);
        app.open_piano();
        let roll = app.bounds("piano-roll");
        let (gx, gw) = (roll.x + KEYS_W, roll.w - KEYS_W);
        let (clip_start, ppt, scroll) = app.state(|s| {
            let p = s.s.piano.get_untracked();
            let cs = s.s.arrangement.with_untracked(|a| a.clip(p.clip.unwrap()).unwrap().start_ticks);
            (cs as f64, p.px_per_tick, p.scroll_ticks)
        });
        let tick_at = |x: f32| clip_start + scroll + (x - gx) as f64 / ppt;
        let view0 = app.state(|s| s.s.piano.with_untracked(|p| (p.scroll_ticks, p.px_per_tick)));
        // The scrub area: the ruler's bottom band.
        let y = roll.y + RULER_H - RULER_SCRUB_H * 0.5;

        // Hovering it explains it.
        app.point(gx + gw * 0.5, y);
        assert_eq!(app.help(), SCRUB_HELP, "{scale}: the scrub area's hover help");

        // Stopped: the press puts the playhead (and the insert marker) there
        // at once, and a drag moves it with the pointer.
        let (ph0, ..) = app.transport();
        let x0 = gx + gw * 0.6;
        app.point(x0, y);
        app.down();
        let (ph, ins, playing) = app.transport();
        assert!(!playing, "{scale}: a press doesn't start playback");
        assert!((ph - tick_at(x0)).abs() < BAR / 4.0 && ph != ph0, "{scale}: the press put the playhead at {ph}, not {}", tick_at(x0));
        assert_eq!(ins as f64, ph, "{scale}: stopped, the insert marker follows");
        for share in [0.5f32, 0.4, 0.3, 0.2] {
            let x = gx + gw * share;
            app.point(x, y + 3.0);
            let (ph, ins, _) = app.transport();
            assert!((ph - tick_at(x)).abs() < BAR / 4.0, "{scale}: mid-drag at {share}: playhead {ph}, pointer {}", tick_at(x));
            assert_eq!(ins as f64, ph, "{scale}: mid-drag, the insert marker follows");
        }
        app.up();
        let view1 = app.state(|s| s.s.piano.with_untracked(|p| (p.scroll_ticks, p.px_per_tick)));
        assert_eq!(view1, view0, "{scale}: a drag in the scrub area doesn't zoom or scroll");

        // Playing: a click jumps playback there and it keeps playing; the
        // insert marker (where the next Space starts) stays.
        app.send(AppEvent::TogglePlay);
        let (_, ins0, playing) = app.transport();
        assert!(playing, "{scale}: setup: playing");
        let x = gx + gw * 0.7;
        app.point(x, y);
        app.down();
        app.up();
        let (ph, ins, playing) = app.transport();
        assert!(playing, "{scale}: a click in the scrub area while playing keeps playing");
        assert!((ph - tick_at(x)).abs() < BAR / 4.0, "{scale}: while playing the click jumped to {ph}, not {}", tick_at(x));
        assert_eq!(ins, ins0, "{scale}: while playing the insert marker stays");
        app.send(AppEvent::TogglePlay);
    }
}

#[test]
fn arrangement_in_its_own_process() {
    if !is_child() {
        return;
    }
    for scale in [1.0f32, 1.5] {
        let mut app = App::open(scale);
        let r = app.ruler();
        assert!((r.h - RULER_HEIGHT).abs() < 0.5, "{scale}: the ruler's height {}", r.h);
        let view = app.state(|s| s.s.arrangement.with_untracked(|a| a.view));
        let tick_at = |x: f32| view.x_to_tick((x - r.x) as f64);
        let y = r.y + RULER_HEIGHT - RULER_SCRUB_H * 0.5;

        app.point(r.x + r.w * 0.5, y);
        assert_eq!(app.help(), SCRUB_HELP, "{scale}: the scrub area's hover help");

        let x0 = r.x + r.w * 0.4;
        app.point(x0, y);
        app.down();
        let (ph, ins, _) = app.transport();
        assert!((ph - tick_at(x0)).abs() < BAR, "{scale}: the press put the playhead at {ph}, not {}", tick_at(x0));
        assert_eq!(ins as f64, ph, "{scale}: stopped, the insert marker follows");
        for share in [0.35f32, 0.3, 0.25, 0.2] {
            let x = r.x + r.w * share;
            app.point(x, y + 2.0);
            let (ph, ..) = app.transport();
            assert!((ph - tick_at(x)).abs() < BAR, "{scale}: mid-drag at {share}: playhead {ph}, pointer {}", tick_at(x));
        }
        app.up();
        let v1 = app.state(|s| s.s.arrangement.with_untracked(|a| a.view));
        assert_eq!((v1.scroll_ticks, v1.px_per_tick), (view.scroll_ticks, view.px_per_tick), "{scale}: a scrub doesn't zoom or scroll");

        app.send(AppEvent::TogglePlay);
        let (_, ins0, _) = app.transport();
        let x = r.x + r.w * 0.5;
        app.point(x, y);
        app.down();
        app.up();
        let (ph, ins, playing) = app.transport();
        assert!(playing, "{scale}: a click in the scrub area while playing keeps playing");
        assert!((ph - tick_at(x)).abs() < BAR, "{scale}: while playing the click jumped to {ph}, not {}", tick_at(x));
        assert_eq!(ins, ins0, "{scale}: while playing the insert marker stays");
        app.send(AppEvent::TogglePlay);
    }
}
