//! The checker's report panel clicked with the mouse (T58b; phase A spec §3,
//! UX.md CK-02/CK-03): the whole app laid out without a window, the panel
//! opened, and its Go to and Fit buttons pressed where they are drawn.

use std::sync::Once;

use ui::checker::panel::rows;
use ui::state::{Arrangement, Target};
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

/// A report button, as the panel builds them.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Btn {
    GoTo(usize),
    Fit(usize),
    FitAll,
    Close,
}

impl App {
    /// Famicom + VRC6, the legacy eight tracks on their channels, and a chord
    /// on the first: one N-01 mark with a Fit.
    fn new() -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-report-{}", std::process::id()));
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
            let id = a.add_clip(0, 0, 960);
            let c = a.clip_mut(id).unwrap();
            let note = |id, start, pitch| ui::notes::Note { id, start, len: 480, pitch, volume: None, fx: Default::default() };
            c.notes = vec![note(1, 0, 60), note(2, 240, 64)];
            c.next_note_id = 3;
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

    /// Draws the window (hit tests use the drawn clip) and keeps the
    /// picture in the build folder's `tmp`.
    fn draw(&mut self, name: &str) {
        self.cx.needs_refresh(Entity::root());
        self.frame();
        let [a, b] = &mut self.surfaces;
        self.cx.draw(Entity::root(), a, b);
        let png = a.image_snapshot().encode(None, vg::EncodedImageFormat::PNG, None).unwrap();
        std::fs::write(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("report_panel_{name}.png")), png.as_bytes()).unwrap();
    }

    /// Every button in the tree, in tree order, with its centre.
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

    /// Opens the report and returns its buttons, named as the panel builds
    /// them from the checker's rows (the buttons the panel added).
    fn open_report(&mut self) -> Vec<(Btn, (f32, f32))> {
        let before: Vec<Entity> = self.buttons().into_iter().map(|(e, _)| e).collect();
        self.send(AppEvent::ReportOpen);
        // Text is measured when drawn: lay out again after a first draw.
        self.draw("report");
        self.draw("report");
        assert!(self.s.report_open.get_untracked());
        let all = self.buttons();
        let added: Vec<(f32, f32)> = all.into_iter().filter(|(e, _)| !before.contains(e)).map(|(_, c)| c).collect();
        let s = self.s;
        let list = s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| rows(a, c)));
        let mut names = Vec::new();
        for r in &list {
            if r.can_jump {
                names.push(Btn::GoTo(r.index));
            }
            if r.fit.is_some() {
                names.push(Btn::Fit(r.index));
            }
        }
        if list.iter().any(|r| r.fit.is_some()) {
            names.push(Btn::FitAll);
        }
        names.push(Btn::Close);
        assert_eq!(added.len(), names.len(), "the panel's buttons: {names:?}");
        for c in &added {
            assert!(c.0 > 0.0 && c.0 < W && c.1 > 0.0 && c.1 < H, "on screen: {c:?}");
        }
        names.into_iter().zip(added).collect()
    }

    /// The N-01 row's index.
    fn chord_row(&self) -> usize {
        let s = self.s;
        let list = s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| rows(a, c)));
        list.iter().find(|r| r.rule == "N-01").map(|r| r.index).expect("the chord's mark")
    }

    fn notes(&self) -> Vec<(u32, u32)> {
        self.s.arrangement.with_untracked(|a| a.clips[0].notes.iter().map(|n| (n.start, n.len)).collect())
    }
}

/// Go to: the panel closes and the note opens, selected, in the piano roll.
#[test]
fn go_to_opens_the_marked_note() {
    let mut app = App::new();
    let i = app.chord_row();
    let btns = app.open_report();
    let at = btns.iter().find(|(b, _)| *b == Btn::GoTo(i)).expect("Go to on the chord's row").1;
    app.click(at);
    assert!(!app.s.report_open.get_untracked(), "Go to closes the report");
    let clip = app.s.arrangement.with_untracked(|a| a.clips[0].id);
    let p = app.s.piano.get_untracked();
    assert_eq!(p.clip, Some(clip), "the note's clip in the piano roll");
    assert_eq!(p.sel.len(), 1, "one note selected");
    assert_eq!(app.notes(), vec![(0, 480), (240, 480)], "Go to changes nothing");
}

/// Fit: the row's own fix (the last note wins), one undo step, and the mark
/// goes; Close closes.
#[test]
fn fit_fixes_the_row_and_close_closes() {
    let mut app = App::new();
    let i = app.chord_row();
    let btns = app.open_report();
    let at = btns.iter().find(|(b, _)| *b == Btn::Fit(i)).expect("Fit on the chord's row").1;
    app.click(at);
    assert_eq!(app.notes(), vec![(0, 240), (240, 480)], "the earlier note is cut where the next starts");
    app.send(AppEvent::Tick);
    let s = app.s;
    let left = s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| rows(a, c)));
    assert!(!left.iter().any(|r| r.rule == "N-01"), "the mark is gone");
    app.send(AppEvent::Undo);
    assert_eq!(app.notes(), vec![(0, 480), (240, 480)], "one undo step");
    app.send(AppEvent::Tick);
    app.send(AppEvent::ReportClose);
    let btns = app.open_report();
    let close = btns.iter().find(|(b, _)| *b == Btn::Close).unwrap().1;
    app.click(close);
    assert!(!app.s.report_open.get_untracked(), "Close closes");
}

/// Fit all fits every finding that has a Fit.
#[test]
fn fit_all_fits_every_mark_with_a_fit() {
    let mut app = App::new();
    let btns = app.open_report();
    let at = btns.iter().find(|(b, _)| *b == Btn::FitAll).expect("Fit all").1;
    app.click(at);
    assert_eq!(app.notes(), vec![(0, 240), (240, 480)]);
}


/// T88 (the owner, 2026-12-05: Cartwave never drops notes on reopen): a
/// chord on a channel track, saved and reopened (File > New, File > Open
/// Recent), keeps both notes; the checker marks it, the report lists it with
/// its Fit, and the Fit applies as before. The picture
/// (`report_panel_reopened.png`): the reopened chord in the piano roll with
/// the report open.
#[test]
fn a_reopened_chord_is_kept_marked_and_fits() {
    let mut app = App::new();
    app.s.arrangement.update(|a| {
        let c = a.clip_mut(a.clips[0].id).unwrap();
        let note = |id, pitch| ui::notes::Note { id, start: 0, len: 480, pitch, volume: None, fx: Default::default() };
        c.notes = vec![note(1, 60), note(2, 67)];
        c.next_note_id = 3;
    });
    app.send(AppEvent::Commit);
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("report_panel_reopened.cartwave");
    app.send(AppEvent::SetFilePath(path.display().to_string()));
    app.send(AppEvent::Run(ui::shortcuts::Action::Save));
    app.send(AppEvent::Run(ui::shortcuts::Action::New));
    app.send(AppEvent::NewProjectCreate);
    assert!(app.s.arrangement.with_untracked(|a| a.clips.is_empty()), "File > New empties the song");
    app.send(AppEvent::OpenRecent(0));
    assert_eq!(app.s.file_path.get_untracked(), path.display().to_string(), "reopened the saved file");
    assert_eq!(app.s.target.get_untracked(), Target::FamicomVrc6);
    assert_eq!(app.notes(), vec![(0, 480), (0, 480)], "both notes of the chord are kept");
    app.send(AppEvent::Tick);
    let i = app.chord_row();
    let clip = app.s.arrangement.with_untracked(|a| a.clips[0].id);
    app.send(AppEvent::OpenPiano(clip));
    let btns = app.open_report();
    app.draw("reopened");
    let at = btns.iter().find(|(b, _)| *b == Btn::Fit(i)).expect("Fit on the reopened chord's row").1;
    app.click(at);
    assert_eq!(app.notes().len(), 1, "the Fit (the last note wins) leaves one note");
    app.send(AppEvent::Tick);
    let s = app.s;
    let left = s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| rows(a, c)));
    assert!(!left.iter().any(|r| r.rule == "N-01"), "the mark is gone");
}
