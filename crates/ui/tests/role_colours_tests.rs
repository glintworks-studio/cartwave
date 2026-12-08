//! Role colours beyond the new project (the owner, d-2026-12-08-14): a MIDI
//! import into an existing song gives its new tracks their role's colour
//! (`Role::colour()`, and their clips show it); Insert Track onto a free voice
//! gives the track that voice's role and colour; Settings' automatic colours
//! are only for tracks with no role; and a colour picked by hand is never
//! overwritten (nothing recolours a track that was already there). The app
//! runs without a window, as in `new_project_tracks.rs`.

use std::sync::Mutex;

use chip::voice::VoiceKind;
use ui::menus::Cmd;
use ui::midi_tracks::{self, Target as Where};
use ui::parts::Role;
use ui::shortcuts::Action;
use ui::state::{rgb_hex, MenuAction, Target};
use ui::theme::tokens::Rgba;
use ui::voices::{self, Assignment};
use ui::{AppEvent, AppState, Signals};
use vizia::events::EventManager;
use vizia::prelude::*;

static ONE: Mutex<()> = Mutex::new(());

/// A track: name, role, channel, colour, and the colours its clips show.
type Track = (String, Option<Role>, Option<usize>, u32, Vec<u32>);

/// Coral, from the Colour ▸ grid: a colour the automatic scheme also uses.
const HAND: u32 = 0xE0705A;

fn dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("role_colours_tests")
}

fn var(mut v: u32) -> Vec<u8> {
    let mut out = vec![(v & 0x7F) as u8];
    v >>= 7;
    while v > 0 {
        out.insert(0, (v & 0x7F) as u8 | 0x80);
        v >>= 7;
    }
    out
}

/// A format 1 file at 96 PPQ: (name, channel, one-beat notes cycling pitches).
fn smf(tracks: &[(&str, u8, u32, &[u8])]) -> Vec<u8> {
    let mut f = b"MThd".to_vec();
    f.extend(6u32.to_be_bytes());
    f.extend(1u16.to_be_bytes());
    f.extend((tracks.len() as u16).to_be_bytes());
    f.extend(96u16.to_be_bytes());
    for (name, ch, n, pitches) in tracks {
        let mut ev = vec![0x00, 0xFF, 0x03, name.len() as u8];
        ev.extend(name.as_bytes());
        for i in 0..*n {
            let p = pitches[i as usize % pitches.len()];
            ev.extend(var(0));
            ev.extend([0x90 | ch, p, 100]);
            ev.extend(var(96));
            ev.extend([0x80 | ch, p, 0]);
        }
        ev.extend([0x00, 0xFF, 0x2F, 0x00]);
        f.extend(b"MTrk");
        f.extend((ev.len() as u32).to_be_bytes());
        f.extend(ev);
    }
    f
}

fn two_parts() -> Vec<u8> {
    smf(&[("Tune", 0, 16, &[72, 74, 76, 79]), ("Low", 1, 8, &[36, 43])])
}

struct App {
    cx: Context,
    ev: EventManager,
    s: Signals,
}

impl App {
    /// A new NES project (the screen's five parts), with `mid` as the file
    /// File ▸ Import ▸ MIDI File… picks.
    fn nes(mid: &std::path::Path) -> App {
        let d = dir();
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("settings.json"), "{ \"new_project\": \"nes\" }").unwrap();
        std::env::set_var("CARTWAVE_DATA_DIR", &d);
        std::env::set_var("CARTWAVE_AUDIO", "0");
        std::env::set_var("CARTWAVE_IMPORT_FROM", mid);
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        let mut app = App { cx, ev: EventManager::new(), s };
        app.send(AppEvent::Tick);
        app.send(AppEvent::Run(Action::New));
        app.send(AppEvent::NewProjectCreate);
        assert_eq!(app.s.target.get_untracked(), Target::Nes2A03);
        app
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(&mut self.cx, |_| {});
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

    fn colours(&self) -> Vec<u32> {
        self.tracks().iter().map(|t| t.3).collect()
    }

    /// Track `lane`'s colour picked by hand (the header's Colour ▸ grid).
    fn pick(&mut self, lane: usize, c: u32) {
        self.send(AppEvent::SelectTrack(lane, ui::edit::TrackPick::Only));
        self.send(AppEvent::Menu(MenuAction::TrackColor(lane, Rgba::hex(c))));
        assert_eq!(self.colours()[lane], c, "the hand-picked colour took");
    }

    /// Selects the last track, then Create ▸ Insert Track of `k` (below it).
    fn insert_below_last(&mut self, k: VoiceKind) {
        let last = self.tracks().len() - 1;
        self.send(AppEvent::SelectTrack(last, ui::edit::TrackPick::Only));
        let ki = VoiceKind::ALL.iter().position(|x| *x == k).unwrap() as u8;
        self.send(AppEvent::MenuCmd(Cmd::InsertTrackKind(ki)));
    }
}

fn role_colour(r: Role) -> u32 {
    rgb_hex(r.colour().unwrap())
}

#[test]
fn import_into_a_song_gives_new_tracks_role_colours_and_keeps_a_hand_picked_one() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mid = dir().with_extension("mid");
    std::fs::write(&mid, two_parts()).unwrap();
    let mut app = App::nes(&mid);
    app.pick(1, HAND);
    let before = app.colours();
    // File ▸ Import ▸ MIDI File…: the five voices are taken, so the table
    // asks (both parts Studio only); Import.
    app.send(AppEvent::ImportMidiTracks);
    if app.s.voice_table.with_untracked(|v| v.is_some()) {
        app.send(AppEvent::VoiceImport);
    }
    let t = app.tracks();
    assert_eq!(t.len(), 7, "{t:?}");
    assert_eq!(app.colours()[..5], before[..], "the tracks that were there keep their colours");
    assert_eq!(t[1].3, HAND, "the hand-picked colour survives the import");
    for (name, role, _, colour, clips) in &t[5..] {
        let role = role.unwrap_or_else(|| panic!("{name}: no role"));
        assert_eq!(*colour, role_colour(role), "{name}: the colour of {}", role.name());
        assert!(!clips.is_empty() && clips.iter().all(|k| k == colour), "{name}: its clips show its colour");
    }
    assert_eq!((t[5].1, t[6].1), (Some(Role::Melody), Some(Role::Bass)));
    let _ = std::fs::remove_file(&mid);
}

#[test]
fn a_part_dropped_onto_a_track_leaves_its_role_and_hand_picked_colour() {
    let parts = midi_tracks::plan(&ui::midi::parse(&two_parts()).unwrap());
    let mut p = ui::new_project::project(ui::new_project::Choice::JustMusic);
    p.arrangement.lanes[2].color = Rgba::hex(HAND);
    let role = p.arrangement.lanes[2].role;
    let assign = Assignment::new(&parts, Target::None, &[]);
    let mut col = |_| Rgba::hex(0x123456);
    let (_, lanes) = voices::import(&mut p.arrangement, &parts, &assign, 0, Where::Onto(2), &mut col);
    let a = &p.arrangement;
    assert_eq!(lanes[0], 2, "the first part went onto track 3");
    assert_eq!((rgb_hex(a.lanes[2].color), a.lanes[2].role), (HAND, role), "the track keeps its colour and role");
    for &l in &lanes[1..] {
        let r = a.lanes[l].role.expect("a new track has a role");
        assert_eq!(rgb_hex(a.lanes[l].color), role_colour(r), "{}: its role's colour, not the picker's", a.lanes[l].name);
    }
}

#[test]
fn insert_track_on_a_voice_takes_its_role_colour_and_a_studio_track_the_auto_colour() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mid = dir().with_extension("mid");
    let mut app = App::nes(&mid);
    app.pick(0, HAND);
    // Harmony to Studio frees Pulse 2.
    app.send(AppEvent::Menu(MenuAction::SetChannel(1, None)));
    let before = app.colours();
    app.insert_below_last(VoiceKind::Pulse);
    let t = app.tracks();
    assert_eq!((t[5].1, t[5].2, t[5].3), (Some(Role::Harmony), Some(1), role_colour(Role::Harmony)), "on Pulse 2: Harmony's role and colour");
    // No free pulse voice: a studio track, no role, Settings' automatic colour.
    let all: Vec<Rgba> = app.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.color).collect());
    let auto = ui::theme::palette::next_track_color(&all, &all[all.len() - 1..], false);
    app.insert_below_last(VoiceKind::Pulse);
    let t = app.tracks();
    assert_eq!((t[6].1, t[6].2), (None, None), "a studio track has no role");
    assert_eq!(t[6].3, rgb_hex(auto), "a track with no role: the automatic colour");
    assert_eq!(app.colours()[..5], before[..], "the tracks that were there keep their colours");
    assert_eq!(t[0].3, HAND, "the hand-picked colour survives Insert Track");
}
