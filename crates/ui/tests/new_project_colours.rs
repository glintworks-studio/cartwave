//! One colour set for the parts (the owner, d-2026-12-08-2): a part's colour
//! in the new-project screen's list is the colour its track and its clips
//! get in the created project, for each choice, and the set is the spec's
//! (§1's table; Harmony and Pad, left open there, are palette colours). Also
//! Start from a MIDI file: the imported tracks take their parts' role
//! colours (the import's rule, SN3). The whole app runs without a window, as in `new_project.rs`.

mod common;

use std::sync::{Mutex, Once};

use ui::new_project::{self as np, Choice};
use ui::parts::Role;
use ui::shortcuts::Action;
use ui::state::{rgb_hex, TimeSel, PALETTE, TICKS_PER_BAR};
use ui::theme::tokens;
use ui::views::modal::Modal;
use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;

static ONE: Mutex<()> = Mutex::new(());

fn data_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("cartwave-np-colours-{}", std::process::id()))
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

    fn send(&mut self, e: AppEvent) {
        self.cx.context().with_current(Entity::root(), |cx| cx.emit(e));
        for _ in 0..3 {
            self.ev.flush_events(self.cx.context(), |_| {});
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
        }
    }

    /// The list's swatches, top to bottom, as drawn (0xRRGGBB).
    fn swatches(&mut self) -> Vec<u32> {
        let ids = EventContext::new(self.cx.context()).get_entities_by_class("np-swatch");
        let mut v: Vec<(f32, u32)> = ids
            .into_iter()
            .map(|e| {
                let c = EventContext::new(self.cx.context()).with_current(e, |ecx| ecx.background_color());
                (self.cx.cache().get_bounds(e).y, (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32)
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().map(|x| x.1).collect()
    }

    /// Each track's colour and the colour each of its clips shows (its own,
    /// else its track's, as the arrangement draws it).
    fn tracks_and_clips(&self) -> Vec<(String, u32, Vec<u32>)> {
        self.s.arrangement.with_untracked(|a| {
            a.lanes
                .iter()
                .enumerate()
                .map(|(i, l)| (l.name.clone(), rgb_hex(l.color), a.clips.iter().filter(|c| c.lane == i).map(|c| rgb_hex(c.color.unwrap_or(l.color))).collect()))
                .collect()
        })
    }
}

/// The spec's set (§1's table), by role.
fn spec(r: Role) -> u32 {
    let palette = |n: &str| PALETTE.iter().find(|p| p.0 == n).unwrap().1;
    match r {
        Role::Melody => 0x4FA8E0, // Sky, NEW_PULSE
        Role::Harmony => palette("Mint"),
        Role::Bass => rgb_hex(tokens::LANE_TRI),
        Role::Drums => rgb_hex(tokens::LANE_NOISE),
        Role::Samples => rgb_hex(tokens::LANE_DPCM),
        Role::Lead2 => rgb_hex(tokens::LANE_VRC6_PULSE),
        Role::Pad => palette("Violet"),
        Role::Brass => rgb_hex(tokens::LANE_VRC6_SAW),
        Role::Part => unreachable!(),
    }
}

#[test]
fn each_part_has_one_colour_in_the_list_on_its_track_and_on_its_clips() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    for c in Choice::ALL {
        let mut app = App::new(c.key());
        app.send(AppEvent::Run(Action::New));
        assert_eq!(app.s.modal.get_untracked(), Some(Modal::NewProject(c)));
        let list = app.swatches();
        let parts = np::parts(c);
        assert_eq!(list.len(), parts.len(), "{c:?}: one swatch per part");
        for (p, &shown) in parts.iter().zip(&list) {
            assert_eq!(shown, spec(p.role), "{c:?} {}: the list shows the spec's colour", p.role.name());
        }

        app.send(AppEvent::NewProjectCreate);
        // A clip on every track: a time selection over them, Create ▸ MIDI Clip.
        let n = app.s.arrangement.with_untracked(|a| a.lanes.len());
        app.s.time_sel.set(Some(TimeSel { start: 0, end: TICKS_PER_BAR, lane0: 0, lane1: n - 1 }));
        app.send(AppEvent::Run(Action::InsertClip));
        let song = app.tracks_and_clips();
        assert_eq!(song.len(), list.len(), "{c:?}");
        for ((p, &shown), (name, track, clips)) in parts.iter().zip(&list).zip(&song) {
            assert_eq!(name, p.role.name());
            assert_eq!(*track, shown, "{c:?} {name}: the track's colour is the list's");
            assert_eq!(clips.len(), 1, "{c:?} {name}: one clip");
            assert!(clips.iter().all(|k| *k == shown), "{c:?} {name}: its clip's colour is the list's");
        }
    }
}

#[test]
fn the_set_is_the_spec_s_and_no_two_starting_parts_share_a_colour() {
    let all: Vec<u32> = np::parts(Choice::NesExtra).iter().map(|p| rgb_hex(p.colour())).collect();
    for p in np::parts(Choice::NesExtra) {
        assert_eq!(p.role.colour().map(rgb_hex), Some(spec(p.role)), "{}", p.role.name());
    }
    let mut d = all.clone();
    d.sort_unstable();
    d.dedup();
    assert_eq!(d.len(), all.len(), "eight parts, eight colours");
    assert_eq!(Role::Part.colour(), None, "a part with no role: the automatic colours");
}

#[test]
fn start_from_a_midi_file_colours_each_track_as_its_voice_s_part() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let path = data_dir().with_extension("mid");
    let notes: Vec<(u32, u32, u8)> = (0..8).map(|i| (0, 240, 60 + i as u8)).collect();
    let bass: Vec<(u32, u32, u8)> = (0..8).map(|i| (0, 240, 36 + i as u8)).collect();
    let bytes = common::smf(1, 480, &[common::trk(&[(0, common::tempo(120.0))]), common::trk(&common::melody(0, &notes)), common::trk(&common::melody(1, &bass))]);
    std::fs::write(&path, bytes).unwrap();
    for c in [Choice::Nes, Choice::NesExtra] {
        let mut app = App::new(c.key());
        app.send(AppEvent::Run(Action::New));
        app.send(AppEvent::NewProjectFromMidi(path.clone()));
        let song = app.tracks_and_clips();
        // The import's rule (SN3, d-2026-12-08-3): a track per part of the
        // file, the higher part the Melody, the lower the Bass.
        let roles: Vec<Option<Role>> = app.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.role).collect());
        assert_eq!(song.len(), 2, "{c:?}: a track per part of the file");
        assert_eq!(roles, [Some(Role::Melody), Some(Role::Bass)], "{c:?}: the parts' roles");
        assert!(song.iter().map(|t| t.2.len()).sum::<usize>() >= 2, "{c:?}: the lead and the bass arrive");
        for ((name, track, clips), role) in song.iter().zip(roles.iter().flatten()) {
            assert_eq!(*track, spec(*role), "{c:?} {name}: the colour of {}, its part's role", role.name());
            assert_eq!(*track, rgb_hex(role.colour().unwrap()), "{c:?} {name}: Role::colour()");
            assert!(clips.iter().all(|k| k == track), "{c:?} {name}: its clips show its colour");
        }
    }
    let _ = std::fs::remove_file(&path);
}
