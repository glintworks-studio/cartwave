//! PO1 (the owner, d-2026-12-09-3), in the whole app laid out without a
//! window:
//! 1. File ▸ Import ▸ MIDI File… on the start-up song (all 8 voices taken)
//!    adds its track, Studio only, through the voice table; Cancel says that
//!    nothing was added, and a second file never replaces the one waiting in
//!    the table without a word.

use std::sync::Once;

use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;

const W: f32 = 1440.0;
const H: f32 = 900.0;

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
}

fn dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("cartwave-po1-{}", std::process::id()))
}

impl App {
    /// The start-up song (NES with the extra chip, a part on each of its 8
    /// voices).
    fn new() -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let _ = std::fs::remove_dir_all(dir());
            std::fs::create_dir_all(dir()).unwrap();
            std::env::set_var("CARTWAVE_DATA_DIR", dir().join("data"));
            std::env::set_var("CARTWAVE_AUDIO", "0");
            // Dev mode: a question the app still asked would be answered
            // "Switch" (the answer PO1 removes) instead of opening a dialog.
            std::env::set_var("CARTWAVE_DEV", "1");
            std::env::set_var("CARTWAVE_WARN_ANSWER", "fit");
        });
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

    fn tracks(&self) -> usize {
        self.s.arrangement.with_untracked(|a| a.lanes.len())
    }

    fn status(&self) -> String {
        self.s.status.get_untracked()
    }

    fn table_file(&self) -> Option<String> {
        self.s.voice_table.with_untracked(|t| t.as_ref().map(|t| t.name.clone()))
    }
}

/// A one-part MIDI file: four notes on channel 1 (as the checklist's FI-15).
fn one_part(name: &str) -> std::path::PathBuf {
    let mut ev = Vec::new();
    for p in [60u8, 64, 67, 72] {
        ev.extend([0x00, 0x90, p, 100, 0x60, 0x80, p, 0]);
    }
    ev.extend([0x00, 0xFF, 0x2F, 0x00]);
    let mut f = b"MThd".to_vec();
    f.extend(6u32.to_be_bytes());
    f.extend([0, 0, 0, 1, 0, 96]);
    f.extend(b"MTrk");
    f.extend((ev.len() as u32).to_be_bytes());
    f.extend(ev);
    let p = dir().join(name);
    std::fs::write(&p, f).unwrap();
    p
}

fn every_voice_taken(app: &App) -> bool {
    app.s.arrangement.with_untracked(|a| a.lanes.len() == 8 && a.lanes.iter().all(|l| l.channel.is_some()))
}

/// FI-15: the table asks (the part gets no voice) and its Import adds the
/// one track, Studio only, after the others.
#[test]
fn the_import_adds_its_track_studio_only_when_no_voice_is_free() {
    let mut app = App::new();
    assert!(every_voice_taken(&app), "the start-up song has a part on each of the 8 voices");
    app.send(AppEvent::ImportMidiFile(one_part("fi15.mid")));
    assert_eq!(app.table_file().as_deref(), Some("fi15.mid"), "the voice table asks");
    let rows = app.s.voice_table.with_untracked(|t| t.as_ref().unwrap().lines());
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].ends_with("Studio only: no free voice"), "{rows:?}");
    app.send(AppEvent::VoiceImport);
    assert_eq!(app.table_file(), None);
    assert_eq!(app.tracks(), 9, "the import added its track");
    let (channel, notes) = app.s.arrangement.with_untracked(|a| {
        let l = a.lanes.last().unwrap();
        (l.channel, a.clips.iter().filter(|c| c.lane == a.lanes.len() - 1).map(|c| c.notes.len()).sum::<usize>())
    });
    assert_eq!((channel, notes), (None, 4), "Studio only, every note as written");
    assert!(app.status().starts_with("Imported fi15.mid as 1 tracks"), "{}", app.status());
}

/// A dismissed table says that nothing was added.
#[test]
fn cancel_says_nothing_was_added() {
    let mut app = App::new();
    app.send(AppEvent::ImportMidiFile(one_part("cancel.mid")));
    assert!(app.table_file().is_some());
    app.send(AppEvent::VoiceCancel);
    assert_eq!((app.table_file(), app.tracks()), (None, 8));
    assert_eq!(app.status(), "Import of cancel.mid canceled: nothing was added.");
}

/// A second file while the table waits: the first stays in the table (its
/// Import still adds it) and the status line names both.
#[test]
fn a_second_file_never_replaces_the_one_waiting_in_the_table() {
    let mut app = App::new();
    app.send(AppEvent::ImportMidiFile(one_part("first.mid")));
    app.send(AppEvent::ImportMidiFile(one_part("second.mid")));
    assert_eq!(app.table_file().as_deref(), Some("first.mid"));
    assert_eq!(app.status(), "second.mid wasn't imported: first.mid is waiting in its table. Choose Import or Cancel first.");
    app.send(AppEvent::VoiceImport);
    assert_eq!(app.tracks(), 9);
    assert!(app.status().starts_with("Imported first.mid as 1 tracks"), "{}", app.status());
}
