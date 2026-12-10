//! MS12 (owner, d-2026-12-10-17): the NES banner lives in row 2's spectrum
//! box, beside the Studio | NES switch, in every layout (the Overview shown
//! or hidden, the mixer). The lanes never move on a flip; the spectrum is
//! hidden on the NES side only while the banner shows, and comes back on
//! Studio or when nothing differs. The whole app, laid out without a window.

use std::sync::Once;

use ui::parts::Side;
use ui::state::{Arrangement, Target, TICKS_PER_BAR};
use ui::theme::tokens::{SWITCH_H, TOPBAR_HEIGHT, TOPBAR_ROW2_H};
use ui::{AppEvent, AppState, Signals};
use vizia::backend::{BackendContext, WindowDescription};
use vizia::events::EventManager;
use vizia::prelude::*;
use vizia::vg;

const W: f32 = 1440.0;
const H: f32 = 900.0;

type Rect = (f32, f32, f32, f32);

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
    /// NES + extra chip; `chord`: a chord on Pulse 1 (one fix-list row),
    /// else one note (nothing differs).
    fn new(chord: bool) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-banner-row2-{}", std::process::id()));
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
            c.notes = if chord { vec![note(1, 0, 60), note(2, 0, 64), note(3, 0, 67)] } else { vec![note(1, 0, 60)] };
            c.next_note_id = 4;
        });
        app.send(AppEvent::Commit);
        app.send(AppEvent::Tick);
        app.draw();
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

    fn draw(&mut self) {
        self.cx.needs_refresh(Entity::root());
        self.frame();
        let [a, b] = &mut self.surfaces;
        self.cx.draw(Entity::root(), a, b);
    }

    fn bounds(&mut self, id: &str) -> Option<Rect> {
        let cx = self.cx.context();
        let e = EventContext::new(cx).resolve_entity_identifier(id)?;
        let b = self.cx.cache().get_bounds(e);
        (b.w > 0.0 && b.h > 0.0).then_some((b.x, b.y, b.w, b.h))
    }

    fn side(&mut self, side: Side) {
        self.send(AppEvent::SetSide(side));
        self.send(AppEvent::Tick);
        self.draw();
    }

    fn overview(&mut self, on: bool) {
        // The signal only: nothing saved for the other tests.
        self.s.settings.update(|st| st.show_overview = on);
        self.send(AppEvent::Tick);
        self.draw();
    }

    /// Row 2's box left of the switch: 16 px in, 12 px before the switch,
    /// the switch's height, at the top of row 2.
    fn row2_box(&mut self) -> Rect {
        let (sx, sy, _, sh) = self.bounds("side-switch").expect("the switch");
        let top = ui::menubar::height() + TOPBAR_HEIGHT;
        assert_eq!((sy, sh), (top, SWITCH_H), "the switch sits at the top of row 2");
        (16.0, top, sx - 12.0 - 16.0, SWITCH_H)
    }
}

/// On the NES side with something different, the banner fills row 2's
/// spectrum box (and the spectrum is gone); on Studio the spectrum is back
/// in the same box. The lanes stay put, with the Overview shown or hidden.
#[test]
fn the_banner_fills_row_2s_spectrum_box_and_the_lanes_never_move() {
    let mut app = App::new(true);
    assert_eq!(app.s.side.get_untracked(), Side::Nes);
    for overview in [true, false] {
        app.overview(overview);
        let b = app.row2_box();
        assert_eq!(app.bounds("nes-banner"), Some(b), "Overview {overview}: the banner fills the spectrum's box");
        assert_eq!(app.bounds("spectrum"), None, "Overview {overview}: the spectrum is hidden while the banner shows");
        assert!(app.bounds("nes-banner-text").is_some() && app.bounds("nes-banner-count").is_some());
        let (_, by, _, bh) = app.bounds("nes-banner-show").expect("Show me");
        assert!(by >= b.1 && by + bh <= b.1 + b.3, "Show me inside the box");
        let nes = app.bounds("arrangement").unwrap();
        app.side(Side::Studio);
        assert_eq!(app.bounds("nes-banner"), None, "no banner on the Studio side");
        assert_eq!(app.bounds("spectrum"), Some(b), "Overview {overview}: the spectrum is back in its box");
        assert_eq!(app.bounds("arrangement").unwrap(), nes, "Overview {overview}: the lanes don't move on a flip");
        app.side(Side::Nes);
        assert_eq!(app.bounds("arrangement").unwrap(), nes);
    }
    app.overview(true);
}

/// Nothing differs: no banner on the NES side either, and the spectrum
/// shows; the lanes are where a song with a banner has them.
#[test]
fn nothing_differs_the_spectrum_stays() {
    let mut with = App::new(true);
    let lanes = with.bounds("arrangement").unwrap();
    let mut clean = App::new(false);
    assert_eq!(clean.s.side.get_untracked(), Side::Nes);
    assert_eq!(clean.bounds("nes-banner"), None);
    let b = clean.row2_box();
    assert_eq!(clean.bounds("spectrum"), Some(b));
    assert_eq!(clean.bounds("arrangement").unwrap(), lanes);
}

/// Show me opens the fix list, under row 2 (under the banner).
#[test]
fn show_me_opens_the_list_under_row_2() {
    let mut app = App::new(true);
    let (x, y, w, h) = app.bounds("nes-banner-show").expect("Show me");
    app.click((x + w * 0.5, y + h * 0.5));
    assert!(app.s.fix_open.get_untracked());
    app.draw();
    let (_, py, _, _) = app.bounds("fix-panel").expect("the panel");
    assert_eq!(py, ui::menubar::height() + TOPBAR_HEIGHT + TOPBAR_ROW2_H, "the list sits right under row 2");
}

/// The mixer has row 2 too: the banner shows there, in the same box.
#[test]
fn the_banner_shows_in_the_mixer_too() {
    let mut app = App::new(true);
    app.send(AppEvent::ShowMixer(true));
    app.draw();
    let b = app.row2_box();
    assert_eq!(app.bounds("nes-banner"), Some(b));
    assert_eq!(app.bounds("spectrum"), None);
    app.side(Side::Studio);
    assert_eq!(app.bounds("spectrum"), Some(b));
}
