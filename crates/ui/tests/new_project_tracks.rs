//! After File ▸ New, a person changes the parts as before the new-project
//! screen: the track header's channel menu (Studio, a free voice) and
//! Create ▸ Insert Track (the first free voice of its type, else a studio
//! track). The end-to-end tests now start from the screen's parts (SN2), so
//! this covers the channel menu and Insert Track on a new project. The app
//! runs without a window, as in `end_to_end.rs`.

use chip::voice::VoiceKind;
use ui::menus::Cmd;
use ui::shortcuts::Action;
use ui::state::{MenuAction, Target};
use ui::{AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
}

impl App {
    fn new() -> App {
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("new_project_tracks");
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

    /// Each track: name, voice type, channel.
    fn tracks(&self) -> Vec<(String, VoiceKind, Option<usize>)> {
        self.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| (l.name.clone(), l.voice, l.channel)).collect())
    }

    /// Selects the last track, then Create ▸ Insert Track of `k` (below it).
    fn insert_below_last(&mut self, k: VoiceKind) {
        let last = self.tracks().len() - 1;
        self.send(AppEvent::SelectTrack(last, ui::edit::TrackPick::Only));
        let ki = VoiceKind::ALL.iter().position(|x| *x == k).unwrap() as u8;
        self.send(AppEvent::MenuCmd(Cmd::InsertTrackKind(ki)));
    }
}

#[test]
fn after_file_new_the_channel_menu_and_insert_track_work_on_the_new_parts() {
    let mut app = App::new();
    app.send(AppEvent::Tick);
    app.send(AppEvent::Run(Action::New));
    app.send(AppEvent::NewProjectCreate);
    assert_eq!(app.s.target.get_untracked(), Target::Nes2A03);
    let chans = |app: &App| app.tracks().iter().map(|t| t.2).collect::<Vec<_>>();
    assert_eq!(chans(&app), [0, 1, 2, 3, 4].map(Some), "the five parts on the NES's voices");

    // Channel menu: Harmony to Studio frees Pulse 2.
    app.send(AppEvent::Menu(MenuAction::SetChannel(1, None)));
    assert_eq!(app.tracks()[1].2, None, "Harmony is a studio track");

    // Insert Track (Pulse) takes the free Pulse 2; the next one finds none.
    app.insert_below_last(VoiceKind::Pulse);
    app.insert_below_last(VoiceKind::Pulse);
    let t = app.tracks();
    assert_eq!(t.len(), 7);
    assert_eq!((t[5].1, t[5].2), (VoiceKind::Pulse, Some(1)), "the first inserted pulse track is on the free Pulse 2");
    assert_eq!((t[6].1, t[6].2), (VoiceKind::Pulse, None), "no free pulse voice: a studio track");

    // Channel menu: a voice owned by another track is not taken.
    app.send(AppEvent::Menu(MenuAction::SetChannel(1, Some(1))));
    assert_eq!(app.tracks()[1].2, None, "Pulse 2 is the inserted track's");
    // Move that one to Studio, then Harmony back on Pulse 2.
    app.send(AppEvent::Menu(MenuAction::SetChannel(5, None)));
    app.send(AppEvent::Menu(MenuAction::SetChannel(1, Some(1))));
    let t = app.tracks();
    assert_eq!(t.iter().map(|x| x.0.as_str()).take(5).collect::<Vec<_>>(), ["Melody", "Harmony", "Bass", "Drums", "Samples"]);
    assert_eq!(chans(&app), [Some(0), Some(1), Some(2), Some(3), Some(4), None, None]);
    let a = app.s.arrangement.with_untracked(|a| a.clone());
    let b = ui::tracks::budget(&a, Target::Nes2A03);
    assert!(!b.over() && b.stray == 0, "{}", b.text(false));
}
