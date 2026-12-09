//! SN4 job 2 (Studio | NES spec §2, §4): the whole app, laid out without a
//! window, drawn and clicked. On the NES side the banner shows (40 px under
//! the top bar, over the parts and lanes) when something differs, with the
//! fix list's row count, and Show me opens the list; a chord's other notes
//! are drawn at 30 %; a click on a tag or on the part's ⚠ opens the list
//! scrolled to that row, and a picked choice keeps the list where it was.
//! The Studio side shows no banner and no marks at all.

use std::sync::Once;

use ui::fixes;
use ui::nes_marks;
use ui::parts::Side;
use ui::state::{Arrangement, Target, TICKS_PER_BAR};
use ui::theme::tokens::Rgba;
use ui::views::clip::{draw_clip_body, ClipAnim, ClipPaint};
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
    /// NES + extra chip, the legacy tracks on their voices; `song` fills it.
    fn new(song: impl FnOnce(&mut Arrangement)) -> App {
        static ENV: Once = Once::new();
        ENV.call_once(|| {
            let dir = std::env::temp_dir().join(format!("cartwave-nes-lanes-{}", std::process::id()));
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
            song(a);
        });
        app.send(AppEvent::Commit);
        app.send(AppEvent::Tick);
        app.draw("start");
        app
    }

    /// A chord on Pulse 1 (bar 2): the C and E are left out, the G plays.
    fn chord() -> App {
        App::new(|a| {
            let id = a.add_clip(0, TICKS_PER_BAR, TICKS_PER_BAR);
            let c = a.clip_mut(id).unwrap();
            c.notes = vec![note(1, 0, 60), note(2, 0, 64), note(3, 0, 67)];
            c.next_note_id = 4;
        })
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

    /// Draws the window; returns its pixels (RGBA) and keeps a PNG in the
    /// build folder's `tmp` (`nes_lanes_<name>.png`).
    fn draw(&mut self, name: &str) -> Vec<u8> {
        self.cx.needs_refresh(Entity::root());
        self.frame();
        let [a, b] = &mut self.surfaces;
        self.cx.draw(Entity::root(), a, b);
        let img = a.image_snapshot();
        let png = img.encode(None, vg::EncodedImageFormat::PNG, None).unwrap();
        std::fs::write(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("nes_lanes_{name}.png")), png.as_bytes()).unwrap();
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
        self.draw("side");
    }

    fn rows(&self) -> Vec<fixes::Row> {
        let s = self.s;
        s.arrangement.with_untracked(|a| s.checked.with_untracked(|c| fixes::rows(a, c)))
    }
}

/// Pixels of the amber (`#F0A23A`) in the rect, within a small tolerance.
fn amber_in(px: &[u8], (x0, y0, x1, y1): (f32, f32, f32, f32)) -> usize {
    let mut n = 0;
    for y in y0.max(0.0) as usize..(y1.min(H)) as usize {
        for x in x0.max(0.0) as usize..(x1.min(W)) as usize {
            let p = &px[(y * W as usize + x) * 4..][..3];
            if p[0].abs_diff(0xF0) <= 8 && p[1].abs_diff(0xA2) <= 8 && p[2].abs_diff(0x3A) <= 8 {
                n += 1;
            }
        }
    }
    n
}

/// The banner shows on the NES side when something differs: 40 px tall,
/// right under the top bar, over the parts and lanes (they move down by its
/// height); its count is the fix list's row count; Show me opens the list.
#[test]
fn the_banner_shows_on_the_nes_side_with_the_lists_count() {
    let mut app = App::chord();
    assert_eq!(app.s.side.get_untracked(), Side::Nes);
    let rows = app.rows().len();
    assert_eq!(rows, 1);
    assert_eq!(app.s.nes.with_untracked(|m| m.rows), rows, "the count is the fix list's rows");
    let (bx, by, bw, bh) = app.bounds("nes-banner").expect("the banner");
    assert_eq!(bh, ui::views::banner::HEIGHT);
    let (_, ay, _, _) = app.bounds("arrangement").unwrap();
    assert!(ay >= by + bh, "the lanes start under the banner: {ay} vs {}", by + bh);
    let (lx, _, lw, _) = app.bounds("arrangement").unwrap();
    assert!(bx <= lx && bx + bw >= lx + lw, "over the parts and lanes");
    assert!(app.bounds("nes-banner-count").is_some() && app.bounds("nes-banner-text").is_some());
    // Show me opens the fix list, under the banner.
    app.press("nes-banner-show");
    assert!(app.s.fix_open.get_untracked());
    app.draw("show-me");
    let (_, py, _, _) = app.bounds("fix-panel").expect("the panel");
    assert!(py >= by + bh, "the list sits under the banner: {py}");
}

/// No banner on the Studio side; flipping back brings it back. While the
/// Overview shows, the banner lies over its row and flipping sides leaves
/// the lanes where they are (MS6 F15, hub decision R20-D17); with the
/// Overview off, the lanes move by the band. Nothing differs: no banner,
/// and the lanes sit right under the top bar.
#[test]
fn the_banner_hides_on_the_studio_side_and_when_nothing_differs() {
    let mut app = App::chord();
    assert!(app.s.settings.with_untracked(|st| st.show_overview), "the Overview shows by default");
    let (_, with_banner, _, _) = app.bounds("arrangement").unwrap();
    app.side(Side::Studio);
    assert!(app.bounds("nes-banner").is_none(), "no banner on the Studio side");
    let (_, without, _, _) = app.bounds("arrangement").unwrap();
    assert_eq!(with_banner, without, "the Overview shows: the lanes stay where they are");
    app.side(Side::Nes);
    assert!(app.bounds("nes-banner").is_some());
    // The Overview off (the signal only: nothing saved for the other tests).
    app.s.settings.update(|st| st.show_overview = false);
    app.send(AppEvent::Tick);
    app.draw("no-overview");
    let (_, with_banner_row, _, _) = app.bounds("arrangement").unwrap();
    app.side(Side::Studio);
    let (_, without_row, _, _) = app.bounds("arrangement").unwrap();
    assert_eq!(with_banner_row - without_row, ui::views::banner::HEIGHT, "the Overview off: the lanes move up by the band");
    app.side(Side::Nes);
    assert!(app.bounds("nes-banner").is_some());
    app.s.settings.update(|st| st.show_overview = true);
    app.send(AppEvent::Tick);
    app.draw("overview-back");
    let mut clean = App::new(|a| {
        let id = a.add_clip(0, 0, TICKS_PER_BAR);
        let c = a.clip_mut(id).unwrap();
        c.notes = vec![note(1, 0, 60)];
        c.next_note_id = 2;
    });
    assert_eq!(clean.rows().len(), 0);
    assert!(clean.bounds("nes-banner").is_none(), "nothing differs: no banner");
    assert_eq!(clean.bounds("arrangement").unwrap().1, without);
}

/// A faint note is the note's colour at 30 % over the clip: measured on the
/// drawn clip against the same note drawn in full.
#[test]
fn a_faint_note_is_drawn_at_30_percent() {
    let (w, h) = (200, 60);
    let mut surface = vg::surfaces::raster_n32_premul((w, h)).unwrap();
    let c = surface.canvas();
    c.clear(vg::Color::from_rgb(14, 14, 14));
    // One pitch, two notes: id 1 in full (x 20..44), id 2 faint (x 100..124).
    let notes = [note(1, 200, 60), ui::notes::Note { id: 2, ..note(2, 1000, 60) }];
    let notes = notes.map(|n| ui::notes::Note { len: 240, ..n });
    let p = ClipPaint {
        rect: vg::Rect::from_xywh(0.0, 0.0, 200.0, 60.0),
        color: Rgba::hex(0x4FB8C9),
        name: "Clip",
        inst: None,
        notes: &notes,
        len_ticks: 1920,
        anim: ClipAnim::default(),
        px_per_tick: 0.1,
        visible: (0.0, 200.0),
        scale: 1.0,
        marked: false,
        fixed: false,
        faint: nes_marks::Faint::Some(&[2]),
    };
    draw_clip_body(c, &p);
    let info = vg::ImageInfo::new((w, h), vg::ColorType::RGBA8888, vg::AlphaType::Premul, None);
    let mut px = vec![0u8; (w * h * 4) as usize];
    assert!(c.read_pixels(&info, &mut px, (w * 4) as usize, (0, 0)));
    let at = |x: i32, y: i32| -> [f32; 3] {
        let i = ((y * w + x) * 4) as usize;
        [px[i] as f32, px[i + 1] as f32, px[i + 2] as f32]
    };
    // The notes' row: the brightest row under the full note.
    let y = (20..58).max_by_key(|&y| at(32, y).iter().sum::<f32>() as u32).unwrap();
    let (full, faint, body) = (at(32, y), at(112, y), at(72, y));
    let ch = (0..3).max_by(|&a, &b| (full[a] - body[a]).abs().total_cmp(&(full[b] - body[b]).abs())).unwrap();
    let ratio = (faint[ch] - body[ch]) / (full[ch] - body[ch]);
    assert!((full[ch] - body[ch]).abs() > 40.0, "the full note stands out: {full:?} on {body:?}");
    assert!((ratio - nes_marks::FAINT_ALPHA).abs() < 0.06, "faint at 30 %: {ratio} ({faint:?}, full {full:?}, body {body:?})");
}

/// On the NES side the chord's C and E are faint (their ids), its clip
/// carries the tag in words, and the part has a row (its ⚠); the Studio side
/// draws no amber anywhere under the top bar (no tag, no ring, no mark).
#[test]
fn the_studio_side_shows_no_marks_and_the_nes_side_does() {
    let mut app = App::chord();
    let clip = app.s.arrangement.with_untracked(|a| a.clips[0].id);
    let m = app.s.nes.get_untracked();
    assert_eq!(m.faint(clip), nes_marks::Faint::Some(&[1, 2]));
    assert_eq!(m.tags.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(), vec!["Chord: the NES plays 1 note"]);
    assert!(m.lane_row(0).is_some());
    let px = app.draw("nes");
    let (_, top, _, _) = app.bounds("nes-banner").unwrap();
    let below = (0.0, top + ui::views::banner::HEIGHT, W, H - 24.0);
    let nes = amber_in(&px, below);
    let tag_at = app.s.arrangement.with_untracked(|a| ui::views::arrangement::tag_rect(a, &m.tags[0])).expect("the tag fits");
    let (lx, ly, _, _) = app.bounds("arrangement").unwrap();
    let tag = (lx + tag_at.0, ly + tag_at.1, lx + tag_at.0 + tag_at.2, ly + tag_at.1 + tag_at.3);
    assert!(amber_in(&px, tag) > 40, "the tag is drawn: {}", amber_in(&px, tag));
    assert!(nes > 100, "the NES side's marks: {nes} amber pixels");
    app.side(Side::Studio);
    assert_eq!(*app.s.nes.get_untracked(), nes_marks::NesMarks::default());
    let px = app.draw("studio");
    assert_eq!(amber_in(&px, (0.0, top, W, H - 24.0)), 0, "the Studio side shows no marks at all");
}

/// A click on the tag opens the list at the chord's row; a click on the ⚠
/// after the part's name opens it at the part's first row (the badge is the
/// voice menu: d-2026-12-08-20, tested in `fix_list_owner_changes.rs`).
#[test]
fn a_click_on_a_tag_or_a_badge_opens_the_list_at_its_row() {
    let mut app = App::chord();
    let t = app.s.nes.with_untracked(|m| m.tags[0].clone());
    let r = app.s.arrangement.with_untracked(|a| ui::views::arrangement::tag_rect(a, &t)).unwrap();
    let (lx, ly, _, _) = app.bounds("arrangement").unwrap();
    app.click((lx + r.0 + r.2 * 0.5, ly + r.1 + r.3 * 0.5));
    assert!(app.s.fix_open.get_untracked(), "the tag opens the list");
    assert_eq!(app.s.arrangement.with_untracked(|a| a.selection.len()), 0, "the click is the tag's, not the clip's");
    app.send(AppEvent::FixClose);
    app.draw("closed");
    assert!(!app.s.fix_open.get_untracked());
    let (wx, wy, ww, wh) = app.bounds_warn(0);
    app.click((wx + ww * 0.5, wy + wh * 0.5));
    assert!(app.s.fix_open.get_untracked(), "the part's ⚠ opens the list");
}

impl App {
    /// Track `lane`'s ⚠ after its name on screen (the header row's own geometry).
    fn bounds_warn(&mut self, lane: usize) -> (f32, f32, f32, f32) {
        let id = format!("track-row-{lane}");
        let (x, y, _, _) = self.bounds(&id).unwrap_or_else(|| panic!("{id}"));
        let b = ui::views::chrome::warn_box(&self.s, lane).expect("the part's ⚠");
        (x + b.0, y + b.1, b.2, b.3)
    }
}

/// Twenty rows (five parts, each a chord, a fader, a pan and a wide sound):
/// opened at the last row, the list is scrolled down to it; picking a
/// choice there keeps the list where it is (it went back to the top).
#[test]
fn the_list_opens_scrolled_to_the_row_and_stays_there_on_a_pick() {
    let mut app = App::new(|a| {
        for lane in [0usize, 1, 5, 6, 7] {
            let id = a.add_clip(lane, 0, TICKS_PER_BAR);
            let c = a.clip_mut(id).unwrap();
            c.notes = vec![note(1, 0, 60), note(2, 0, 64)];
            c.next_note_id = 3;
            let l = &mut a.lanes[lane];
            l.vol_db = -6.0;
            l.pan = -20;
            l.unison.voices = 3;
        }
    });
    let rows = app.rows();
    assert!(rows.len() >= 16, "{}", rows.len());
    let last = rows.len() - 1;
    let k = rows[last].key;
    app.send(AppEvent::FixOpenAt(k));
    for _ in 0..3 {
        app.draw("goto");
    }
    let (_, sy, _, sh) = app.bounds("fix-scroll").expect("the list");
    let (_, ry, _, rh) = app.bounds(&format!("fix-row-{last}")).expect("the row");
    let y = app.s.fix_scroll.get_untracked();
    assert!(y > 0.9, "scrolled to the last row: {y}");
    assert!(app.s.fix_goto.get_untracked().is_none(), "done once");
    // The row is in view (the boxes are laid out where they show).
    assert!(ry >= sy - 1.0 && ry + rh <= sy + sh + 1.0, "the row is in view: {ry} in {sy}..{}", sy + sh);
    // A pick near it (the last row with choices: a single fix is a
    // sentence, d-2026-12-08-20): the list doesn't jump back to the top.
    let pick = rows.iter().rposition(|r| r.choices.len() > 1).expect("a row with choices");
    app.press(&format!("fix-opt-{pick}-1"));
    assert!(app.s.fix_choices.with_untracked(|v| v.iter().any(|p| p.0 == rows[pick].key)), "the pick landed on the row");
    app.draw("picked");
    let after = app.s.fix_scroll.get_untracked();
    assert!((after - y).abs() < 0.05, "the list stays where it was: {y} then {after}");
}
