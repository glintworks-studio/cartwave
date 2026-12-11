//! DC4 on the real interface (the whole app with no window, in a process of
//! its own, as `devices::app_tests`), driven by pointer and key events at
//! the places the views lay out: the browser's Audio Effects and MIDI
//! Effects add by double-click to the selected track (and to Main once its
//! header is clicked; a MIDI effect never), the chain view switches,
//! reorders, removes and turns a knob, each one undo step.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::views::chain::{self, ChainView, ACT};
use crate::views::fx;
use crate::automation::AutoOwner;
use crate::devices::Chain;
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_DC4_CHILD";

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
        app.cx.set_window_size(Entity::root(), 2400.0, 1000.0);
        app.lay_out();
        app.send(AppEvent::Tick);
        app
    }

    fn lay_out(&mut self) {
        for _ in 0..3 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.ev.flush_events(self.cx.context(), |_| {});
        }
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

    /// The first view of type `V`: its bounds (physical = logical at 1×).
    fn bounds<V: View>(&mut self) -> BoundingBox {
        let c = self.cx.context();
        let all: Vec<Entity> = (&c.tree).into_iter().collect();
        let e = {
            let ecx = EventContext::new(c);
            all.into_iter().find(|e| ecx.get_view_with::<V>(*e).is_some()).expect("the view is built")
        };
        self.cx.cache().get_bounds(e)
    }

    /// Track 1's chain, Main's chain and the undo steps.
    fn now(&mut self) -> (Chain, Chain, usize) {
        self.state(|s| {
            let (t, m) = s.s.arrangement.with_untracked(|a| (a.lanes[0].devices.clone(), a.main_devices.clone()));
            (t, m, s.history.steps().0)
        })
    }

    fn names(c: &Chain) -> Vec<&'static str> {
        c.iter().map(|d| d.kind.name()).collect()
    }

    fn status(&mut self) -> String {
        self.state(|s| s.s.status.get_untracked())
    }

    /// The browser: the sidebar entry `label` (LIBRARY's entries, below
    /// COLLECTIONS' Favorites), then the content pane's row `i`.
    fn browser_section(&mut self, label: &str) {
        let b = self.bounds::<crate::views::browser::LibraryView>();
        let entries = ["Sounds", "Drums", "Instruments", "Audio Effects", "MIDI Effects"];
        let k = entries.iter().position(|e| *e == label).unwrap() as f32;
        // COLLECTIONS (28) · Favorites (24) · LIBRARY (28) · the entries (24 each).
        self.click(b.x + 40.0, b.y + 28.0 + 24.0 + 28.0 + 24.0 * k + 12.0);
    }

    fn browser_row(&mut self, i: usize) -> (f32, f32) {
        let b = self.bounds::<crate::views::browser::LibraryView>();
        (b.x + 150.0 + 60.0, b.y + 28.0 + 24.0 * i as f32 + 12.0)
    }
}

#[test]
fn the_chain_in_the_app_works_by_pointer_and_keys() {
    in_child("views::chain::app_tests::in_its_own_process");
}

#[test]
fn in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    app.send(AppEvent::SelectTrack(0, crate::edit::TrackPick::Only));
    app.send(AppEvent::Tick);
    let start = app.now();
    assert!(start.0.is_empty() && start.1.is_empty(), "setup: no devices");
    let ch = app.bounds::<ChainView>();
    assert!(ch.w > 0.0 && ch.h > 0.0, "setup: the device panel is open ({ch:?})");
    let inst0 = app.bounds::<crate::views::device::DeviceView>();
    assert_eq!(inst0.x, ch.x, "no devices: the instrument where it always was");

    // Double-click in Audio Effects: Delay, then Reverb, appended (23.2).
    app.browser_section("Audio Effects");
    let delay = app.browser_row(2);
    app.double_click(delay.0, delay.1);
    let n = app.now();
    assert_eq!(App::names(&n.0), ["Delay"], "Delay on the selected track");
    assert_eq!(n.2, start.2 + 1, "one undo step");
    let reverb = app.browser_row(3);
    app.double_click(reverb.0, reverb.1);
    assert_eq!(App::names(&app.now().0), ["Delay", "Reverb"]);
    // MIDI Effects: Chip Arp goes before the instrument, which moves right.
    app.browser_section("MIDI Effects");
    let arp = app.browser_row(0);
    app.double_click(arp.0, arp.1);
    let n = app.now();
    assert_eq!(App::names(&n.0), ["Chip Arp", "Delay", "Reverb"]);
    let arp_w = fx::layout(n.0.midi[0].kind).width();
    let inst = app.bounds::<crate::views::device::DeviceView>();
    assert_eq!(inst.x, ch.x + arp_w + chain::GAP, "the instrument after the MIDI effect");

    // The row: Chip Arp | instrument | Delay | Reverb (view x, scroll 0).
    let row = app.state(|s| s.s.arrangement.with_untracked(|a| chain::Row::of(a, AutoOwner::Track(a.lanes[0].id)).unwrap()));
    let card = |id: u32| row.slot(id).copied().unwrap();
    let (d_id, r_id) = (n.0.audio[0].id, n.0.audio[1].id);
    // Where the cards are now (the view may have scrolled a new one into
    // view): from the instrument's place.
    let x_of = |app: &mut App, id: u32| {
        let inst = app.bounds::<crate::views::device::DeviceView>();
        let row_inst = row.inst.unwrap().0;
        inst.x - row_inst + card(id).x
    };

    // The Activator switches Delay off: one step.
    let steps = app.now().2;
    let dx = x_of(&mut app, d_id);
    if dx + ACT.0 + 8.0 < ch.x + ch.w {
        app.click(dx + ACT.0 + 8.0, ch.y + ACT.1 + 8.0);
        let n = app.now();
        assert!(!n.0.audio[0].on, "Delay switched off");
        assert_eq!(n.2, steps + 1, "one undo step");
        app.click(dx + ACT.0 + 8.0, ch.y + ACT.1 + 8.0);
        assert!(app.now().0.audio[0].on, "and on again");
    } else {
        panic!("setup: Delay's card isn't in view at 2400 px ({dx} vs {})", ch.x + ch.w);
    }

    // Reverb's title bar dragged left of Delay: Reverb first, one step.
    let rx = x_of(&mut app, r_id);
    let steps = app.now().2;
    app.drag((rx + 80.0, ch.y + 20.0), (dx + 10.0, ch.y + 20.0));
    let n = app.now();
    assert_eq!(App::names(&n.0), ["Chip Arp", "Reverb", "Delay"], "reordered by its title bar");
    assert_eq!(n.2, steps + 1, "one undo step");

    // A knob dragged up: Delay's first knob (Beats) moves, one step at the end.
    let row = app.state(|s| s.s.arrangement.with_untracked(|a| chain::Row::of(a, AutoOwner::Track(a.lanes[0].id)).unwrap()));
    let inst = app.bounds::<crate::views::device::DeviceView>();
    let dcard = row.slot(d_id).copied().unwrap();
    let dxx = inst.x - row.inst.unwrap().0 + dcard.x;
    let lay = fx::layout(dcard.kind);
    let beats = lay.cells.iter().find(|c| dcard.kind.params()[c.param].key == "beats").copied().unwrap();
    let (kx, ky, kw, kh) = lay.control_rect(&beats, &dcard.kind.params()[beats.param]);
    let (cx0, cy0) = (dxx + kx + kw * 0.5, ch.y + ky + kh * 0.5);
    let steps = app.now().2;
    let before = app.now().0.audio[1].values[beats.param];
    app.drag((cx0, cy0), (cx0, cy0 - 16.0));
    let n = app.now();
    let after = n.0.audio[1].values[beats.param];
    assert!(after > before, "Beats went up: {before} → {after}");
    assert_eq!(n.2, steps + 1, "one undo step for the whole drag");

    // Click Reverb's title bar, press Delete: removed, one step.
    let row = app.state(|s| s.s.arrangement.with_untracked(|a| chain::Row::of(a, AutoOwner::Track(a.lanes[0].id)).unwrap()));
    let inst = app.bounds::<crate::views::device::DeviceView>();
    let rxx = inst.x - row.inst.unwrap().0 + row.slot(r_id).unwrap().x;
    let steps = app.now().2;
    app.click(rxx + 80.0, ch.y + 20.0);
    app.key(Code::Delete, Key::Delete);
    let n = app.now();
    assert_eq!(App::names(&n.0), ["Chip Arp", "Delay"], "Delete removed the selected device");
    assert_eq!(n.2, steps + 1, "one undo step");
    app.send(AppEvent::Undo);
    assert_eq!(App::names(&app.now().0), ["Chip Arp", "Reverb", "Delay"], "Undo puts it back");

    // Main: a click on its header shows its chain (no instrument); Audio
    // Effects' Compressor goes there; a MIDI effect doesn't.
    let mh = app.bounds::<crate::views::main_track::MainHeader>();
    app.click(mh.x + mh.w - 24.0, mh.y + 60.0);
    assert!(chain::main_shown(), "Main's chain shows");
    let main_row = app.state(|s| s.s.arrangement.with_untracked(|a| chain::Row::of(a, AutoOwner::Main).unwrap()));
    assert_eq!(main_row.inst, None, "Main has no instrument");
    app.browser_section("Audio Effects");
    let comp = app.browser_row(0);
    app.double_click(comp.0, comp.1);
    let n = app.now();
    assert_eq!(App::names(&n.1), ["Compressor"], "Compressor on Main");
    assert_eq!(App::names(&n.0), ["Chip Arp", "Reverb", "Delay"], "the track unchanged");
    app.browser_section("MIDI Effects");
    let chord = app.browser_row(1);
    let steps = app.now().2;
    app.double_click(chord.0, chord.1);
    let n = app.now();
    assert_eq!((App::names(&n.1), n.2), (vec!["Compressor"], steps), "no MIDI effect on Main, no step");
    assert!(app.status().contains("Main takes audio effects only"), "the status says why: {}", app.status());
    // Selecting a track shows its chain again.
    app.send(AppEvent::SelectTrack(1, crate::edit::TrackPick::Only));
    assert!(!chain::main_shown(), "a track selected: its chain");
    assert!(chain::owner_shown(&app.state(|s| s.s)).is_some_and(|o| o != AutoOwner::Main));
}

#[test]
fn a_chain_wider_than_the_panel_scrolls() {
    in_child("views::chain::app_tests::scroll_in_its_own_process");
}

#[test]
fn scroll_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    app.cx.set_window_size(Entity::root(), 1600.0, 900.0);
    app.lay_out();
    app.send(AppEvent::SelectTrack(0, crate::edit::TrackPick::Only));
    let ch = app.bounds::<ChainView>();
    let t = app.state(|s| s.s.arrangement.with_untracked(|a| AutoOwner::Track(a.lanes[0].id)));
    use crate::devices::{AudioEffect, Kind};
    for k in [AudioEffect::Compressor, AudioEffect::Delay, AudioEffect::Reverb] {
        app.send(AppEvent::Device(crate::devices::events::DeviceEvent::Add { owner: t, kind: Kind::Audio(k), at: None }));
    }
    let row = app.state(|s| s.s.arrangement.with_untracked(|a| chain::Row::of(a, t).unwrap()));
    assert!(row.width > ch.w, "setup: the row ({}) is wider than the panel ({})", row.width, ch.w);
    // The last device added is scrolled into view: the instrument moved left.
    let inst = app.bounds::<crate::views::device::DeviceView>();
    let scroll = ch.x - inst.x;
    let last = row.audio.last().copied().unwrap();
    assert!(scroll > 0.0 && last.x + last.w - scroll <= ch.w + 0.5, "the new Reverb shows: scroll {scroll}, its end {}", last.x + last.w - scroll);
    // The wheel over a title bar scrolls back toward the start.
    let first = row.audio[0];
    let x = ch.x + first.x - scroll + 100.0;
    app.window(WindowEvent::MouseMove(x, ch.y + 20.0));
    app.window(WindowEvent::MouseScroll(0.0, 3.0));
    let inst2 = app.bounds::<crate::views::device::DeviceView>();
    assert!(inst2.x > inst.x, "the wheel scrolled the chain: {} → {}", inst.x, inst2.x);
    // A track with no effects never scrolls: the instrument where it was.
    app.send(AppEvent::SelectTrack(1, crate::edit::TrackPick::Only));
    assert_eq!(app.bounds::<crate::views::device::DeviceView>().x, ch.x);
}
