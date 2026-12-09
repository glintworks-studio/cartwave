//! SN4 job 3: the owner's changes before SN4 merges (d-2026-12-08-20). The
//! voice badge has no amber ring and is the voice menu on both sides; the ⚠
//! after a part's name opens the fix list at the part's row; the grey line
//! says why the default was chosen in the role's words; a row with a single
//! fix says it as a sentence; the report (Details…) has no Fit; the extra
//! chip's segment reads "NES + CHIP" and fits. The whole app, laid out
//! without a window, drawn and clicked.

use std::sync::Once;

use ui::fixes::{self, Kind};
use ui::nes_marks;
use ui::parts::{Role, Side};
use ui::state::{Arrangement, Target, TICKS_PER_BAR};
use ui::views::gfx::{self, Face};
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
    /// NES + extra chip, the legacy tracks on their voices: a chord on Pulse
    /// 1 (bar 2) and a wide sound (Unison 3) on Pulse 2.
    fn new() -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-fix-owner-{}", std::process::id()));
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
            let id = a.add_clip(1, 0, TICKS_PER_BAR);
            let c = a.clip_mut(id).unwrap();
            c.notes = vec![note(1, 0, 72)];
            c.next_note_id = 2;
            a.lanes[1].unison.voices = 3;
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

    fn move_to(&mut self, (x, y): (f32, f32)) {
        self.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x, y));
        self.frame();
    }

    fn click(&mut self, (x, y): (f32, f32)) {
        for e in [WindowEvent::MouseDown(MouseButton::Left), WindowEvent::MouseUp(MouseButton::Left)] {
            self.cx.emit_window_event(Entity::root(), WindowEvent::MouseMove(x, y));
            self.cx.emit_window_event(Entity::root(), e);
            self.frame();
        }
    }

    /// Draws the window; returns its pixels (RGBA).
    fn draw(&mut self) -> Vec<u8> {
        self.cx.needs_refresh(Entity::root());
        self.frame();
        let [a, b] = &mut self.surfaces;
        self.cx.draw(Entity::root(), a, b);
        let info = vg::ImageInfo::new((W as i32, H as i32), vg::ColorType::RGBA8888, vg::AlphaType::Premul, None);
        let mut px = vec![0u8; (W * H * 4.0) as usize];
        assert!(a.canvas().read_pixels(&info, &mut px, (W * 4.0) as usize, (0, 0)));
        px
    }

    fn bounds(&mut self, id: &str) -> Option<(f32, f32, f32, f32)> {
        let cx = self.cx.context();
        let e = EventContext::new(cx).resolve_entity_identifier(id)?;
        let b = self.cx.cache().get_bounds(e);
        (b.w > 0.0 && b.h > 0.0).then_some((b.x, b.y, b.w, b.h))
    }

    fn press(&mut self, id: &str) {
        let (x, y, w, h) = self.bounds(id).unwrap_or_else(|| panic!("{id} on screen"));
        self.click((x + w * 0.5, y + h * 0.5));
    }

    fn side(&mut self, side: Side) {
        self.send(AppEvent::SetSide(side));
        self.send(AppEvent::Tick);
        self.draw();
    }

    /// Track `lane`'s row on screen.
    fn row(&mut self, lane: usize) -> (f32, f32) {
        let id = format!("track-row-{lane}");
        let (x, y, _, _) = self.bounds(&id).unwrap_or_else(|| panic!("{id}"));
        (x, y)
    }

    /// The centre of track `lane`'s badge.
    fn badge(&mut self, lane: usize) -> (f32, f32, f32, f32) {
        let (x, y) = self.row(lane);
        let b = ui::views::chrome::badge_box(&self.s, lane);
        (x + b.0, y + b.1, b.2, b.3)
    }

    /// Track `lane`'s ⚠ after its name.
    fn warn(&mut self, lane: usize) -> Option<(f32, f32, f32, f32)> {
        let (x, y) = self.row(lane);
        ui::views::chrome::warn_box(&self.s, lane).map(|b| (x + b.0, y + b.1, b.2, b.3))
    }

    fn rows(&self) -> Vec<fixes::Row> {
        let s = self.s;
        s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| fixes::rows(a, c)))
    }

    /// Every button in the tree.
    fn buttons(&mut self) -> Vec<Entity> {
        let cx = self.cx.context();
        let all: Vec<Entity> = (&cx.tree).into_iter().collect();
        let ecx = EventContext::new(cx);
        all.into_iter().filter(|e| ecx.get_view_with::<Button>(*e).is_some()).collect()
    }
}

fn mid((x, y, w, h): (f32, f32, f32, f32)) -> (f32, f32) {
    (x + w * 0.5, y + h * 0.5)
}

/// Pixels of the amber (`#F0A23A`) in (x, y, w, h), within a small tolerance.
fn amber_in(px: &[u8], (x0, y0, w, h): (f32, f32, f32, f32)) -> usize {
    let mut n = 0;
    for y in y0.max(0.0) as usize..((y0 + h).min(H)) as usize {
        for x in x0.max(0.0) as usize..((x0 + w).min(W)) as usize {
            let p = &px[(y * W as usize + x) * 4..][..3];
            if p[0].abs_diff(0xF0) <= 8 && p[1].abs_diff(0xA2) <= 8 && p[2].abs_diff(0x3A) <= 8 {
                n += 1;
            }
        }
    }
    n
}

/// No amber ring on a voice badge: the badges of the two parts with a fix
/// draw no amber on the NES side (the ⚠ after the name is still amber).
#[test]
fn a_voice_badge_has_no_amber_ring() {
    let mut app = App::new();
    assert_eq!(app.s.side.get_untracked(), Side::Nes);
    let px = app.draw();
    for lane in [0, 1] {
        assert!(app.s.nes.with_untracked(|m| m.lane_row(lane)).is_some(), "track {lane} has a fix");
        let b = app.badge(lane);
        let grown = (b.0 - 1.0, b.1 - 1.0, b.2 + 2.0, b.3 + 2.0);
        assert_eq!(amber_in(&px, grown), 0, "track {lane}'s badge is not amber");
        let w = app.warn(lane).expect("the ⚠ after the name");
        assert!(amber_in(&px, w) > 10, "track {lane}'s ⚠ is drawn: {}", amber_in(&px, w));
    }
}

/// The ⚠ after a part's name opens the fix list at that part's row; the
/// badge opens the voice menu on the NES side and on the Studio side.
#[test]
fn the_warn_mark_opens_the_list_and_the_badge_the_voice_menu() {
    let mut app = App::new();
    let w = app.warn(1).expect("Pulse 2's ⚠");
    app.click(mid(w));
    assert!(app.s.fix_open.get_untracked(), "the ⚠ opens the fix list");
    let want = app.s.nes.with_untracked(|m| m.lane_row(1)).unwrap();
    assert_eq!(want.1, Kind::Wide);
    app.draw();
    app.draw();
    let (_, py, _, ph) = app.bounds("fix-panel").expect("the panel");
    let (_, ry, _, rh) = app.bounds("fix-listen-1").expect("Pulse 2's row");
    assert!(ry >= py && ry + rh <= py + ph, "Pulse 2's row in view");
    app.send(AppEvent::FixClose);
    app.draw();
    for side in [Side::Nes, Side::Studio] {
        app.s.menu.set(None);
        app.side(side);
        app.draw();
        let b = app.badge(1);
        // Two separate clicks, not a double-click: the badge sits at the same
        // place on both sides (MS6 F15), so wait out the double-click time
        // (hub decision R20-D17).
        std::thread::sleep(app.cx.environment().double_click_interval + std::time::Duration::from_millis(50));
        app.click(mid(b));
        assert!(!app.s.fix_open.get_untracked(), "{side:?}: the badge doesn't open the list");
        assert!(app.s.menu.get_untracked().is_some(), "{side:?}: the badge opens the voice menu");
    }
    assert!(app.warn(1).is_none(), "the Studio side has no ⚠");
}

/// Hover help: the ⚠ says a click shows the fix; the badge says what it is
/// (the voice), never that it opens the list.
#[test]
fn the_hover_help_matches_the_clicks() {
    let mut app = App::new();
    let w = app.warn(0).expect("Pulse 1's ⚠");
    app.move_to(mid(w));
    let on_warn = app.s.hover_help.get_untracked();
    assert!(on_warn.ends_with(nes_marks::WARN_HELP), "the ⚠'s line: {on_warn}");
    let b = app.badge(0);
    app.move_to(mid(b));
    let on_badge = app.s.hover_help.get_untracked();
    assert!(!on_badge.is_empty() && !on_badge.contains(nes_marks::WARN_HELP), "the badge's line: {on_badge}");
}

/// The grey line says why the default was chosen in the role's words: the
/// role, a colon, a short reason (a part with no role: the reason alone);
/// no checker ID; the range rows too.
#[test]
fn why_the_default_is_said_in_role_words() {
    let id = regex_free_id;
    let cases = [
        (Some(Role::Melody), "Melody", "Melody: the top note carries the tune"),
        (Some(Role::Lead2), "Lead 2", "Lead 2: the top note carries the tune"),
        (Some(Role::Bass), "Bass", "Bass: the lowest note keeps the line"),
        (Some(Role::Harmony), "Harmony", "Harmony: an arpeggio keeps every note"),
        (Some(Role::Pad), "Pad", "Pad: an arpeggio keeps every note"),
        (None, "Piano chords", "Chords: an arpeggio keeps every note"),
        (Some(Role::Brass), "Brass", "Brass: the top note is the one heard most"),
        (None, "Pulse 1", "The top note is the one heard most"),
    ];
    for (role, name, want) in cases {
        let (_, why) = fixes::chord_default(role, name);
        assert_eq!(why, want);
        assert!(why.len() <= 48 && !id(&why), "short, no ID: {why}");
    }
    // A note below the triangle: the default moves it up; its why says so.
    let mut a = Arrangement::empty();
    let tri = a.lanes.iter().position(|l| l.voice == chip::voice::VoiceKind::Triangle).unwrap();
    a.lanes[tri].role = Some(Role::Bass);
    let id = a.add_clip(tri, 0, TICKS_PER_BAR);
    let c = a.clip_mut(id).unwrap();
    c.notes = vec![note(1, 0, 20)];
    c.next_note_id = 2;
    let c = ui::checker::adapter::check_project(&a, Target::FamicomVrc6, 0.0, false);
    let r = fixes::rows(&a, &c).into_iter().find(|r| r.key.1 == Kind::TooLow).expect("the low note's row");
    assert_eq!(r.why, "Bass: an octave up keeps every note");
}

/// A checker ID (N-01, K-06 …) anywhere in `s`.
fn regex_free_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.windows(4).any(|w| b"CNKDST".contains(&w[0]) && w[1] == b'-' && w[2].is_ascii_digit() && w[3].is_ascii_digit())
}

/// A row with a single fix shows it as a sentence, not as a lone radio
/// button; its Apply still applies it. A row with choices keeps its radios.
#[test]
fn a_single_fix_is_a_sentence() {
    let mut app = App::new();
    let rows = app.rows();
    let wide = rows.iter().position(|r| r.key.1 == Kind::Wide).expect("the wide row");
    let chord = rows.iter().position(|r| r.key.1 == Kind::Chord).expect("the chord row");
    assert_eq!(rows[wide].words().iter().filter(|w| w.as_str() == "The fix: play one voice.").count(), 1);
    assert!(!rows[wide].words().iter().any(|w| w == "Play one voice"), "no radio's label");
    app.send(AppEvent::FixOpen);
    app.draw();
    app.draw();
    assert!(app.bounds(&format!("fix-one-{wide}")).is_some(), "the sentence is drawn");
    assert!(app.bounds(&format!("fix-opt-{wide}-0")).is_none(), "no lone radio button");
    assert!(app.bounds(&format!("fix-opt-{chord}-1")).is_some(), "the chord row keeps its choices");
    app.press(&format!("fix-apply-{wide}"));
    assert_eq!(app.s.arrangement.with_untracked(|a| a.lanes[1].unison.voices), 1, "Apply plays one voice");
}

/// The report (Details…) opens from the fix list and has no Fit: its
/// buttons are the rows' Go to and Close only.
#[test]
fn details_opens_the_report_and_it_has_no_fit() {
    let mut app = App::new();
    app.send(AppEvent::FixOpen);
    app.draw();
    let before = app.buttons();
    app.press("fix-details");
    assert!(app.s.report_open.get_untracked(), "Details… opens the report");
    app.draw();
    app.draw();
    let s = app.s;
    let list = s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| ui::checker::panel::rows(a, c)));
    assert!(list.iter().any(|r| r.fit.is_some()), "the checker still has a fix for a row (the list's)");
    let added = app.buttons().into_iter().filter(|e| !before.contains(e)).count();
    let go_to = list.iter().filter(|r| r.can_jump).count();
    assert_eq!(added, go_to + 1, "Go to per row and Close; no Fit, no Fit all");
}

/// The extra chip's segment reads "NES + CHIP" and fits its 108 px segment
/// with 8 px or more each side, at 100 % and 150 % (Inter 700 12, .06em).
#[test]
fn nes_plus_chip_fits_its_segment() {
    let word = ui::side::console_word(Target::FamicomVrc6);
    assert_eq!(word, "NES + CHIP");
    for s in [1.0f32, 1.5] {
        let f = gfx::font(Face::Bold, 12.0 * s);
        let w = gfx::tracked_width(word, &f, 0.06 * 12.0 * s) / s;
        let room = ui::theme::tokens::SWITCH_SEG_W - 16.0;
        assert!(w <= room, "{word} is {w:.1} px at {s}: room {room}");
        eprintln!("{word}: {w:.1} px of {} at {:.0} %", ui::theme::tokens::SWITCH_SEG_W, s * 100.0);
    }
}
