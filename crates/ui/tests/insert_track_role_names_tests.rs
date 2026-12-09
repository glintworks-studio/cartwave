//! IN1 (d-2026-12-09b-6): Insert Track names a new part by its role, never
//! by its voice ("Pulse 1" beside a Melody on Pulse 1). On a voice: that
//! voice's role (spec §3 rule 2 backwards); with no free voice (Studio only):
//! the role its type suggests. A name the project has gets a number
//! ("Melody 2").

use chip::voice::VoiceKind;
use ui::menus::Cmd;
use ui::parts::Role;
use ui::shortcuts::Action;
use ui::state::{Arrangement, MenuAction, Target};
use ui::theme::tokens::Rgba;
use ui::{AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

const C: Rgba = Rgba::hex(0x123456);

#[test]
fn a_studio_only_part_is_named_by_its_types_role_numbered() {
    // The legacy layout: every voice taken, parts named by role.
    let mut a = Arrangement::empty();
    let i = a.insert_track_on(Target::FamicomVrc6, 1, VoiceKind::Pulse, C);
    assert_eq!((a.lanes[i].name.as_str(), a.lanes[i].channel), ("Melody 2", None));
    let j = a.insert_track_on(Target::FamicomVrc6, 2, VoiceKind::Pulse, C);
    assert_eq!(a.lanes[j].name, "Melody 3");
    let k = a.insert_track_on(Target::FamicomVrc6, 0, VoiceKind::Saw, C);
    assert_eq!(a.lanes[k].name, "Brass 2");
    for (kind, want) in [(VoiceKind::Triangle, "Bass 2"), (VoiceKind::Noise, "Drums 2"), (VoiceKind::Dpcm, "Samples 2"), (VoiceKind::Vrc6Pulse, "Lead 2 2")] {
        let n = a.lanes.len();
        let x = a.insert_track_on(Target::FamicomVrc6, n, kind, C);
        assert_eq!(a.lanes[x].name, want, "{kind:?}");
    }
    assert!(a.lanes.iter().all(|l| !l.name.starts_with("Pulse") && !l.name.starts_with("Saw")), "no voice names");
}

#[test]
fn a_part_on_a_free_voice_is_named_by_that_voices_role() {
    let mut a = Arrangement::empty();
    // Free Pulse 2 and Saw: their parts go, so the role's word is free too.
    a.delete_track(7);
    a.delete_track(1);
    let n = a.lanes.len();
    let i = a.insert_track_on(Target::FamicomVrc6, n, VoiceKind::Pulse, C);
    assert_eq!((a.lanes[i].name.as_str(), a.lanes[i].channel), ("Harmony", Some(1)));
    let j = a.insert_track_on(Target::FamicomVrc6, a.lanes.len(), VoiceKind::Saw, C);
    assert_eq!((a.lanes[j].name.as_str(), a.lanes[j].channel), ("Brass", Some(7)));
    // A part keeps "Harmony" on Studio: the new one on Pulse 2 is Harmony 2.
    let mut b = Arrangement::empty();
    b.make_studio(1);
    let x = b.insert_track_on(Target::Nes2A03, 2, VoiceKind::Pulse, C);
    assert_eq!((b.lanes[x].name.as_str(), b.lanes[x].channel), ("Harmony 2", Some(1)));
    // The NES has no saw: Studio only, named as the type's role.
    let y = b.insert_track_on(Target::Nes2A03, 3, VoiceKind::Saw, C);
    assert_eq!((b.lanes[y].name.as_str(), b.lanes[y].channel), ("Brass 2", None));
}

#[test]
fn the_role_of_each_type() {
    use ui::voices::role_of_kind;
    let want = [Role::Melody, Role::Bass, Role::Drums, Role::Samples, Role::Lead2, Role::Brass];
    assert_eq!(VoiceKind::ALL.map(role_of_kind), want);
}

#[test]
fn role_name_skips_taken_numbers_and_ignores_the_part_itself() {
    let mut a = Arrangement::empty();
    a.lanes[1].name = "Melody 2".into();
    assert_eq!(a.role_name(Role::Melody, 99), "Melody 3");
    assert_eq!(a.role_name(Role::Melody, 0), "Melody", "the part's own name doesn't count");
    assert_eq!(a.role_name(Role::Part, 99), "Part");
}

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
}

impl App {
    fn new() -> App {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("insert_track_role_names");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.json"), "{ \"new_project\": \"nes\" }").unwrap();
        std::env::set_var("CARTWAVE_DATA_DIR", &dir);
        std::env::set_var("CARTWAVE_AUDIO", "0");
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        App { cx, ev: EventManager::new(), s }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
    }

    fn names(&self) -> Vec<String> {
        self.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.name.clone()).collect())
    }
}

/// The person's path: File ▸ New (NES), Create ▸ Insert Track, Ctrl+Shift+T.
#[test]
fn insert_track_in_a_new_nes_project_names_parts_by_role() {
    let mut app = App::new();
    app.send(AppEvent::Tick);
    app.send(AppEvent::Run(Action::New));
    app.send(AppEvent::NewProjectCreate);
    assert_eq!(app.names(), ["Melody", "Harmony", "Bass", "Drums", "Samples"]);
    // Harmony to Studio frees Pulse 2.
    app.send(AppEvent::Menu(MenuAction::SetChannel(1, None)));
    app.send(AppEvent::SelectTrack(4, ui::edit::TrackPick::Only));
    app.send(AppEvent::MenuCmd(Cmd::InsertTrackKind(0)));
    app.send(AppEvent::Run(Action::InsertTrack));
    app.send(AppEvent::MenuCmd(Cmd::InsertTrackKind(5)));
    let n = app.names();
    assert_eq!(n[5..], ["Harmony 2", "Melody 2", "Brass"], "on Pulse 2; Studio only pulse; Studio only saw: {n:?}");
    let chans: Vec<Option<usize>> = app.s.arrangement.with_untracked(|a| a.lanes[5..].iter().map(|l| l.channel).collect());
    assert_eq!(chans, [Some(1), None, None]);
}
