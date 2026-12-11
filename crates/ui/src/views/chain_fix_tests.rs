//! DCF2 (the batch 4 review's F1, F2, F7) on the real interface: the whole
//! app with no window, in a process of its own (as `chain_app_tests`),
//! drawn into an off-screen surface so the views register what they drew.
//! - F1: a device dropped where the device panel (or Main's row) was, after
//!   it closed, doesn't land in the chain shown last.
//! - F2: Main's header clicked while the piano roll is open shows Main's
//!   chain, and a double-clicked audio effect goes on Main.
//! - F7: the checker's device marks show on the device's title bar.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;
use vizia::vg;

use crate::automation::AutoOwner;
use crate::devices::{AudioEffect, Chain, Kind};
use crate::views::chain::{self, ChainView};
use crate::{AppEvent, AppState, Signals};

const CHILD: &str = "CARTWAVE_TEST_DCF2_CHILD";
const W: f32 = 2400.0;
const H: f32 = 1000.0;

fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env("CARTWAVE_AUDIO", "0")
        .env_remove("CARTWAVE_NO_AUTO_KEYS")
        .env_remove("CARTWAVE_BROWSER_W")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    println!("{text}");
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    fn open() -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), W, H);
        app.lay_out();
        app.send(AppEvent::Tick);
        app
    }

    /// Lays out and draws (the views register their drop places as they draw).
    fn lay_out(&mut self) {
        for _ in 0..3 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.ev.flush_events(self.cx.context(), |_| {});
        }
        let mut a = vg::surfaces::raster_n32_premul((W as i32, H as i32)).unwrap();
        let mut b = vg::surfaces::raster_n32_premul((W as i32, H as i32)).unwrap();
        self.cx.context().needs_redraw(Entity::root());
        self.cx.draw(Entity::root(), &mut a, &mut b);
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.ev.flush_events(self.cx.context(), |_| {});
        self.lay_out();
        self.cx.with_current(Entity::root(), |cx| cx.emit(AppEvent::Tick));
        self.ev.flush_events(self.cx.context(), |_| {});
        self.lay_out();
    }

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.ev.flush_events(self.cx.context(), |_| {});
        self.lay_out();
    }

    fn click(&mut self, x: f32, y: f32) {
        self.window(WindowEvent::MouseMove(x, y));
        self.window(WindowEvent::MouseDown(MouseButton::Left));
        self.window(WindowEvent::MouseUp(MouseButton::Left));
    }

    fn double_click(&mut self, x: f32, y: f32) {
        self.click(x, y);
        self.window(WindowEvent::MouseDown(MouseButton::Left));
        self.window(WindowEvent::MouseDoubleClick(MouseButton::Left));
        self.window(WindowEvent::MouseUp(MouseButton::Left));
    }

    fn drag(&mut self, from: (f32, f32), to: (f32, f32)) {
        self.window(WindowEvent::MouseMove(from.0, from.1));
        self.window(WindowEvent::MouseDown(MouseButton::Left));
        for k in 1..=8 {
            let t = k as f32 / 8.0;
            self.window(WindowEvent::MouseMove(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t));
        }
        self.window(WindowEvent::MouseUp(MouseButton::Left));
    }

    fn key(&mut self, code: Code, key: Key) {
        self.window(WindowEvent::KeyDown(code, Some(key.clone())));
        self.window(WindowEvent::KeyUp(code, Some(key)));
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    fn signals(&mut self) -> Signals {
        self.state(|s| s.s)
    }

    fn find<V: View>(&mut self) -> Option<BoundingBox> {
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let e = {
            let ecx = EventContext::new(c);
            all.into_iter().find(|e| ecx.get_view_with::<V>(*e).is_some())
        }?;
        Some(self.cx.cache().get_bounds(e))
    }

    fn bounds<V: View>(&mut self) -> BoundingBox {
        self.find::<V>().expect("the view is built")
    }

    /// Track 1's chain and Main's chain.
    fn chains(&mut self) -> (Chain, Chain) {
        self.state(|s| s.s.arrangement.with_untracked(|a| (a.lanes[0].devices.clone(), a.main_devices.clone())))
    }

    fn browser_section(&mut self, label: &str) {
        let b = self.bounds::<crate::views::browser::LibraryView>();
        let entries = ["Sounds", "Drums", "Instruments", "Audio Effects", "MIDI Effects"];
        let k = entries.iter().position(|e| *e == label).unwrap() as f32;
        self.click(b.x + 40.0, b.y + 28.0 + 24.0 + 28.0 + 24.0 * k + 12.0);
    }

    fn browser_row(&mut self, i: usize) -> (f32, f32) {
        let b = self.bounds::<crate::views::browser::LibraryView>();
        (b.x + 150.0 + 60.0, b.y + 28.0 + 24.0 * i as f32 + 12.0)
    }

    /// Track 1's first clip.
    fn first_clip(&mut self) -> u32 {
        self.state(|s| s.s.arrangement.with_untracked(|a| a.clips.iter().find(|c| c.lane == 0).map(|c| c.id))).expect("setup: track 1 has a clip")
    }
}

const DELAY: Kind = Kind::Audio(AudioEffect::Delay);

#[test]
fn a_drop_never_lands_in_a_chain_that_is_gone() {
    in_child("views::chain::fix_tests::drops_in_its_own_process");
}

#[test]
fn drops_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    app.send(AppEvent::SelectTrack(0, crate::edit::TrackPick::Only));
    let s = app.signals();
    let t0 = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].id));
    let ch = app.bounds::<ChainView>();
    // A place in the chain's row, right of the instrument.
    let (x, y) = (ch.x + ch.w - 40.0, ch.y + 40.0);
    assert_eq!(chain::drop_at(&s, x, y, DELAY).map(|d| d.0), Some(AutoOwner::Track(t0)), "setup: the open panel takes the drop");

    // 1. The panel closes (nothing selected): its place answers no more.
    app.key(Code::Escape, Key::Escape);
    app.send(AppEvent::Tick);
    assert!(app.find::<ChainView>().is_none(), "setup: the panel closed");
    assert_eq!(chain::drop_at(&s, x, y, DELAY), None, "no chain where the panel was");
    // A real drag from the browser to that place: not on the last shown track.
    app.browser_section("Audio Effects");
    let delay = app.browser_row(2);
    app.drag(delay, (x, y));
    assert!(app.chains().0.is_empty(), "the Delay didn't go on track 1 (the chain shown last)");
    // The pointer off the panel's place (a panel waits to open under it).
    app.window(WindowEvent::MouseMove(W * 0.5, 120.0));

    // 2. The piano roll open: a drop on it lands in no chain.
    app.send(AppEvent::SelectTrack(0, crate::edit::TrackPick::Only));
    let ch = app.bounds::<ChainView>();
    let (x, y) = (ch.x + ch.w - 40.0, ch.y + 40.0);
    assert!(chain::drop_at(&s, x, y, DELAY).is_some(), "setup: the panel is back");
    let clip = app.first_clip();
    app.send(AppEvent::OpenPiano(clip));
    assert!(s.piano_open.get_untracked() && app.find::<ChainView>().is_none(), "setup: the piano roll replaced the panel");
    assert_eq!(chain::drop_at(&s, x, y, DELAY), None, "no chain under the piano roll");
    app.key(Code::Escape, Key::Escape);

    // 3. Main's row in the mixer view (not drawn there): no drop on Main.
    app.send(AppEvent::ShowMixer(false));
    let mh = app.bounds::<crate::views::main_track::MainHeader>();
    let (mx, my) = (mh.x + mh.w * 0.5, mh.y + mh.h * 0.5);
    assert!(crate::views::browser::over_main(&s, mx, my), "setup: Main's header takes a drop");
    app.send(AppEvent::ShowMixer(true));
    assert!(app.find::<crate::views::main_track::MainHeader>().is_none(), "setup: the mixer view has no Main row");
    assert!(!crate::views::browser::over_main(&s, mx, my), "no Main where its row was");
    app.send(AppEvent::ShowMixer(false));
}

#[test]
fn main_from_the_piano_roll_shows_mains_chain() {
    in_child("views::chain::fix_tests::main_in_its_own_process");
}

#[test]
fn main_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    app.send(AppEvent::SelectTrack(0, crate::edit::TrackPick::Only));
    let clip = app.first_clip();
    app.send(AppEvent::OpenPiano(clip));
    let s = app.signals();
    assert!(s.piano_open.get_untracked(), "setup: the piano roll is open");
    let mh = app.bounds::<crate::views::main_track::MainHeader>();
    // Where `chain_app_tests` clicks it (clear of PEAK and the fader).
    app.click(mh.x + mh.w - 24.0, mh.y + 60.0);
    app.send(AppEvent::Tick);
    assert!(!s.piano_open.get_untracked() && app.find::<ChainView>().is_some(), "the device panel replaced the piano roll");
    assert!(chain::main_shown(), "Main's chain shows (one click)");
    assert_eq!(chain::owner_shown(&s), Some(AutoOwner::Main));
    // A double-clicked audio effect goes on Main, not on the track.
    app.browser_section("Audio Effects");
    let limiter = app.browser_row(1);
    app.double_click(limiter.0, limiter.1);
    let (t, m) = app.chains();
    assert_eq!(m.iter().map(|d| d.kind.name()).collect::<Vec<_>>(), ["Limiter"], "Limiter on Main");
    assert!(t.is_empty(), "the track unchanged");
    // A new selection shows the track's chain again.
    app.send(AppEvent::SelectTrack(1, crate::edit::TrackPick::Only));
    assert!(!chain::main_shown());
}

// ───────────────────────── F7: the device marks ─────────────────────────

use crate::devices::Device;
use crate::views::chain::{mark_at, render_card, Card};
use crate::views::chrome::{WARN_H, WARN_INK, WARN_W};

/// A card drawn as an image, and its pixels (RGBA, unpremultiplied-enough
/// for an opaque test: the card is opaque where the mark is).
fn card_pixels(d: &Device, card: Card, s: f32) -> (i32, i32, Vec<u8>) {
    let mut host = vg::surfaces::raster_n32_premul((8, 8)).unwrap();
    let w = super::fx::layout(d.kind).width();
    let img = render_card(host.canvas(), d, w, card, s).expect("the card draws");
    let (iw, ih) = (img.width(), img.height());
    let info = vg::ImageInfo::new(
        (iw, ih),
        vg::ColorType::RGBA8888,
        vg::AlphaType::Unpremul,
        None,
    );
    let mut px = vec![0u8; (iw * ih * 4) as usize];
    assert!(img.read_pixels(&info, &mut px, (iw * 4) as usize, (0, 0), vg::image::CachingHint::Allow));
    (iw, ih, px)
}

/// The mark's amber pixels' box (image px), if any.
fn amber_box(iw: i32, ih: i32, px: &[u8]) -> Option<(i32, i32, i32, i32)> {
    let ink = WARN_INK;
    let c = |v: f32| (v * 255.0).round() as i32;
    let near = |p: &[u8]| (p[0] as i32 - c(ink.r)).abs() < 8 && (p[1] as i32 - c(ink.g)).abs() < 8 && (p[2] as i32 - c(ink.b)).abs() < 8 && p[3] > 200;
    let mut b: Option<(i32, i32, i32, i32)> = None;
    for y in 0..ih {
        for x in 0..iw {
            let i = ((y * iw + x) * 4) as usize;
            if near(&px[i..i + 4]) {
                b = Some(b.map_or((x, y, x, y), |(l, t, r, bt)| (l.min(x), t.min(y), r.max(x), bt.max(y))));
            }
        }
    }
    b
}

/// A marked card shows the amber mark in its title bar, right after the
/// name, at 100 % and 150 %; an unmarked one has no amber; the mark moves
/// nothing else in the title bar's left part (the Activator, the name's
/// start).
#[test]
fn a_marked_device_shows_the_mark_on_its_title_bar() {
    for kind in [Kind::Audio(AudioEffect::Delay), Kind::Audio(AudioEffect::Reverb), Kind::Midi(crate::devices::MidiKind::Chord)] {
        let d = Device::new(1, kind);
        for s in [1.0f32, 1.5] {
            let pad = (16.0 * s).ceil() as i32; // the card image's shadow room
            let (iw, ih, plain) = card_pixels(&d, Card::default(), s);
            assert_eq!(amber_box(iw, ih, &plain), None, "{kind:?} at {s}: no mark, no amber");
            let (_, _, marked) = card_pixels(&d, Card { marked: true, ..Card::default() }, s);
            let (l, t, r, b) = amber_box(iw, ih, &marked).unwrap_or_else(|| panic!("{kind:?} at {s}: the mark shows"));
            // In the title bar (40 px), after the name's start, inside the card.
            let (l, t, r, b) = ((l - pad) as f32 / s, (t - pad) as f32 / s, (r - pad + 1) as f32 / s, (b - pad + 1) as f32 / s);
            assert!(t >= 0.0 && b <= super::fx::HEADER_H, "{kind:?} at {s}: in the title bar ({t}..{b})");
            assert!(l > chain::NAME_X && r < super::fx::layout(kind).width(), "{kind:?} at {s}: after the name, in the card ({l}..{r})");
            assert!(r - l <= WARN_W + 1.0 && b - t <= WARN_H + 1.0, "{kind:?} at {s}: the mark's size ({l}..{r} × {t}..{b})");
            // Where `mark_at` says, for the name's drawn width (the
            // triangle's anti-aliased tip and sides fall outside the amber test).
            let f = super::gfx::font(super::gfx::Face::SemiBold, 13.0);
            let (mx, my) = mark_at(super::gfx::text_width(&f, kind.name()));
            assert!((l - mx).abs() <= 3.0 && (t - my).abs() <= 4.0, "{kind:?} at {s}: at ({mx}, {my}), drawn at ({l}, {t})");
            // Left of the name nothing changed (the Activator, the name's start).
            let x_end = ((chain::NAME_X + 8.0) * s) as i32 + pad;
            for y in 0..ih {
                for x in 0..x_end {
                    let i = ((y * iw + x) * 4) as usize;
                    assert_eq!(plain[i..i + 4], marked[i..i + 4], "{kind:?} at {s}: pixel ({x}, {y}) left of the name changed");
                }
            }
        }
    }
}

#[test]
fn the_checkers_marks_reach_the_device() {
    in_child("views::chain::fix_tests::marks_in_its_own_process");
}

/// An audio effect on a console part is the checker's K-07 mark on that
/// device (DC8): the chain view marks that device only, its title's hover
/// line says the checker's words, and the Studio side marks nothing.
#[test]
fn marks_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    let s = app.signals();
    app.send(AppEvent::SelectTrack(0, crate::edit::TrackPick::Only));
    let t = AutoOwner::Track(app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes[0].id)));
    use crate::devices::events::DeviceEvent;
    app.send(AppEvent::Device(DeviceEvent::Add { owner: t, kind: Kind::Midi(crate::devices::MidiKind::Scale), at: None }));
    app.send(AppEvent::Device(DeviceEvent::Add { owner: t, kind: DELAY, at: None }));
    let (chain_now, _) = app.chains();
    let (scale, delay) = (chain_now.midi[0].id, chain_now.audio[0].id);
    // The checker as the app runs it (it may not have run yet in a test).
    let checked = app.state(|st| st.s.arrangement.with_untracked(|a| crate::checker::adapter::check_project(a, crate::state::Target::FamicomVrc6, 0.0, false)));
    s.checked.set(std::sync::Arc::new(checked));
    assert!(s.checked.with_untracked(|c| c.device_at_marked(0, 1)), "setup: K-07 on the Delay (place 1: Scale, Delay)");
    assert!(chain::device_marked(&s, t, delay), "the Delay is marked");
    assert!(!chain::device_marked(&s, t, scale), "the Scale is not");
    let words = chain::device_mark_words(&s, t, delay);
    assert!(words.iter().any(|w| w.contains("Delay is left out on the NES side")), "the checker's words: {words:?}");
    assert!(!chain::device_marked(&s, AutoOwner::Main, delay), "Main's devices are never marked");
    // The title bar's hover line leads with the mark's words.
    let ch = app.bounds::<ChainView>();
    let row = app.state(|st| st.s.arrangement.with_untracked(|a| chain::Row::of(a, t).unwrap()));
    let inst = app.bounds::<crate::views::device::DeviceView>();
    let dx = inst.x - row.inst.unwrap().0 + row.slot(delay).unwrap().x;
    app.window(WindowEvent::MouseMove(dx + 100.0, ch.y + 20.0));
    let help = app.state(|st| st.s.hover_help.get_untracked());
    assert!(help.starts_with('\u{26A0}') && help.contains("Delay is left out on the NES side"), "the hover line: {help}");
    // The Studio side shows no marks.
    s.side.set(crate::parts::Side::Studio);
    assert!(!chain::device_marked(&s, t, delay), "no mark on the Studio side");
}
