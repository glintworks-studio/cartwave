//! MS10 on the real interface (the whole app built with no window, as
//! `arr_view_tests`; each test in a process of its own):
//! - the song's step 4.1: with the bottom panel open at the default window,
//!   the first four track rows (Melody, Harmony, Bass, Drums) fit above it;
//! - a click in a lane lights that track's header, and Delete still doesn't
//!   delete the track (MS9's rule);
//! - a Studio only part inserted by role has the role's colour.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::shortcuts::Action;
use crate::state::PIANO_PANE_DEFAULT;
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_MS10_CHILD";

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

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    /// The app (the demo song) in a `w` x `h` logical px window.
    fn open(w: f32, h: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), w, h);
        app.lay_out();
        app.send(AppEvent::Tick);
        app.lay_out();
        app
    }

    fn flush(&mut self) {
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.flush();
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.flush();
        self.lay_out();
    }

    fn tick(&mut self) {
        self.send(AppEvent::Tick);
        self.send(AppEvent::Tick);
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }
}

#[test]
fn four_rows_fit_above_the_open_panel_at_the_default_window() {
    in_child("ms10_app_tests::fit_in_its_own_process");
}

#[test]
fn fit_in_its_own_process() {
    if !is_child() {
        return;
    }
    // The default window (1440x920 and the in-window menu bar), the Studio
    // side (no banner), the Overview on (the default).
    let mut app = App::open(1440.0, 948.0);
    app.send(AppEvent::SetSide(crate::parts::Side::Studio));
    let id = app.state(|s| s.s.arrangement.with_untracked(|a| a.clips.iter().find(|c| c.lane == 0).map(|c| c.id)));
    let id = id.expect("the demo song has a clip on its first track");
    app.state(|s| s.s.arrangement.update(|a| a.selection = vec![id]));
    app.tick();
    assert!(app.state(|s| s.s.inspector.get_untracked()), "setup: a selected clip opens the bottom panel");
    let (view, panel) = app.state(|s| (s.lane_viewport_h(), s.s.inspector_h.get_untracked()));
    assert!(view >= PIANO_PANE_DEFAULT, "the lanes {view} px above a {panel} px panel: four rows need {PIANO_PANE_DEFAULT}");
    assert!(panel >= crate::theme::tokens::DEVICE_H + 12.0, "the device box and its top padding stay whole: {panel}");
    // A tall window keeps the whole panel.
    app.cx.set_window_size(Entity::root(), 1440.0, 1200.0);
    app.lay_out();
    app.tick();
    assert_eq!(app.state(|s| s.s.inspector_h.get_untracked()), crate::theme::tokens::DEVICE_PANE_H);
}

#[test]
fn a_lane_click_lights_the_header_and_delete_keeps_the_track() {
    in_child("ms10_app_tests::lit_in_its_own_process");
}

#[test]
fn lit_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 948.0);
    app.send(AppEvent::Run(Action::Escape));
    app.tick();
    assert_eq!(app.state(|s| s.s.lit_track.get_untracked()), None, "nothing clicked: no header lit");
    let n = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.len()));
    // A click in track 3's empty lane (the release of a click with no drag).
    app.send(AppEvent::SetInsert(0, 2));
    app.tick();
    assert_eq!(app.state(|s| s.s.lit_track.get_untracked()), Some(2), "the clicked track's header is lit");
    assert!(app.state(|s| s.s.arrangement.with_untracked(|a| a.track_sel.is_empty())), "lit, not selected (MS9)");
    // Delete after the lane click: no track goes.
    app.send(AppEvent::Run(Action::Delete));
    app.tick();
    assert_eq!(app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.len())), n, "Delete after a lane click deleted a track");
    // Up / Down move the insert marker, and the light with it; Esc puts it out.
    app.send(AppEvent::SetInsert(0, 1));
    app.tick();
    assert_eq!(app.state(|s| s.s.lit_track.get_untracked()), Some(1));
    app.send(AppEvent::Run(Action::Escape));
    app.tick();
    assert_eq!(app.state(|s| s.s.lit_track.get_untracked()), None, "Esc puts the light out");
}

#[test]
fn a_studio_only_part_inserted_by_role_has_the_role_colour() {
    in_child("ms10_app_tests::colour_in_its_own_process");
}

#[test]
fn colour_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 948.0);
    let pulse = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.iter().position(|l| l.voice == chip::voice::VoiceKind::Pulse)));
    let pulse = pulse.expect("the demo song has a pulse part");
    app.state(|s| {
        s.s.arrangement.update(|a| {
            a.selection.clear();
            a.track_sel = vec![pulse];
            a.insert.1 = pulse;
        })
    });
    app.tick();
    // Pulse parts until one finds no free pulse voice: a Studio only part.
    let mut studio = None;
    for _ in 0..4 {
        app.send(AppEvent::Run(Action::InsertTrack));
        let (i, chan) = app.state(|s| s.s.arrangement.with_untracked(|a| (a.track_sel[0], a.lanes[a.track_sel[0]].channel)));
        if chan.is_none() {
            studio = Some(i);
            break;
        }
    }
    let i = studio.expect("setup: four pulse inserts found no Studio only part");
    let (name, colour) = app.state(|s| s.s.arrangement.with_untracked(|a| (a.lanes[i].name.clone(), a.lanes[i].color)));
    let role = crate::voices::role_of_kind(chip::voice::VoiceKind::Pulse);
    assert!(name.starts_with(role.name()), "named by its role: {name}");
    assert_eq!(Some(colour), role.colour(), "{name}: the role's colour");
}
