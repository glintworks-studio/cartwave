//! PO1 (the owner, d-2026-12-09-3), in the whole app laid out without a
//! window:
//! 1. File ▸ Import ▸ MIDI File… on the start-up song (all 8 voices taken)
//!    adds its track, Studio only, through the voice table; Cancel says that
//!    nothing was added, and a second file never replaces the one waiting in
//!    the table without a word.
//! 2. The console never changes after a project is created: a sound or a
//!    band made for another console loads as Studio only, with no question
//!    (the questions' "Switch the console" answer is gone).
//! 3. The mixer's budget bar never says "Every part has a voice" while a
//!    part is Studio only.
//! 4. A Studio only strip reads STUDIO ONLY, not "VOICES 0 / ∞".
//! 5. The start-up song's and the legacy layout's parts, and the demo songs'
//!    (docs/songs, format 10 to 13), are named by role, not by chip.

use std::sync::Once;

use chip::voice::VoiceKind;
use ui::state::Target;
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

/// The first sound from NES sounds made for `t`'s `voice`.
fn nes_sound(t: Target, voice: VoiceKind) -> usize {
    ui::bank::all().iter().position(|p| p.profile == Some(t) && p.voice == voice).expect("a NES sound for it")
}

/// The project as `t`, with part 0 Studio only (no voice).
fn project(app: &mut App, t: Target) {
    app.s.target.set(t);
    app.s.arrangement.update(|a| a.make_studio(0));
    app.send(AppEvent::Commit);
}

fn part0(app: &App) -> (Option<usize>, VoiceKind) {
    app.s.arrangement.with_untracked(|a| (a.lanes[0].channel, a.lanes[0].voice))
}

/// A sound for the NES with the extra chip, on a NES project's Studio only
/// part: it loads there, Studio only, and the project stays NES (before
/// PO1 it asked, and "Switch to NES with an extra sound chip" changed it).
#[test]
fn a_sound_for_another_console_loads_studio_only() {
    let mut app = App::new();
    project(&mut app, Target::Nes2A03);
    let p = nes_sound(Target::FamicomVrc6, VoiceKind::Vrc6Pulse);
    app.send(AppEvent::AssignPreset { lane: Some(0), preset: p });
    assert_eq!(app.s.target.get_untracked(), Target::Nes2A03, "the console never changes");
    assert_eq!(part0(&app), (None, VoiceKind::Vrc6Pulse), "loaded on the part, Studio only");
    let want = format!("{} loaded on \"{}\" as Studio only", ui::bank::all()[p].name, app.s.arrangement.with_untracked(|a| a.lanes[0].name.clone()));
    assert_eq!(app.status(), want);
}

/// A "just music" project stays just music: a sound from NES sounds loads
/// Studio only (before PO1 the project silently became a NES project).
#[test]
fn a_sound_from_nes_sounds_keeps_a_just_music_project() {
    let mut app = App::new();
    project(&mut app, Target::None);
    app.send(AppEvent::AssignPreset { lane: Some(0), preset: nes_sound(Target::Nes2A03, VoiceKind::Pulse) });
    assert_eq!(app.s.target.get_untracked(), Target::None);
    assert_eq!(part0(&app).0, None);
}

/// A band made for another console loads as Studio only parts, with no
/// question; the project stays NES.
#[test]
fn a_band_for_another_console_loads_studio_only() {
    let mut app = App::new();
    project(&mut app, Target::Nes2A03);
    let i = chip::presets::LAYOUTS.iter().position(|l| l.vrc6).expect("a band for the extra chip");
    app.send(AppEvent::ApplyLayout(i));
    assert_eq!(app.s.target.get_untracked(), Target::Nes2A03);
    assert_eq!(app.status(), format!("Band: {} (Studio only parts)", chip::presets::LAYOUTS[i].name));
}

/// No question offers to switch the console any more, and a "Don't ask
/// again" answer that did is never given.
#[test]
fn no_question_switches_the_console() {
    for k in ui::warn::WarnKind::ALL {
        assert!(!k.label().contains("another console"), "{k:?}");
        assert_ne!(k.id(), "expansion-chip");
    }
    let old = vec!["expansion-chip=fit".to_string(), "expansion-chip=unlock".to_string()];
    assert_eq!(ui::warn::rows(&old).count(), 0, "Settings > Warnings lists no such question");
    assert_eq!(ui::warn::remembered(&["no-free-channel=fit".to_string()], ui::warn::WarnKind::Budget), None);
}

/// 3: the start-up song with one more part, Studio only (as FI-15 leaves it).
#[test]
fn the_budget_bar_counts_studio_only_parts() {
    use ui::views::mixer::{bar_status, bar_status_short, studio_parts};
    let mut app = App::new();
    let t = app.s.target.get_untracked();
    let words = |app: &App| app.s.arrangement.with_untracked(|a| (bar_status(t, ui::tracks::budget(a, t).over(), studio_parts(a, t)), studio_parts(a, t)));
    assert_eq!(words(&app), ("Every part has a voice".to_string(), 0));
    app.send(AppEvent::ImportMidiFile(one_part("bar.mid")));
    app.send(AppEvent::VoiceImport);
    assert_eq!(words(&app), ("1 part has no voice: it plays in Studio only".to_string(), 1));
    app.s.arrangement.update(|a| a.make_studio(1));
    assert_eq!(words(&app).0, "2 parts have no voice: they play in Studio only");
    for n in 1..4 {
        assert!(!bar_status(t, false, n).contains("Every part"), "{n}");
        assert_eq!(bar_status_short(t, false, n), format!("{n} in Studio only"));
    }
    // Just music has no voices: its words stay.
    assert_eq!(bar_status(Target::None, false, 0), "Just music: no voice limits");
    let none = app.s.arrangement.with_untracked(|a| studio_parts(a, Target::None));
    assert_eq!(none, 0);
}

/// 4: each strip's line under PEAK: the voice, or STUDIO ONLY.
#[test]
fn a_studio_only_strip_reads_studio_only() {
    use ui::views::mixer::strip_line;
    let app = App::new();
    app.s.arrangement.update(|a| a.make_studio(4));
    let t = app.s.target.get_untracked();
    let lines: Vec<String> = app.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| strip_line(a.console(l, t))).collect());
    assert_eq!(lines, ["PULSE 1", "PULSE 2", "TRIANGLE", "NOISE", "STUDIO ONLY", "EXTRA PULSE 1", "EXTRA PULSE 2", "SAW"]);
    assert!(lines.iter().all(|l| !l.contains("VOICES") && !l.contains('\u{221E}')));
}

const ROLES: [&str; 8] = ["Melody", "Harmony", "Bass", "Drums", "Samples", "Lead 2", "Pad", "Brass"];

/// 5: the legacy layout (old projects, the start-up song) names each part
/// by the role of its voice, as a new project does.
#[test]
fn the_legacy_layout_and_the_start_up_song_name_parts_by_role() {
    let names: Vec<String> = ui::state::default_lanes().into_iter().map(|l| l.name).collect();
    assert_eq!(names, ROLES);
    for (c, n) in ROLES.iter().enumerate() {
        assert_eq!(ui::voices::role_of_voice(c).name(), *n);
    }
    let app = App::new();
    let start: Vec<String> = app.s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| l.name.clone()).collect());
    assert_eq!(start, ROLES, "the start-up song");
}

/// 5: the demo songs from format 10 on: parts by role, no chip names.
#[test]
fn the_demo_songs_name_parts_by_role() {
    let songs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs");
    let mut n = 0;
    for v in ["v10", "v11", "v12", "v13"] {
        for e in std::fs::read_dir(songs.join(v)).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_none_or(|x| x != "cartwave") {
                continue;
            }
            let p = ui::file::load(&path).unwrap();
            let names: Vec<String> = p.arrangement.lanes.iter().map(|l| l.name.clone()).collect();
            assert_eq!(names, ROLES, "{}", path.display());
            n += 1;
        }
    }
    assert_eq!(n, 24, "6 + 2 + 8 + 8 demo songs");
}
