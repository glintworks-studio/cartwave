//! SR1: Ctrl+F, "kit", Down, Enter loads a kit on the selected Drums part
//! even when the app is busy (the song gate's step 3.3, run while the
//! machine was loaded). A busy app gets the last letters and the Down key in
//! one batch of window events: the field takes the letters, but the list
//! rebuilt its rows only after the toolkit's bindings ran, after Down had
//! already picked "the first result" from the rows of "k" (Kick-Drop
//! Triangle Bass). The search also ranks what loads on the selected part
//! first among equal name matches (Live 4.2: Ctrl+F, type, Down, Enter).
//! The whole app with no window, sent the window events a person's keys make.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::bank;
use crate::AppState;

const CHILD: &str = "CARTWAVE_TEST_SEARCH_KEYS_CHILD";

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
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    fn open() -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), 1440.0, 920.0);
        app.lay_out();
        let s = app.cx.context().data::<AppState>().s;
        if !s.browser_open.get_untracked() {
            s.browser_open.set(true);
        }
        app.lay_out();
        app
    }

    fn lay_out(&mut self) {
        for _ in 0..3 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.ev.flush_events(self.cx.context(), |_| {});
        }
    }

    /// A key as the window system sends it, queued (not yet handled).
    fn queue_key(&mut self, code: Code, ch: Option<char>) {
        let key = ch.map(|c| Key::Character(c.to_string()));
        self.cx.emit_window_event(Entity::root(), WindowEvent::KeyDown(code, key.clone()));
        if let Some(c) = ch {
            self.cx.emit_window_event(Entity::root(), WindowEvent::CharInput(c));
        }
        self.cx.emit_window_event(Entity::root(), WindowEvent::KeyUp(code, key));
    }

    /// Handles what's queued, as one batch, then lays out.
    fn handle(&mut self) {
        self.ev.flush_events(self.cx.context(), |_| {});
        self.lay_out();
    }

    fn ctrl_f(&mut self) {
        *self.cx.modifiers() = if cfg!(target_os = "macos") { Modifiers::SUPER } else { Modifiers::CTRL };
        // With Ctrl held the window system sends no character.
        let key = Some(Key::Character("f".to_string()));
        self.cx.emit_window_event(Entity::root(), WindowEvent::KeyDown(Code::KeyF, key.clone()));
        self.cx.emit_window_event(Entity::root(), WindowEvent::KeyUp(Code::KeyF, key));
        self.ev.flush_events(self.cx.context(), |_| {});
        *self.cx.modifiers() = Modifiers::empty();
        self.lay_out();
    }

    fn s(&mut self) -> crate::Signals {
        self.cx.context().data::<AppState>().s
    }

    /// The part on the noise voice (the new NES project's Drums), selected.
    fn select_drums(&mut self) -> usize {
        let s = self.s();
        let lane = s.arrangement.with_untracked(|a| a.lanes.iter().position(|l| l.channel == Some(3)));
        let lane = lane.unwrap_or_else(|| panic!("setup: no part on the noise voice: {:?}", s.arrangement.with_untracked(|a| a.lanes.iter().map(|l| (l.name.clone(), l.channel)).collect::<Vec<_>>())));
        s.lane_sel.set(lane);
        self.lay_out();
        lane
    }

    /// The part selected, Ctrl+F, the query in the field, Down: the
    /// preset Down selects.
    fn first_result(&mut self, lane: usize, q: &str) -> &'static bank::Preset {
        let s = self.s();
        s.lane_sel.set(lane);
        s.browser_sel.set(None);
        self.lay_out();
        self.ctrl_f();
        s.browser_query.set(q.into());
        self.lay_out();
        self.queue_key(Code::ArrowDown, None);
        self.handle();
        s.browser_sel.get_untracked().and_then(bank::get).unwrap_or_else(|| panic!("\"{q}\": Down selected no preset"))
    }

    fn instrument(&mut self, lane: usize) -> String {
        self.s().arrangement.with_untracked(|a| a.instruments.lane(lane).map(|i| i.name.clone()).unwrap_or_default())
    }
}

fn letter(c: char) -> Code {
    match c {
        'k' => Code::KeyK,
        'i' => Code::KeyI,
        't' => Code::KeyT,
        'c' => Code::KeyC,
        _ => unreachable!("{c}"),
    }
}

#[test]
fn kit_down_enter_loads_a_kit_on_drums_when_the_keys_come_in_one_batch() {
    in_child("search_keys_tests::kit_down_enter_in_its_own_process");
}

#[test]
fn kit_down_enter_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    let drums = app.select_drums();
    let before = app.instrument(drums);
    app.ctrl_f();
    // "k" on its own frame; then the app is busy: "i", "t" and Down arrive
    // together (the song gate's log: rows for "k", then for "kit", then
    // Kick-Drop Triangle Bass selected).
    app.queue_key(letter('k'), Some('k'));
    app.handle();
    for c in ['i', 't'] {
        app.queue_key(letter(c), Some(c));
    }
    app.queue_key(Code::ArrowDown, None);
    app.handle();
    let s = app.s();
    assert_eq!(s.browser_query.get_untracked(), "kit", "setup: the field took the letters");
    let sel = s.browser_sel.get_untracked().and_then(bank::get).map(|p| p.name.clone());
    let name = sel.clone().unwrap_or_default();
    assert!(name.to_lowercase().contains("kit"), "Down selected {sel:?}, not a result for \"kit\"");
    let p = bank::find(&name).unwrap();
    assert!(p.kinds & chip::presets::lane_kind(3) != 0, "Down selected {name}, which doesn't play on the noise voice");

    app.queue_key(Code::Enter, None);
    app.handle();
    let now = app.instrument(drums);
    let status = s.status.get_untracked();
    assert_eq!(now, name, "Enter didn't load {name} on Drums (was {before}); status '{status}'");
    assert!(status.contains("loaded on"), "status '{status}'");
}

#[test]
fn enter_with_nothing_listed_selected_says_so() {
    in_child("search_keys_tests::enter_says_so_in_its_own_process");
}

/// A selection the search no longer lists (an earlier search's) isn't loaded
/// unseen: Enter says what to do instead of loading it or doing nothing.
#[test]
fn enter_says_so_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    let drums = app.select_drums();
    app.ctrl_f();
    for c in ['k', 'i', 't'] {
        app.queue_key(letter(c), Some(c));
        app.handle();
    }
    app.queue_key(Code::ArrowDown, None);
    app.handle();
    let picked = app.s().browser_sel.get_untracked();
    assert!(picked.is_some(), "setup: Down selected a result");
    // A new search that doesn't list it; the list still has the keys.
    let s = app.s();
    s.browser_query.set("bass".into());
    app.lay_out();
    let before = app.instrument(drums);
    s.status.set(String::new());
    app.queue_key(Code::Enter, None);
    app.handle();
    assert_eq!(app.instrument(drums), before, "Enter loaded a sound the search doesn't list");
    assert!(!s.status.get_untracked().is_empty(), "Enter did nothing and said nothing");
}

/// Among equal name matches, what loads on the selected part comes first
/// (MS4's name ranking; the part decides the ties): "kick" with Drums
/// selected lists a kick for the noise voice before Kick-Drop Triangle Bass.
#[test]
fn ties_go_to_what_loads_on_the_selected_part() {
    in_child("search_keys_tests::ties_in_its_own_process");
}

#[test]
fn ties_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    let drums = app.select_drums();
    let s = app.s();
    for q in ["kick", "kit"] {
        let first = app.first_result(drums, q);
        assert!(first.kinds & chip::presets::lane_kind(3) != 0, "\"{q}\" with Drums selected: {} first", first.name);
    }
    // With the triangle part selected, "kick" puts Kick-Drop Triangle Bass
    // (a name match that loads there) first among the triangle's.
    let bass = s.arrangement.with_untracked(|a| a.lanes.iter().position(|l| l.channel == Some(2))).expect("setup: a triangle part");
    let first = app.first_result(bass, "kick");
    assert!(first.kinds & chip::presets::lane_kind(2) != 0, "\"kick\" with Bass selected: {} first", first.name);
}
