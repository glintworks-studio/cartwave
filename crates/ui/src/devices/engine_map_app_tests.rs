//! DC3 on the real interface (the whole app built with no window, as DC1's
//! `app_tests`, in a process of its own): an audio effect added in the UI
//! (`AppEvent::Device`) reaches the engine's chain for that track on the next
//! pump tick, a switch or a parameter goes to the device's controls without a
//! new chain, and Main's effects go to Main.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::devices::events::DeviceEvent;
use crate::devices::{AudioEffect, Kind, MidiKind};
use crate::automation::AutoOwner;
use crate::{AppEvent, AppState};
use engine::FxKind;

const CHILD: &str = "CARTWAVE_TEST_DC3_CHILD";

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

    /// A UI edit, then the pump tick that syncs the engine.
    fn edit(&mut self, e: DeviceEvent) {
        self.send(AppEvent::Device(e));
        self.send(AppEvent::Tick);
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    /// The engine's devices on studio track `id`: (device id, kind, on).
    fn engine_track(&mut self, id: u32) -> Option<Vec<(u32, FxKind, bool)>> {
        self.state(|s| s.fx_sync.track(id).map(|d| d.iter().map(|x| (x.id, x.kind, x.ctl.on())).collect()))
    }

    fn engine_main(&mut self) -> Option<Vec<(u32, FxKind, bool)>> {
        self.state(|s| s.fx_sync.main().map(|d| d.iter().map(|x| (x.id, x.kind, x.ctl.on())).collect()))
    }
}

#[test]
fn an_audio_effect_added_in_the_app_reaches_the_engine() {
    in_child("devices::engine_map::app_tests::in_its_own_process");
}

#[test]
fn in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    // Setup: the first track plays on the studio side (a locked track has no
    // engine chain until K-07's routing makes it a studio track, DC9).
    let id = app.state(|s| {
        s.s.arrangement.update(|a| a.make_studio(0));
        s.s.arrangement.with_untracked(|a| a.lanes[0].id)
    });
    app.send(AppEvent::Tick);
    let t = AutoOwner::Track(id);
    assert_eq!(app.engine_track(id), None, "setup: no chain before any effect");

    // A MIDI effect is a note rewrite: no engine chain.
    app.edit(DeviceEvent::Add { owner: t, kind: Kind::Midi(MidiKind::Chord), at: None });
    assert_eq!(app.engine_track(id), None, "a MIDI effect makes no audio chain");

    app.edit(DeviceEvent::Add { owner: t, kind: Kind::Audio(AudioEffect::Delay), at: None });
    let delay = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].devices.audio[0].id));
    assert_eq!(app.engine_track(id), Some(vec![(delay, FxKind::Delay, true)]), "the Delay reaches the engine");
    let ctl = app.state(|s| s.fx_sync.track(id).unwrap()[0].ctl.clone());

    app.edit(DeviceEvent::Add { owner: t, kind: Kind::Audio(AudioEffect::Reverb), at: Some(0) });
    let reverb = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].devices.audio[0].id));
    assert_eq!(app.engine_track(id), Some(vec![(reverb, FxKind::Reverb, true), (delay, FxKind::Delay, true)]), "in the UI's order");
    assert!(app.state(|s| std::sync::Arc::ptr_eq(&s.fx_sync.track(id).unwrap()[1].ctl, &ctl)), "the Delay keeps its controls");

    // The switch and a parameter: the same controls, written live.
    app.edit(DeviceEvent::SetOn { owner: t, id: delay, on: false });
    assert_eq!(app.engine_track(id), Some(vec![(reverb, FxKind::Reverb, true), (delay, FxKind::Delay, false)]));
    let fb = Kind::Audio(AudioEffect::Delay).param_index("feedback").unwrap();
    app.edit(DeviceEvent::SetParam { owner: t, id: delay, param: fb, value: 42.0 });
    assert_eq!(ctl.param(fb), 42.0, "the parameter is written to the Delay's controls");
    assert!(!ctl.on());

    app.edit(DeviceEvent::Remove { owner: t, id: reverb });
    app.edit(DeviceEvent::Remove { owner: t, id: delay });
    assert_eq!(app.engine_track(id), Some(vec![]), "the last effect removed: an empty chain (the track stays on its own buffer)");

    // Main.
    app.edit(DeviceEvent::Add { owner: AutoOwner::Main, kind: Kind::Audio(AudioEffect::Limiter), at: None });
    let lim = app.state(|s| s.s.arrangement.with_untracked(|a| a.main_devices.audio[0].id));
    assert_eq!(app.engine_main(), Some(vec![(lim, FxKind::Limiter, true)]), "Main's Limiter reaches the engine");
    // Undo (the app's own event) takes it off again.
    app.send(AppEvent::Undo);
    app.send(AppEvent::Tick);
    assert_eq!(app.engine_main(), None, "undo takes Main's chain off");
}
