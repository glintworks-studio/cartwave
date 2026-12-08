//! SN3 after SN2: the new-project screen's "Start from a MIDI file" uses the
//! import's rule (`AppState::new_from_midi`): the file's parts alone, each
//! with its role, its voice under the chosen console and its role's colour
//! (one colour set, d-2026-12-08-2), the clips showing their track's. The
//! whole app runs without a window, as in `new_project_colours.rs`.

mod common;

use std::sync::{Mutex, Once};

use ui::new_project::Choice;
use ui::parts::Role;
use ui::shortcuts::Action;
use ui::state::{rgb_hex, Target};
use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;

static ONE: Mutex<()> = Mutex::new(());

/// A track: name, role, channel, colour, and the colours its clips show.
type Track = (String, Option<Role>, Option<usize>, u32, Vec<u32>);

fn data_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("cartwave-voices-start-{}", std::process::id()))
}

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
}

impl App {
    fn new(choice: &str) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            std::env::set_var("CARTWAVE_DATA_DIR", data_dir());
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let dir = data_dir();
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), format!("{{ \"new_project\": \"{choice}\" }}")).unwrap();
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(1600, 900), 1.0);
        cx.set_window_size(Entity::root(), 1600.0, 900.0);
        let mut app = App { cx, ev: EventManager::new(), s };
        app.send(AppEvent::Tick);
        app
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.context().with_current(Entity::root(), |cx| cx.emit(e));
        for _ in 0..3 {
            self.ev.flush_events(self.cx.context(), |_| {});
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
        }
    }

    fn tracks(&self) -> Vec<Track> {
        self.s.arrangement.with_untracked(|a| {
            a.lanes
                .iter()
                .enumerate()
                .map(|(i, l)| (l.name.clone(), l.role, l.channel, rgb_hex(l.color), a.clips.iter().filter(|c| c.lane == i).map(|c| rgb_hex(c.color.unwrap_or(l.color))).collect()))
                .collect()
        })
    }
}

/// A part: its name, MIDI channel and `n` one-beat notes cycling `pitches`.
fn part(name: &str, ch: u8, n: usize, pitches: &[u8]) -> Vec<u8> {
    let notes: Vec<(u32, u32, u8)> = (0..n).map(|i| (0, 480, pitches[i % pitches.len()])).collect();
    let mut ev = vec![(0, common::name(name))];
    ev.extend(common::melody(ch, &notes));
    common::trk(&ev)
}

/// Seven parts: more than the NES's five voices.
fn seven(path: &std::path::Path) {
    let tracks = [
        common::trk(&[(0, common::tempo(120.0))]),
        part("Lead", 0, 40, &[76, 79, 81, 84]),
        part("Counter melody", 1, 30, &[67, 69, 72, 64]),
        part("Bass", 2, 24, &[36, 43, 38, 41]),
        part("Organ", 3, 12, &[60, 64]),
        part("Flute", 4, 6, &[62, 65]),
        part("Drum kit", 9, 64, &[36, 38, 42]),
        part("Kick and snare", 9, 16, &[36, 38]),
    ];
    std::fs::write(path, common::smf(1, 480, &tracks)).unwrap();
}

#[test]
fn start_from_a_midi_file_gives_each_part_its_role_voice_and_role_colour() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = data_dir().with_extension("mid");
    seven(&path);
    for (c, target) in [(Choice::Nes, Target::Nes2A03), (Choice::NesExtra, Target::FamicomVrc6), (Choice::JustMusic, Target::None)] {
        let mut app = App::new(c.key());
        app.send(AppEvent::Run(Action::New));
        app.send(AppEvent::NewProjectFromMidi(path.clone()));
        // Under the NES, two parts get no voice: the voice table asks; Import.
        let asks = app.s.voice_table.with_untracked(|v| v.is_some());
        assert_eq!(asks, c == Choice::Nes, "{c:?}: the table asks only when a part gets no voice");
        if asks {
            app.send(AppEvent::VoiceImport);
        }
        assert_eq!(app.s.target.get_untracked(), target, "{c:?}: the chosen console");
        let tracks = app.tracks();
        let names: Vec<&str> = tracks.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(names, ["Lead", "Counter melody", "Bass", "Organ", "Flute", "Drum kit", "Kick and snare"], "{c:?}: the file's parts alone");
        for (name, role, channel, colour, clips) in &tracks {
            let role = role.unwrap_or_else(|| panic!("{c:?} {name}: no role"));
            assert_ne!(role, Role::Part, "{c:?} {name}");
            assert_eq!(*colour, rgb_hex(role.colour().unwrap()), "{c:?} {name}: the colour of {}", role.name());
            assert!(!clips.is_empty() && clips.iter().all(|k| k == colour), "{c:?} {name}: its clips show its colour");
            if target == Target::None {
                assert_eq!(*channel, None, "{c:?} {name}: no console, no voice");
            }
        }
        let n: usize = app.s.arrangement.with_untracked(|a| a.clips.iter().map(|c| c.notes.len()).sum());
        assert_eq!(n, 40 + 30 + 24 + 12 + 6 + 64 + 16, "{c:?}: every note as written");
    }
    let _ = std::fs::remove_file(&path);
}
