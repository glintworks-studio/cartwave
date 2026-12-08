//! SN4 (Studio | NES spec §4): the fix list in the whole app, laid out
//! without a window and clicked with the mouse. The panel is 640 px wide at
//! the right, under the top bar; Listen plays the fix without changing the
//! song (its hash before and after is the same); Apply and Apply all are one
//! undo step each; an applied row leaves the list; no checker ID shows.

use std::sync::Once;

use ui::fixes::{self, Kind};
use ui::state::{Arrangement, Target, TICKS_PER_BAR};
use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;
use vizia::vg;

const W: f32 = 1600.0;
const H: f32 = 900.0;

struct App {
    cx: BackendContext,
    ev: EventManager,
    s: Signals,
    surfaces: [vg::Surface; 2],
}

fn note(id: u32, start: u32, pitch: u8) -> ui::notes::Note {
    ui::notes::Note { id, start, len: 480, pitch, volume: None, fx: Default::default() }
}

impl App {
    /// Famicom + VRC6, the legacy tracks on their voices: a chord on Pulse 1
    /// (bar 2), a wide sound on Pulse 2, a too-low note on the triangle.
    fn new() -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-fixes-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::env::set_var("CARTWAVE_DATA_DIR", &dir);
            std::env::set_var("CARTWAVE_AUDIO", "0");
        });
        let cx = ui::headless::app();
        let s = cx.data::<AppState>().s;
        let mut cx = BackendContext::new(cx);
        cx.add_main_window(Entity::root(), &WindowDescription::new().with_inner_size(W as u32, H as u32), 1.0);
        cx.set_window_size(Entity::root(), W, H);
        let surface = || vg::surfaces::raster_n32_premul((W as i32, H as i32)).unwrap();
        let mut app = App { cx, ev: EventManager::new(), s, surfaces: [surface(), surface()] };
        app.send(AppEvent::SetProfile(Target::FamicomVrc6));
        app.s.arrangement.update(|a| {
            *a = Arrangement::empty();
            let id = a.add_clip(0, TICKS_PER_BAR, TICKS_PER_BAR);
            let c = a.clip_mut(id).unwrap();
            c.notes = vec![note(1, 0, 60), note(2, 0, 64), note(3, 0, 67)];
            c.next_note_id = 4;
            a.lanes[1].unison.voices = 3;
            let id = a.add_clip(2, 0, TICKS_PER_BAR);
            let c = a.clip_mut(id).unwrap();
            c.notes = vec![note(1, 0, 20)];
            c.next_note_id = 2;
        });
        app.send(AppEvent::Commit);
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

    /// Draws the window (hit tests use the drawn clip); the picture goes to
    /// the build folder's `tmp`.
    fn draw(&mut self, name: &str) {
        self.cx.needs_refresh(Entity::root());
        self.frame();
        let [a, b] = &mut self.surfaces;
        self.cx.draw(Entity::root(), a, b);
        let png = a.image_snapshot().encode(None, vg::EncodedImageFormat::PNG, None).unwrap();
        std::fs::write(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("fix_list_{name}.png")), png.as_bytes()).unwrap();
    }

    /// The bounds (x, y, w, h) of the view with id `id`.
    fn bounds(&mut self, id: &str) -> Option<(f32, f32, f32, f32)> {
        let cx = self.cx.context();
        let e = EventContext::new(cx).resolve_entity_identifier(id)?;
        let b = self.cx.cache().get_bounds(e);
        Some((b.x, b.y, b.w, b.h))
    }

    fn press(&mut self, id: &str) {
        let (x, y, w, h) = self.bounds(id).unwrap_or_else(|| panic!("{id} on screen"));
        self.click((x + w * 0.5, y + h * 0.5));
    }

    fn open(&mut self) {
        self.send(AppEvent::FixOpen);
        self.draw("open");
        self.draw("open");
        assert!(self.s.fix_open.get_untracked());
    }

    fn rows(&self) -> Vec<fixes::Row> {
        let s = self.s;
        s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| fixes::rows(a, c)))
    }

    fn song(&self) -> Arrangement {
        self.s.arrangement.get_untracked()
    }

    /// The song's hash: what the engine and the save see change.
    fn hash(&self) -> u64 {
        self.s.arrangement.with_untracked(|a| a.content_key(Target::FamicomVrc6))
    }
}

/// The panel: 640 px wide, at the window's right edge, under the top bar;
/// its title and subtitle as written.
#[test]
fn the_panel_is_640_wide_at_the_right_with_its_title() {
    let mut app = App::new();
    app.open();
    let (x, y, w, h) = app.bounds("fix-panel").expect("the panel");
    assert_eq!(w, 640.0);
    assert_eq!(x + w, W, "at the right edge");
    assert!(y >= 100.0 && h > 400.0, "under the top bar, down to the status bar: {y} {h}");
    let rows = app.rows();
    assert_eq!(rows.iter().map(|r| r.key.1).collect::<Vec<_>>(), vec![Kind::Chord, Kind::Wide, Kind::TooLow]);
    let (lines, buttons) = fixes::face(&rows, None);
    assert_eq!(lines[0], "3 things sound different on the NES");
    assert_eq!(lines[1], "Listen to a fix first. Nothing changes until you apply it.");
    assert!(buttons.contains(&"Apply all 3".to_string()) && buttons.last().unwrap() == "Close", "{buttons:?}");
    for id in ["fix-listen-0", "fix-apply-0", "fix-listen-2", "fix-apply-all", "fix-close"] {
        let (bx, _, bw, _) = app.bounds(id).unwrap_or_else(|| panic!("{id}"));
        assert!(bx >= x && bx + bw <= x + w, "{id} inside the panel");
    }
}

/// No word of the open panel is a checker ID (N-01, K-06, N-03 …).
#[test]
fn the_panel_never_shows_a_checker_id() {
    let mut app = App::new();
    app.open();
    let (lines, buttons) = fixes::face(&app.rows(), None);
    for w in lines.iter().chain(&buttons) {
        let b = w.as_bytes();
        let id = b.windows(4).any(|q| b"CNKDST".contains(&q[0]) && q[1] == b'-' && q[2].is_ascii_digit() && q[3].is_ascii_digit());
        assert!(!id, "{w:?}");
    }
}

/// Listen plays the fix and changes nothing: the song's hash before and
/// after is the same; Stop (the same button) stops it.
#[test]
fn listen_never_changes_the_song() {
    let mut app = App::new();
    app.open();
    let (before, song) = (app.hash(), app.song());
    let dirty = app.s.dirty.get_untracked();
    app.press("fix-listen-0");
    let chord = app.rows()[0].key;
    assert_eq!(app.s.fix_listening.get_untracked(), Some(chord), "Listen plays the chord's fix");
    assert!(app.s.transport.get_untracked().playing);
    assert_eq!(app.s.status.get_untracked(), "Listening to the fix: Pulse 1 keeping the top note. Nothing has changed yet.");
    for _ in 0..3 {
        app.send(AppEvent::Tick);
    }
    app.draw("listening");
    assert_eq!(app.hash(), before, "the song's hash while listening");
    assert_eq!(app.song(), song);
    assert_eq!(app.s.dirty.get_untracked(), dirty, "nothing to save");
    assert_eq!(fixes::face(&app.rows(), app.s.fix_listening.get_untracked()).1[0], "■ Stop");
    // Another row's Listen takes over; the same button stops.
    app.press("fix-listen-2");
    assert_eq!(app.s.fix_listening.get_untracked().map(|k| k.1), Some(Kind::TooLow));
    app.press("fix-listen-2");
    assert_eq!(app.s.fix_listening.get_untracked(), None);
    assert!(!app.s.transport.get_untracked().playing, "Stop stops");
    app.send(AppEvent::Tick);
    assert_eq!(app.hash(), before, "the song's hash after Listen");
    assert_eq!(app.song(), song);
}

/// Apply: the row's fix (its picked choice), one undo step; the row leaves the list.
#[test]
fn apply_is_one_undo_step_and_the_row_leaves() {
    let mut app = App::new();
    app.open();
    let before = app.song();
    // Pick the bottom note (the second choice) on the chord's row.
    app.press("fix-opt-0-1");
    app.draw("picked");
    app.press("fix-apply-0");
    app.send(AppEvent::Tick);
    let notes: Vec<u8> = app.s.arrangement.with_untracked(|a| a.clips[0].notes.iter().map(|n| n.pitch).collect());
    assert_eq!(notes, vec![60], "the bottom note, as picked");
    assert!(app.rows().iter().all(|r| r.key.1 != Kind::Chord), "the applied row left the list");
    assert_eq!(app.rows().len(), 2);
    assert!(app.s.status.get_untracked().starts_with("Fixed: Pulse 1, bar 2: kept the bottom note."), "{}", app.s.status.get_untracked());
    app.send(AppEvent::Undo);
    app.send(AppEvent::Tick);
    assert_eq!(app.song(), before, "one undo step");
    assert_eq!(app.rows().len(), 3, "the row is back");
}

/// Apply all: every row, one undo step.
#[test]
fn apply_all_is_one_undo_step() {
    let mut app = App::new();
    app.open();
    let before = app.song();
    app.press("fix-apply-all");
    app.send(AppEvent::Tick);
    app.draw("all-applied");
    assert!(app.rows().is_empty(), "{:?}", app.rows());
    assert!(app.s.arrangement.with_untracked(|a| a.lanes[..3].iter().all(|l| l.original.is_some())), "each part keeps its original");
    app.send(AppEvent::Undo);
    app.send(AppEvent::Tick);
    assert_eq!(app.song(), before, "one undo step");
}

/// Close and Esc close the list.
#[test]
fn close_and_esc_close() {
    let mut app = App::new();
    app.open();
    app.press("fix-close");
    assert!(!app.s.fix_open.get_untracked());
    app.open();
    app.send(AppEvent::DialogAction(ui::shortcuts::Action::CloseDialog));
    assert!(!app.s.fix_open.get_untracked(), "Esc");
}
