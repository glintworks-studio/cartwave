//! DC1 on the real interface (the whole app built with no window, as
//! `ms13_app_tests`; in a process of its own): `AppEvent::Device` edits the
//! open song's chains, each add, move, switch and remove is one undo step,
//! and Undo / Redo (the app's own events) put the chains back.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use super::events::DeviceEvent;
use super::{AudioEffect, Chain, Kind, MidiKind};
use crate::automation::AutoOwner;
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_DC1_CHILD";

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
}

impl App {
    fn open() -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), 1366.0, 768.0);
        app.lay_out();
        app.send(AppEvent::Tick);
        app.send(AppEvent::Tick);
        app
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.ev.flush_events(self.cx.context(), |_| {});
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(self.cx.context(), |_| {});
        self.lay_out();
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    /// Track 1's chain, Main's chain, and the undo steps (undo, redo).
    fn now(&mut self) -> (Chain, Chain, (usize, usize)) {
        self.state(|s| {
            let (t, m) = s.s.arrangement.with_untracked(|a| (a.lanes[0].devices.clone(), a.main_devices.clone()));
            (t, m, s.history.steps())
        })
    }

    fn track(&mut self) -> AutoOwner {
        AutoOwner::Track(self.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].id)))
    }
}

#[test]
fn device_edits_in_the_app_are_one_undo_step_each() {
    in_child("devices::app_tests::in_its_own_process");
}

#[test]
fn in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    let t = app.track();
    let start = app.now();
    assert!(start.0.is_empty() && start.1.is_empty(), "setup: the demo song has no devices");
    let edits = [
        DeviceEvent::Add { owner: t, kind: Kind::Midi(MidiKind::ChipArp), at: None },
        DeviceEvent::Add { owner: t, kind: Kind::Audio(AudioEffect::Delay), at: None },
        DeviceEvent::Add { owner: t, kind: Kind::Audio(AudioEffect::Reverb), at: None },
        DeviceEvent::Add { owner: AutoOwner::Main, kind: Kind::Audio(AudioEffect::Limiter), at: None },
        DeviceEvent::Move { from: t, id: 3, to: t, at: 0 },
        DeviceEvent::SetOn { owner: t, id: 1, on: false },
        DeviceEvent::Remove { owner: t, id: 2 },
    ];
    let mut seen = vec![start.clone()];
    for e in edits {
        app.send(AppEvent::Device(e));
        let now = app.now();
        assert_eq!(now.2, (seen.last().unwrap().2 .0 + 1, 0), "{e:?}: one undo step");
        seen.push(now);
    }
    let names: Vec<&str> = seen.last().unwrap().0.iter().map(|d| d.kind.name()).collect();
    assert_eq!(names, ["Chip Arp", "Reverb"]);
    assert!(!seen.last().unwrap().0.midi[0].on);
    assert_eq!(seen.last().unwrap().1.audio[0].kind.name(), "Limiter");
    // An edit that can't apply records nothing.
    app.send(AppEvent::Device(DeviceEvent::Add { owner: AutoOwner::Main, kind: Kind::Midi(MidiKind::Chord), at: None }));
    assert_eq!(app.now(), *seen.last().unwrap());
    for want in seen.iter().rev().skip(1) {
        app.send(AppEvent::Undo);
        let now = app.now();
        assert_eq!((&now.0, &now.1), (&want.0, &want.1), "undo puts the chains back one edit at a time");
    }
    for want in seen.iter().skip(1) {
        app.send(AppEvent::Redo);
        let now = app.now();
        assert_eq!((&now.0, &now.1), (&want.0, &want.1), "redo");
    }
}
