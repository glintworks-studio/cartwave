//! The bars' alignment check (AL1; the owner, d-2026-12-09-1): every bar on
//! every screen, laid out by the app's own layout with no window at 100 %
//! and 150 %, measured by `ui::align`: equal padding above and below (a
//! spacing token), rows a spacing token apart, every control centred in its
//! row, and the texts of one line on one baseline, all within 0.5 px. Every
//! failure is printed with the bar, the control and the numbers.

mod common;

use std::sync::Once;

use ui::align;
use ui::shortcuts::Action;
use ui::state::{Arrangement, Target, TICKS_PER_BAR};
use ui::views::modal::{Modal, SettingsTab};
use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;

const W: f32 = 1600.0;
const H: f32 = 900.0;

fn data_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("cartwave-alignment-{}", std::process::id()))
}

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
}

impl App {
    fn new() -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            std::env::set_var("CARTWAVE_DATA_DIR", data_dir());
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let dir = data_dir();
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), "{ \"new_project\": \"nes\" }").unwrap();
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(W as u32, H as u32), 1.0);
        cx.set_window_size(Entity::root(), W, H);
        let mut app = App { cx, ev: EventManager::new(), s };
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

    /// Every bar shown, laid out at `scale`: every box cleared first, so a
    /// box read afterwards is one this layout pass gave.
    fn bars(&mut self, scale: f32) -> Vec<align::Bar> {
        self.cx.set_scale_factor(scale as f64);
        self.cx.set_window_size(Entity::root(), W * scale, H * scale);
        self.frame();
        self.send(AppEvent::Tick);
        let all: Vec<Entity> = (&self.cx.context().tree).into_iter().collect();
        for e in all {
            self.cx.cache().set_bounds(e, BoundingBox::default());
        }
        self.cx.set_window_size(Entity::root(), W * scale, H * scale);
        self.frame();
        align::bars(self.cx.context())
    }
}

/// A song the checker has something to say about (the fix list's): a chord
/// on Pulse 1 and a too-low triangle note, Famicom + VRC6.
fn fixable(app: &mut App) {
    app.send(AppEvent::SetProfile(Target::FamicomVrc6));
    let note = |id: u32, pitch: u8| ui::notes::Note { id, start: 0, len: 480, pitch, volume: None, fx: Default::default() };
    app.s.arrangement.update(|a| {
        *a = Arrangement::empty();
        let id = a.add_clip(0, TICKS_PER_BAR, TICKS_PER_BAR);
        let c = a.clip_mut(id).unwrap();
        c.notes = vec![note(1, 60), note(2, 64), note(3, 67)];
        c.next_note_id = 4;
        let id = a.add_clip(2, 0, TICKS_PER_BAR);
        let c = a.clip_mut(id).unwrap();
        c.notes = vec![note(1, 20)];
        c.next_note_id = 2;
    });
    app.send(AppEvent::Commit);
    app.send(AppEvent::Tick);
}

/// A MIDI file with more parts than the NES has voices (the voice table asks).
fn seven_parts(path: &std::path::Path) {
    let part = |name: &str, ch: u8, pitches: &[u8]| {
        let notes: Vec<(u32, u32, u8)> = (0..16).map(|i| (0, 480, pitches[i % pitches.len()])).collect();
        let mut ev = vec![(0, common::name(name))];
        ev.extend(common::melody(ch, &notes));
        common::trk(&ev)
    };
    let tracks = [
        common::trk(&[(0, common::tempo(120.0))]),
        part("Lead", 0, &[76, 79]),
        part("Counter", 1, &[67, 69]),
        part("Bass", 2, &[36, 43]),
        part("Organ", 3, &[60, 64]),
        part("Flute", 4, &[62, 65]),
        part("Drums", 9, &[36, 38]),
        part("Snare", 9, &[38]),
    ];
    std::fs::write(path, common::smf(1, 480, &tracks)).unwrap();
}

type Setup = fn(&mut App);

/// Every screen with bars: its name and how to reach it from the start.
fn screens() -> Vec<(&'static str, Setup)> {
    vec![
        ("arrangement: NES side, a compact track, the device inspector, the overview", |app| {
            fixable(app);
            app.s.arrangement.update(|a| {
                if let Some(l) = a.lanes.get_mut(1) {
                    l.height = 24.0;
                }
                a.track_sel = vec![0];
            });
            app.s.settings.update(|st| st.show_overview = true);
            app.s.status.set(String::new());
            app.send(AppEvent::Tick);
        }),
        ("mixer", |app| {
            fixable(app);
            app.send(AppEvent::ShowMixer(true));
        }),
        ("browser closed", |app| {
            if app.s.browser_open.get_untracked() {
                app.send(AppEvent::ToggleBrowser);
            }
        }),
        ("Settings", |app| app.send(AppEvent::OpenModal(Modal::Settings(SettingsTab::Audio)))),
        ("Project Settings", |app| app.send(AppEvent::OpenModal(Modal::ProjectSettings))),
        ("About", |app| app.send(AppEvent::OpenModal(Modal::About))),
        ("Shortcuts", |app| app.send(AppEvent::OpenModal(Modal::Shortcuts))),
        ("New project", |app| app.send(AppEvent::Run(Action::New))),
        ("Export", |app| app.send(AppEvent::ExportWav)),
        ("fix list", |app| {
            fixable(app);
            app.send(AppEvent::FixOpen);
        }),
        ("checker report", |app| {
            fixable(app);
            app.s.report_open.set(true);
            app.send(AppEvent::Tick);
        }),
        ("restore offer", |app| {
            app.s.recovery_offer.set(true);
            app.send(AppEvent::Tick);
        }),
        ("voice table", |app| {
            let path = data_dir().with_extension("mid");
            seven_parts(&path);
            app.send(AppEvent::Run(Action::New));
            app.send(AppEvent::NewProjectFromMidi(path));
        }),
    ]
}

#[test]
fn every_bar_on_every_screen_is_aligned_at_100_and_150_percent() {
    // Each failure once, with the screens and scales it showed on.
    let mut failures: Vec<(String, Vec<String>)> = Vec::new();
    let mut counted = Vec::new();
    for (screen, setup) in screens() {
        for scale in [1.0f32, 1.5] {
            let mut app = App::new();
            setup(&mut app);
            let bars = app.bars(scale);
            let mut names: Vec<String> = bars.iter().map(|b| b.name.clone()).collect();
            if scale == 1.0 {
                names.dedup_by(|a, b| a.starts_with("track header") && b.starts_with("track header"));
                counted.push(format!("{screen}: {}", names.join(" | ")));
            }
            let at = format!("{screen} {}%", scale * 100.0);
            for b in &bars {
                for f in b.failures() {
                    // The same bar fails the same way on every screen showing it:
                    // keyed without the window position, so it lists once.
                    match failures.iter_mut().find(|(g, _)| *g == f) {
                        Some((_, w)) => w.push(at.clone()),
                        None => failures.push((f, vec![at.clone()])),
                    }
                }
            }
        }
    }
    println!("bars measured:\n  {}", counted.join("\n  "));
    for need in ["top bar", "ruler", "arrangement header row (TRACKS)", "status bar", "device header", "mixer budget bar", "browser header", "track header 1", "NES banner"] {
        assert!(counted.iter().any(|c| c.contains(need)), "no screen showed the {need}");
    }
    let text: Vec<String> = failures.iter().map(|(f, w)| format!("{f}\n    on: {}", w.join(", "))).collect();
    assert!(failures.is_empty(), "{} alignment failures:\n{}", failures.len(), text.join("\n"));
}
