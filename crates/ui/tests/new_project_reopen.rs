//! A new project, saved, reopens as it was (JM1, Run 19): File ▸ New, each
//! choice of the new-project screen (Just music, NES, the extra chip) and
//! Start from a MIDI file, Create, File ▸ Save, File ▸ New, File ▸ Open
//! Recent. Empty, and with a note on each part. The whole app runs without a
//! window, as in `new_project.rs`.
//!
//! The bug: a "Just music" part has no voice type in the file, but its
//! controls are its sound's (Drums: the noise's); the loader read them as a
//! pulse's and refused the file ("Track 4 has no control \"noise_mode\"").

use std::sync::{Mutex, Once};

use chip::voice::VoiceKind;
use ui::new_project::{self as np, Choice};
use ui::notes::{self, RowKind};
use ui::parts::Role;
use ui::shortcuts::Action;
use ui::state::{Target, TimeSel};
use ui::views::modal::Modal;
use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;

mod common;

/// One app at a time: they share the data folder.
static ONE: Mutex<()> = Mutex::new(());

fn data_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("cartwave-new-project-reopen-{}", std::process::id()))
}

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
}

impl App {
    fn new(remembered: &str) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            std::env::set_var("CARTWAVE_DATA_DIR", data_dir());
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let dir = data_dir();
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), format!("{{ \"new_project\": \"{remembered}\" }}")).unwrap();
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(1600, 900), 1.0);
        cx.set_window_size(Entity::root(), 1600.0, 900.0);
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

    /// A clip over every part (time selection + Create ▸ MIDI Clip), one
    /// note in each.
    fn a_note_on_each_part(&mut self) {
        let n = self.s.arrangement.with_untracked(|a| a.lanes.len());
        self.s.time_sel.set(Some(TimeSel { start: 0, end: 1920, lane0: 0, lane1: n - 1 }));
        self.send(AppEvent::Run(Action::InsertClip));
        self.s.arrangement.update(|a| {
            let _rule = notes::rule_scope(true);
            let clips: Vec<(u32, usize)> = a.clips.iter().map(|c| (c.id, c.lane)).collect();
            for (id, lane) in clips {
                let pitch = match RowKind::for_lane(a.lanes[lane].chan()) {
                    RowKind::Piano { play_lo, .. } => play_lo + 12,
                    k => k.pitch_of(0),
                };
                let c = a.clip_mut(id).unwrap();
                let mut next = c.next_note_id;
                notes::add(&mut c.notes, &mut next, 0, 240, pitch);
                c.next_note_id = next;
            }
        });
        self.send(AppEvent::Commit);
        let per_part: Vec<usize> = self.s.arrangement.with_untracked(|a| (0..a.lanes.len()).map(|l| a.clips.iter().filter(|c| c.lane == l).map(|c| c.notes.len()).sum()).collect());
        assert_eq!(per_part, vec![1; n], "one note on each part");
    }

    /// File ▸ Save as `name`, File ▸ New (another choice), File ▸ Open Recent.
    fn save_and_reopen(&mut self, name: &str) {
        let path = data_dir().join(format!("{name}.cartwave"));
        self.send(AppEvent::SetFilePath(path.display().to_string()));
        self.send(AppEvent::Run(Action::Save));
        assert!(path.exists(), "{name}: saved");
        self.send(AppEvent::Run(Action::New));
        self.send(AppEvent::OpenModal(Modal::NewProject(Choice::NesExtra)));
        self.send(AppEvent::NewProjectCreate);
        self.send(AppEvent::OpenRecent(0));
        assert!(self.s.file_path.get_untracked().ends_with(&format!("{name}.cartwave")), "{name}: reopened");
    }

    fn project(&self) -> Look {
        let s = self.s;
        s.arrangement.with_untracked(|a| Look {
            target: s.target.get_untracked(),
            parts: a.lanes.iter().enumerate().map(|(i, l)| (l.name.clone(), l.role, l.voice, l.voice_type(), l.channel, l.params, a.instruments.lane(i).map(|x| x.name.clone()).unwrap_or_default())).collect(),
            notes: a.clips.iter().map(|c| (c.lane, c.start_ticks, c.notes.iter().map(|n| (n.start, n.len, n.pitch)).collect())).collect(),
        })
    }
}

/// What must come back: the console; each part's name, role, sound (its
/// voice, also with no voice type), voice type, channel, controls and
/// instrument; the notes.
type PartLook = (String, Option<Role>, VoiceKind, Option<VoiceKind>, Option<usize>, ui::state::TrackParams, String);
/// A clip: its track, start, and notes (start, length, pitch).
type ClipLook = (usize, u32, Vec<(u32, u32, u8)>);
#[derive(Debug, PartialEq)]
struct Look {
    target: Target,
    parts: Vec<PartLook>,
    notes: Vec<ClipLook>,
}

/// Every choice of the screen, empty and with a note on each part.
#[test]
fn every_new_project_saves_and_reopens_as_it_was() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut failed = Vec::new();
    for c in Choice::ALL {
        for notes in [false, true] {
            let name = format!("{}{}", c.key(), if notes { "_notes" } else { "_empty" });
            let mut app = App::new(c.key());
            app.send(AppEvent::Run(Action::New));
            app.send(AppEvent::OpenModal(Modal::NewProject(c)));
            app.send(AppEvent::NewProjectCreate);
            assert_eq!(app.s.target.get_untracked(), c.target(), "{name}: created");
            if notes {
                app.a_note_on_each_part();
            }
            let before = app.project();
            app.save_and_reopen(&name);
            let after = app.project();
            if after != before {
                failed.push(format!("{name}:\n  saved    {before:?}\n  reopened {after:?}"));
            }
        }
    }
    assert!(failed.is_empty(), "these new projects don't reopen as they were:\n{}", failed.join("\n"));
}

/// Start from a MIDI file (each console): saved, it reopens as it was.
#[test]
fn a_project_started_from_a_midi_file_saves_and_reopens() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!("cartwave-new-project-reopen-{}.mid", std::process::id()));
    let notes: Vec<(u32, u32, u8)> = (0..8).map(|i| (0, 240, 60 + i as u8)).collect();
    let bytes = common::smf(1, 480, &[common::trk(&[(0, common::tempo(120.0))]), common::trk(&common::melody(0, &notes))]);
    std::fs::write(&path, bytes).unwrap();
    for c in Choice::ALL {
        let mut app = App::new(c.key());
        app.send(AppEvent::Run(Action::New));
        app.send(AppEvent::NewProjectFromMidi(path.clone()));
        assert_eq!(app.s.target.get_untracked(), c.target(), "{c:?}: the chosen console");
        let before = app.project();
        assert!(!before.notes.is_empty(), "{c:?}: the MIDI file's notes");
        app.save_and_reopen(&format!("midi_{}", c.key()));
        assert_eq!(app.project(), before, "{c:?}: started from a MIDI file, reopened");
    }
    let _ = std::fs::remove_file(&path);
}

/// A Just music file as today's main saves it (the save path is unchanged:
/// each part's controls are its sound's, Drums the noise's) opens, and each
/// part plays the sound it was saved with.
#[test]
fn a_just_music_file_saved_before_the_fix_opens() {
    let p = np::project(Choice::JustMusic);
    let text = ui::file::to_string(&p);
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert!(v["tracks"][3]["params"].get("noise_mode").is_some() && v["tracks"][3].get("voice").is_none(), "Drums: no voice type, the noise's controls (the file main writes)");
    let back = ui::file::from_str(&text).unwrap_or_else(|e| panic!("the file opens: {e}"));
    let voices = |p: &ui::file::Project| p.arrangement.lanes.iter().map(|l| (l.voice, l.voiceless, l.params)).collect::<Vec<_>>();
    assert_eq!(voices(&back), voices(&p), "each part: its sound, no voice type, its controls");
    assert_eq!(ui::file::to_string(&back), text, "saved again, the same file");
}
