//! SR2: the browser's search finds a renamed or merged preset by its old
//! names too (owner, d-2026-12-10-4, -14, -16: old names still resolve).
//! Typing "DPCM Drum Map" finds Sample Kit, "DPCM Kick" puts Sample Kick
//! first, "Classic 2A03 Band" finds NES Band. The result shows the current
//! name, and a match on a current name ranks above a match only on an old
//! one. The whole app with no window: Ctrl+F, the words, Down (Live 4.2).

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::bank;
use crate::views::browser::names_rank;
use crate::AppState;

const CHILD: &str = "CARTWAVE_TEST_SEARCH_OLD_NAMES_CHILD";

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

    /// Ctrl+F, the query in the field, Down: the selected preset's name (if
    /// a preset) and the help line Down's result shows.
    fn first_result(&mut self, q: &str) -> (Option<String>, String) {
        let s = self.s();
        s.browser_sel.set(None);
        s.hover_help.set(String::new());
        self.lay_out();
        self.ctrl_f();
        s.browser_query.set(q.into());
        self.lay_out();
        self.key(Code::ArrowDown);
        (s.browser_sel.get_untracked().and_then(bank::get).map(|p| p.name.clone()), s.hover_help.get_untracked())
    }
}

fn words(q: &str) -> Vec<String> {
    q.split_whitespace().map(|w| w.to_lowercase()).collect()
}

/// Every old name of a factory preset finds that preset (by its words).
#[test]
fn every_old_name_finds_its_preset() {
    let olds: Vec<(&str, &str)> = bank::all().iter().flat_map(|p| p.formerly.iter().map(move |o| (o.as_str(), p.name.as_str()))).collect();
    assert!(olds.iter().any(|(o, n)| *o == "DPCM Drum Map" && *n == "Sample Kit"), "setup: Sample Kit was DPCM Drum Map (d-2026-12-10-16): {olds:?}");
    let missed: Vec<String> = olds.iter().filter(|(o, n)| !bank::find(n).unwrap().matches(&words(o))).map(|(o, n)| format!("\"{o}\" (now {n})")).collect();
    assert!(missed.is_empty(), "the search doesn't find: {missed:?}");
}

/// The rank: a current-name match (0 or 1, MS4) above a match only on an
/// old name (2), above a match elsewhere (3: tags, blurb, folder).
#[test]
fn a_current_name_ranks_above_an_old_name() {
    let old = vec!["DPCM Drum Map".to_string()];
    assert_eq!(names_rank("Sample Kit", &old, &words("sample kit")), 0, "the current name, each word a prefix");
    assert_eq!(names_rank("Sample Kit", &old, &words("ample")), 1, "inside the current name");
    assert_eq!(names_rank("Sample Kit", &old, &words("dpcm drum map")), 2, "only an old name");
    assert_eq!(names_rank("Sample Kit", &old, &words("rum ap")), 2, "inside an old name");
    assert_eq!(names_rank("Sample Kit", &old, &words("crash")), 3, "neither (a blurb's word)");
    assert_eq!(names_rank("Sample Kit", &[], &words("dpcm drum map")), 3, "no old names");
}

#[test]
fn down_selects_a_preset_by_its_old_name() {
    in_child("search_old_names_tests::old_names_in_its_own_process");
}

#[test]
fn old_names_in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut app = App::open();
    // Merged (d-2026-12-10-16): no preset has these words in its name now.
    for q in ["DPCM Drum Map", "sample drum map", "drum map"] {
        let (sel, help) = app.first_result(q);
        assert_eq!(sel.as_deref(), Some("Sample Kit"), "\"{q}\": Down selected {sel:?} (help '{help}')");
    }
    // Merged (d-2026-12-10-14): Sample Kick's tags have "dpcm" and "kick",
    // as other kicks' do; the old name puts it first.
    for (q, now) in [("DPCM Kick", "Sample Kick"), ("dpcm snare", "Sample Snare"), ("VRC6 Pad", "Slow Swell Pad")] {
        let (sel, help) = app.first_result(q);
        assert_eq!(sel.as_deref(), Some(now), "\"{q}\": Down selected {sel:?} (help '{help}')");
    }
    // A current name still comes first: for "sample kick" a name that has
    // the words (Sample Kick or Sampled Kick: MS4 doesn't tell them apart).
    let (sel, _) = app.first_result("sample kick");
    let name = sel.unwrap_or_default();
    assert_eq!(crate::views::browser::name_rank(&name, &words("sample kick")), 0, "\"sample kick\": Down selected {name}");
    // A renamed band (d-2026-12-10-4), shown by its current name.
    let (sel, help) = app.first_result("Classic 2A03 Band");
    assert!(sel.is_none() && help.starts_with("NES Band:"), "\"Classic 2A03 Band\": Down selected {sel:?}, help '{help}'");
}
