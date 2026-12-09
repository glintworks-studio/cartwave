//! New project: "What's it for?" (Studio | NES spec §1, SN2; closes T86).
//! Each choice's parts, voices and sounds; File ▸ New and the first start
//! open the screen; Create, Enter, Cancel, Esc, Start from a MIDI file and
//! Open an example song; the console read-only in Project Settings. The
//! whole app runs without a window, as in `fix_list_owner_changes.rs`.

mod common;

use std::sync::{Mutex, Once};

use chip::voice::VoiceKind;
use ui::new_project::{self as np, Choice};
use ui::parts::Role;
use ui::shortcuts::Action;
use ui::state::Target;
use ui::views::modal::Modal;
use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;

const W: f32 = 1600.0;
const H: f32 = 900.0;

/// One app at a time: they share the data folder (and its settings file).
static ONE: Mutex<()> = Mutex::new(());

fn data_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("cartwave-new-project-{}", std::process::id()))
}

/// A part as the app has it: name, role, voice type, channel, sound.
type Part = (String, Option<Role>, Option<VoiceKind>, Option<usize>, String);

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
}

impl App {
    /// The app as it starts, with `remembered` as the screen's last choice
    /// (`None`: no settings file at all, a first start).
    fn new(remembered: Option<&str>) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            std::env::set_var("CARTWAVE_DATA_DIR", data_dir());
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let dir = data_dir();
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(k) = remembered {
            std::fs::write(dir.join("settings.json"), format!("{{ \"new_project\": \"{k}\" }}")).unwrap();
        }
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

    fn click(&mut self, (x, y): (f32, f32)) {
        for e in [WindowEvent::MouseDown(MouseButton::Left), WindowEvent::MouseUp(MouseButton::Left)] {
            self.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x, y));
            self.cx.emit_window_event(Entity::root(), e);
            self.frame();
        }
    }

    /// A key pressed and released, as the window sends it (to the focus).
    fn key(&mut self, code: Code) {
        for e in [WindowEvent::KeyDown(code, None), WindowEvent::KeyUp(code, None)] {
            self.cx.emit_window_event(Entity::root(), e);
            self.frame();
        }
    }

    /// Every button in the tree, with its centre.
    fn buttons(&mut self) -> Vec<(Entity, (f32, f32))> {
        let cx = self.cx.context();
        let all: Vec<Entity> = (&cx.tree).into_iter().collect();
        let ecx = EventContext::new(cx);
        let ids: Vec<Entity> = all.into_iter().filter(|e| ecx.get_view_with::<Button>(*e).is_some()).collect();
        ids.into_iter()
            .map(|e| {
                let b = self.cx.cache().get_bounds(e);
                (e, (b.x + b.w * 0.5, b.y + b.h * 0.5))
            })
            .collect()
    }

    fn modal(&self) -> Option<Modal> {
        self.s.modal.get_untracked()
    }

    /// Each part: name, role, voice type, channel, Studio only, sound.
    fn parts(&self) -> Vec<Part> {
        self.s.arrangement.with_untracked(|a| {
            a.lanes.iter().enumerate().map(|(i, l)| (l.name.clone(), l.role, l.voice_type(), l.channel, a.instruments.lane(i).map(|x| x.name.clone()).unwrap_or_default())).collect()
        })
    }

    fn clips(&self) -> usize {
        self.s.arrangement.with_untracked(|a| a.clips.len())
    }
}

fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

const FIVE: [&str; 5] = ["Melody", "Harmony", "Bass", "Drums", "Samples"];
const EIGHT: [&str; 8] = ["Melody", "Harmony", "Bass", "Drums", "Samples", "Lead 2", "Pad", "Brass"];

// ── The parts of each choice (the model) ──

#[test]
fn nes_makes_five_parts_one_on_each_voice() {
    let p = np::project(Choice::Nes);
    assert_eq!(p.target, Target::Nes2A03);
    let a = &p.arrangement;
    assert_eq!(a.lanes.iter().map(|l| l.name.clone()).collect::<Vec<_>>(), names(&FIVE));
    assert_eq!(a.lanes.iter().map(|l| l.role).collect::<Vec<_>>(), [Role::Melody, Role::Harmony, Role::Bass, Role::Drums, Role::Samples].map(Some));
    assert_eq!(a.lanes.iter().map(|l| l.channel).collect::<Vec<_>>(), [0, 1, 2, 3, 4].map(Some), "Pulse 1, Pulse 2, Triangle, Noise, Samples");
    assert_eq!(a.lanes.iter().map(|l| l.voice_type()).collect::<Vec<_>>(), [VoiceKind::Pulse, VoiceKind::Pulse, VoiceKind::Triangle, VoiceKind::Noise, VoiceKind::Dpcm].map(Some));
    assert!(a.clips.is_empty(), "a new project has no clips");
    let b = ui::tracks::budget(a, p.target);
    assert!(!b.over() && b.stray == 0, "every part on a free voice of the NES: {}", b.text(false));
}

#[test]
fn the_extra_chip_adds_lead_2_pad_and_brass() {
    let p = np::project(Choice::NesExtra);
    assert_eq!(p.target, Target::FamicomVrc6);
    let a = &p.arrangement;
    assert_eq!(a.lanes.iter().map(|l| l.name.clone()).collect::<Vec<_>>(), names(&EIGHT));
    assert_eq!(a.lanes.iter().map(|l| l.channel).collect::<Vec<_>>(), (0..8).map(Some).collect::<Vec<_>>(), "the five, then Extra pulse 1, Extra pulse 2, Saw");
    assert_eq!(a.lanes[5..].iter().map(|l| (l.role, l.voice_type())).collect::<Vec<_>>(), [(Role::Lead2, VoiceKind::Vrc6Pulse), (Role::Pad, VoiceKind::Vrc6Pulse), (Role::Brass, VoiceKind::Saw)].map(|(r, k)| (Some(r), Some(k))));
    let b = ui::tracks::budget(a, p.target);
    assert!(!b.over() && b.stray == 0, "{}", b.text(false));
}

#[test]
fn just_music_makes_the_five_with_no_voices() {
    let p = np::project(Choice::JustMusic);
    assert_eq!(p.target, Target::None, "no console");
    let a = &p.arrangement;
    assert_eq!(a.lanes.iter().map(|l| l.name.clone()).collect::<Vec<_>>(), names(&FIVE));
    for l in &a.lanes {
        assert!(l.voiceless && l.voice_type().is_none() && l.channel.is_none(), "{}: no voice (Studio only)", l.name);
        assert!(l.role.is_some(), "{}: named by its role", l.name);
    }
}

#[test]
fn each_part_starts_with_a_sound_of_the_bank_that_fits_its_voice() {
    for c in Choice::ALL {
        let p = np::project(c);
        for (i, (l, spec)) in p.arrangement.lanes.iter().zip(np::parts(c)).enumerate() {
            let inst = p.arrangement.instruments.lane(i).expect("an instrument");
            assert_eq!(inst.name, spec.sound, "{c:?} {}", l.name);
            let pr = chip::presets::find(spec.sound).unwrap_or_else(|| panic!("{} is in the bank", spec.sound));
            assert!(pr.kinds & kind_bit(spec.kind) != 0, "{} plays on {:?}", spec.sound, spec.kind);
            assert_eq!(l.color, spec.colour(), "{c:?} {}: its colour", l.name);
        }
    }
    // The spec's table (§1): the bank's sounds, Mika's pick later.
    let sounds: Vec<&str> = np::parts(Choice::NesExtra).iter().map(|p| p.sound).collect();
    assert_eq!(sounds, ["Square Lead", "Clarinet", "Triangle Bass", "Standard Kit", "Sample Kit", "Bright Lead", "String Pad", "Brass"]);
}

fn kind_bit(k: VoiceKind) -> u8 {
    use chip::presets::*;
    match k {
        VoiceKind::Pulse => K_PULSE,
        VoiceKind::Triangle => K_TRI,
        VoiceKind::Noise => K_NOISE,
        VoiceKind::Dpcm => K_DMC,
        VoiceKind::Vrc6Pulse => K_VPULSE,
        VoiceKind::Saw => K_SAW,
    }
}

#[test]
fn the_screens_words_and_voice_names_are_the_specs() {
    assert_eq!(Choice::ALL.map(|c| c.title()), ["Just music", "NES", "NES with an extra sound chip"]);
    assert_eq!((0..8).map(np::voice_name).collect::<Vec<_>>(), ["Pulse 1", "Pulse 2", "Triangle", "Noise", "Samples", "Extra pulse 1", "Extra pulse 2", "Saw"]);
    assert_eq!(np::TITLE, "New project: what's it for?");
    assert!(!Choice::ALL.iter().any(|c| ["Genesis", "Game Boy", "SNES", "VRC6", "2A03"].iter().any(|w| c.title().contains(w) || c.says().contains(w))), "no console that doesn't exist, no chip code names");
    for c in Choice::ALL {
        assert_eq!(Choice::of_key(c.key()), c);
    }
    assert_eq!(Choice::of_key(""), Choice::Nes, "NES by default");
    assert_eq!(Choice::of_key("genesis"), Choice::Nes);
}

// ── The screen in the app ──

#[test]
fn file_new_opens_the_screen_on_the_last_choice_and_create_makes_its_parts() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::new(Some(""));
    assert_eq!(app.modal(), None, "not a first start: the song, no screen");
    let song = app.clips();
    assert!(song > 0);
    app.send(AppEvent::Run(Action::New));
    assert_eq!(app.modal(), Some(Modal::NewProject(Choice::Nes)), "NES by default");
    assert_eq!(app.clips(), song, "the song stays until Create");
    // Choosing "NES with an extra sound chip" with the mouse: the second button of the screen's three choices.
    let before = app.buttons();
    app.send(AppEvent::OpenModal(Modal::NewProject(Choice::NesExtra)));
    assert_eq!(app.buttons().len(), before.len(), "the screen rebuilt with the same buttons");
    app.send(AppEvent::NewProjectCreate);
    assert_eq!(app.modal(), None);
    assert_eq!(app.s.target.get_untracked(), Target::FamicomVrc6);
    assert_eq!(app.parts().iter().map(|p| p.0.clone()).collect::<Vec<_>>(), names(&EIGHT));
    assert_eq!(app.clips(), 0);
    assert!(app.s.file_path.get_untracked().is_empty(), "untitled");
    assert!(!app.s.dirty.get_untracked(), "nothing to save yet");
    // Remembered: the next File ▸ New opens on it.
    app.send(AppEvent::Run(Action::New));
    assert_eq!(app.modal(), Some(Modal::NewProject(Choice::NesExtra)));
    let st: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(data_dir().join("settings.json")).unwrap()).unwrap();
    assert_eq!(st["new_project"], "nes_extra", "the choice is kept in the settings");
}

#[test]
fn enter_creates_and_esc_cancels_keeping_the_song() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::new(Some("just_music"));
    let song = app.clips();
    app.send(AppEvent::Run(Action::New));
    assert_eq!(app.modal(), Some(Modal::NewProject(Choice::JustMusic)));
    app.key(Code::Escape);
    assert_eq!(app.modal(), None, "Esc closes the screen");
    assert_eq!(app.clips(), song, "Cancel keeps the song");
    app.send(AppEvent::Run(Action::New));
    app.send(AppEvent::NewProjectCancel);
    assert_eq!((app.modal(), app.clips()), (None, song), "Cancel keeps the song");
    app.send(AppEvent::Run(Action::New));
    app.key(Code::Enter);
    assert_eq!(app.modal(), None, "Enter presses Create");
    assert_eq!(app.s.target.get_untracked(), Target::None);
    let parts = app.parts();
    assert_eq!(parts.iter().map(|p| p.0.clone()).collect::<Vec<_>>(), names(&FIVE));
    assert!(parts.iter().all(|p| p.2.is_none() && p.3.is_none()), "Just music: no voices {parts:?}");
}

#[test]
fn a_click_on_the_dimmed_window_is_no_cancel() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::new(Some("nes"));
    app.send(AppEvent::Run(Action::New));
    app.click((8.0, H - 8.0));
    assert_eq!(app.modal(), Some(Modal::NewProject(Choice::Nes)));
}

#[test]
fn the_first_start_opens_the_screen_and_cancel_opens_an_empty_nes_project() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::new(None);
    assert!(ui::file::first_start(), "no settings file yet");
    app.send(AppEvent::FirstStart);
    assert_eq!(app.modal(), Some(Modal::NewProject(Choice::Nes)));
    app.send(AppEvent::DialogAction(Action::CloseDialog));
    assert_eq!(app.modal(), None);
    assert_eq!(app.s.target.get_untracked(), Target::Nes2A03, "an empty NES project");
    assert_eq!(app.parts().iter().map(|p| (p.0.clone(), p.3)).collect::<Vec<_>>(), FIVE.iter().zip(0..).map(|(n, c)| (n.to_string(), Some(c))).collect::<Vec<_>>());
    assert_eq!(app.clips(), 0);
    assert!(!ui::file::first_start(), "the settings file exists now: the next start is no first start");
}

#[test]
fn the_first_start_screen_creates_the_chosen_project() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::new(None);
    app.send(AppEvent::FirstStart);
    app.send(AppEvent::OpenModal(Modal::NewProject(Choice::JustMusic)));
    app.send(AppEvent::NewProjectCreate);
    assert_eq!(app.s.target.get_untracked(), Target::None);
    assert_eq!(app.parts().len(), 5);
}

#[test]
fn open_an_example_song() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::new(Some("nes"));
    app.send(AppEvent::Run(Action::New));
    app.send(AppEvent::NewProjectCreate);
    assert_eq!(app.clips(), 0);
    app.send(AppEvent::Run(Action::New));
    app.send(AppEvent::NewProjectExample);
    assert_eq!(app.modal(), None);
    assert!(app.clips() > 0, "the example song has clips");
    assert_eq!(app.s.arrangement.with_untracked(|a| a.clips.len()), ui::mock::demo_arrangement().clips.len());
    assert!(app.s.file_path.get_untracked().is_empty(), "untitled: saving it asks where");
}

#[test]
fn start_from_a_midi_file_imports_it_under_the_chosen_console() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = data_dir().with_extension("mid");
    // Eight notes one after another (deltas: none between them).
    let notes: Vec<(u32, u32, u8)> = (0..8).map(|i| (0, 240, 60 + i as u8)).collect();
    let bytes = common::smf(1, 480, &[common::trk(&[(0, common::tempo(120.0))]), common::trk(&common::melody(0, &notes))]);
    std::fs::write(&path, bytes).unwrap();
    for (c, target) in [(Choice::Nes, Target::Nes2A03), (Choice::JustMusic, Target::None)] {
        let mut app = App::new(Some(c.key()));
        app.send(AppEvent::Run(Action::New));
        app.send(AppEvent::NewProjectFromMidi(path.clone()));
        assert_eq!(app.modal(), None);
        assert_eq!(app.s.target.get_untracked(), target, "{c:?}: the chosen console");
        let n: usize = app.s.arrangement.with_untracked(|a| a.clips.iter().map(|c| c.notes.len()).sum());
        assert_eq!(n, 8, "{c:?}: every note of the file");
        if target == Target::None {
            assert!(app.parts().iter().all(|p| p.3.is_none()), "no console: no part on a channel");
        }
    }
    let _ = std::fs::remove_file(&path);
}

#[test]
fn project_settings_shows_the_console_and_nothing_there_changes_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = App::new(Some("nes"));
    app.send(AppEvent::Run(Action::New));
    app.send(AppEvent::NewProjectCreate);
    assert_eq!(app.s.target.get_untracked(), Target::Nes2A03);
    let outside: Vec<Entity> = app.buttons().into_iter().map(|(e, _)| e).collect();
    app.send(AppEvent::OpenModal(Modal::ProjectSettings));
    let n = app.buttons().into_iter().filter(|(e, _)| !outside.contains(e)).count();
    assert!(n > 0);
    // Press every button of the panel in turn (it may close the panel: open it again).
    for i in 0..n {
        app.send(AppEvent::OpenModal(Modal::ProjectSettings));
        app.cx.needs_refresh(Entity::root());
        app.frame();
        let ours: Vec<(f32, f32)> = app.buttons().into_iter().filter(|(e, _)| !outside.contains(e)).map(|(_, c)| c).collect();
        app.click(ours[i]);
        assert_eq!(app.s.target.get_untracked(), Target::Nes2A03, "Project Settings' button {i} changed the console");
    }
    assert_eq!(np::console_name(Target::Nes2A03), "NES");
    assert_eq!(np::console_name(Target::FamicomVrc6), "NES with an extra sound chip");
}
