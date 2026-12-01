//! Tempo automation and the hand (docs/tempo/SPEC.md; the reference manual
//! 26.2 to 26.4): moving the BPM records while armed and playing, and
//! overrides otherwise. The real app model without a window or an audio
//! device.

use ui::automation::{AutoOwner, Envelope, Pt};
use ui::{tempo, AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
}

impl App {
    fn new(points: &[(u32, f32)]) -> App {
        let dir = std::env::temp_dir().join(format!("cartwave-tempo-{}", std::process::id()));
        std::env::set_var("CARTWAVE_DATA_DIR", &dir);
        std::env::set_var("CARTWAVE_AUDIO", "0");
        let mut cx = Context::new();
        cx.windows.insert(Entity::root(), WindowState::default());
        ui::build_ui(&mut cx);
        let s = cx.data::<AppState>().s;
        let mut app = App { cx, ev: EventManager::new(), s };
        app.send(AppEvent::SetBpm(150.0));
        s.arrangement.update(|a| *a.automation.edit(&key()) = Envelope::new(points.iter().map(|p| Pt::new(p.0, p.1)).collect()));
        app.send(AppEvent::Commit);
        app
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
    }

    fn at(&mut self, tick: f64, playing: bool) {
        self.s.transport.update(|t| (t.playhead_ticks, t.playing) = (tick, playing));
    }

    fn points(&self) -> Vec<(u32, f32)> {
        self.s.arrangement.with_untracked(|a| a.automation.get(&key()).map_or(Vec::new(), |e| e.points.iter().map(|p| (p.t, p.v)).collect()))
    }

    fn overridden(&self) -> bool {
        self.s.arrangement.with_untracked(|a| a.automation.overridden.contains(&key()))
    }
}

fn key() -> (AutoOwner, String) {
    (AutoOwner::Main, tempo::ID.to_string())
}

/// One test: the app model reads its environment once.
#[test]
fn moving_the_bpm_by_hand() {
    let before = [(0, 60.0), (3840, 180.0)];
    let mut app = App::new(&before);
    app.at(1920.0, false);
    assert_eq!(tempo::shown_bpm(&app.s), 120.0, "the display follows the envelope");
    // Not armed: it overrides, and the envelope stays.
    app.send(AppEvent::SetBpm(100.0));
    app.send(AppEvent::Commit);
    assert!(app.overridden());
    assert_eq!((tempo::shown_bpm(&app.s), app.points()), (100.0, before.to_vec()));
    assert!(app.s.arrangement.with_untracked(tempo::map).is_none(), "the project's tempo plays");
    app.s.arrangement.update(|a| {
        a.automation.re_enable();
    });
    assert_eq!(tempo::shown_bpm(&app.s), 120.0);
    // Armed and playing: it records.
    app.s.auto_arm.set(true);
    app.at(960.0, true);
    app.send(AppEvent::SetBpm(75.5));
    app.send(AppEvent::Commit);
    assert!(!app.overridden());
    assert_eq!(app.points(), [(0, 60.0), (960, 75.5), (3840, 180.0)]);
    // No envelope and not armed: only the project's tempo changes.
    let mut app = App::new(&[]);
    app.at(0.0, false);
    app.send(AppEvent::SetBpm(99.0));
    assert!(!app.overridden() && app.points().is_empty());
    assert_eq!(tempo::shown_bpm(&app.s), 99.0);
}
