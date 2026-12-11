//! SR3: among current-name matches, a name that has the typed words as
//! whole words ranks above one where they only start words. "sample kick"
//! puts Sample Kick above Sampled Kick ("sample" starts "Sampled"), so Down
//! selects the preset whose name was typed. The whole app with no window:
//! Ctrl+F, the words, Down (Live 4.2).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::bank;
use crate::views::browser::search_rank;
use crate::AppState;

const CHILD: &str = "CARTWAVE_TEST_SEARCH_WHOLE_WORD_CHILD";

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
        let s = app.s();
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

    fn s(&mut self) -> crate::Signals {
        self.cx.context().data::<AppState>().s
    }

    fn key(&mut self, code: Code) {
        self.cx.emit_window_event(Entity::root(), WindowEvent::KeyDown(code, None));
        self.cx.emit_window_event(Entity::root(), WindowEvent::KeyUp(code, None));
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

    /// Ctrl+F, the query in the field, Down: the selected preset's name.
    fn first_result(&mut self, q: &str) -> Option<String> {
        let s = self.s();
        s.browser_sel.set(None);
        self.lay_out();
        self.ctrl_f();
        s.browser_query.set(q.into());
        self.lay_out();
        self.key(Code::ArrowDown);
        s.browser_sel.get_untracked().and_then(bank::get).map(|p| p.name.clone())
    }
}

fn words(q: &str) -> Vec<String> {
    q.split_whitespace().map(|w| w.to_lowercase()).collect()
}

/// The rank: whole words above words that only start a word of the name,
/// before what fits the selected part, and never above a better name level.
#[test]
fn a_whole_word_ranks_above_a_prefix() {
    let w = words("sample kick");
    for fits in [true, false] {
        assert!(search_rank("Sample Kick", &[], &w, fits) < search_rank("Sampled Kick", &[], &w, true), "\"sample kick\": Sample Kick first (fits {fits})");
    }
    // Typing on: fewer words that only start a word come first.
    let w = words("sample k");
    assert!(search_rank("Sample Kick", &[], &w, false) < search_rank("Sampled Kick", &[], &w, true), "\"sample k\": Sample Kick first");
    // Same words, same rank: the selected part breaks the tie (SR1).
    let w = words("kick");
    assert!(search_rank("Thump Kick", &[], &w, true) < search_rank("Kick-Drop Triangle Bass", &[], &w, false));
    // The name levels (MS4, SR2) still come first: a prefix of the current
    // name above an exact old name, above inside-a-word, above tags.
    let old = vec!["DPCM Kick".to_string()];
    let w = words("dpcm kick");
    assert!(search_rank("DPCM Kicker", &[], &w, false) < search_rank("Sample Kick", &old, &w, true));
    assert!(search_rank("Sample Kick", &old, &w, false) < search_rank("Thump Kick", &[], &w, true), "an old name above tags");
    let w = words("kic");
    assert!(search_rank("Thump Kick", &[], &w, false) < search_rank("Sidekick", &[], &w, true), "a prefix above inside a word");
}

#[test]
fn down_selects_the_name_that_was_typed() {
    in_child("search_whole_word_tests::whole_words_in_its_own_process");
}

#[test]
fn whole_words_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    assert!(bank::find("Sample Kick").is_some() && bank::find("Sampled Kick").is_some(), "setup: both kicks are in the bank");
    let mut app = App::open();
    for (q, name) in [("sample kick", "Sample Kick"), ("Sample Kick", "Sample Kick"), ("sample kic", "Sample Kick"), ("sampled kick", "Sampled Kick")] {
        let sel = app.first_result(q);
        assert_eq!(sel.as_deref(), Some(name), "\"{q}\": Down selected {sel:?}");
    }
}
