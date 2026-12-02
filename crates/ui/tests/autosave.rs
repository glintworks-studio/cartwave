//! Autosave writes the recovery file after every change a save would keep:
//! the document, and the project fields outside undo (mute, solo, Main gain,
//! output filter, project format, the automation lanes each track shows).
//!
//! The real app model is driven without a window or audio: real events, the
//! real pump tick, a 1 ms autosave interval (the `CARTWAVE_AUTOSAVE_MS` test
//! hook, so no test waits on whole seconds), and the recovery file read back.
//! One test, in its own process: it sets environment variables.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ui::automation::AutoOwner;
use ui::file::{self, Project, Settings};
use ui::lane_heads::Add;
use ui::shortcuts::Action;
use ui::state::MenuAction;
use ui::views::modal::FilterPick;
use ui::AppEvent;
use vizia::backend::BackendContext;
use vizia::context::WindowState;
use vizia::events::EventManager;
use vizia::prelude::{Context, Entity, GenerationalId};

/// The autosave interval the test sets (ms).
const INTERVAL_MS: u64 = 1;
/// How long "nothing is written" is watched, ticking all the while.
const NOTHING: Duration = Duration::from_millis(1000);
/// How long a write that should happen may take before it counts as missed.
const WRITE: Duration = Duration::from_secs(10);

struct App {
    cx: BackendContext,
    events: EventManager,
    recovery: PathBuf,
    /// The longest any autosave took to appear.
    slowest: Duration,
}

impl App {
    fn new(dir: &Path) -> Self {
        let mut cx = Context::new();
        // The root window's bookkeeping (a windowing backend adds it).
        cx.windows.insert(Entity::root(), WindowState::default());
        ui::build_ui(&mut cx);
        let recovery = file::Recovery::new().expect("a data folder").file();
        assert!(recovery.starts_with(dir), "the test's own data folder");
        Self { cx: BackendContext::new(cx), events: EventManager::new(), recovery, slowest: Duration::ZERO }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.emit_origin(e);
        self.events.flush_events(self.cx.context(), |_| {});
    }

    /// Ticks, each past the autosave interval, for at most `limit`. `true`:
    /// a recovery file was written (the old one is removed first, so it is
    /// this wait's). The file is written on a thread, then renamed into
    /// place; a write still in progress is joined by a later tick.
    fn autosave_within(&mut self, limit: Duration) -> bool {
        let _ = std::fs::remove_file(&self.recovery);
        let start = Instant::now();
        while start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(2 * INTERVAL_MS));
            self.send(AppEvent::Tick);
            if self.recovery.exists() {
                self.slowest = self.slowest.max(start.elapsed());
                return true;
            }
        }
        false
    }

    /// A recovery file is written.
    fn autosaved(&mut self) -> bool {
        self.autosave_within(WRITE)
    }

    /// No recovery file is written over many intervals.
    fn nothing_autosaved(&mut self) -> bool {
        !self.autosave_within(NOTHING)
    }

    fn saved(&self) -> Project {
        file::load(&self.recovery).expect("a readable recovery file")
    }
}

#[test]
fn autosave_sees_changes_outside_the_undo_document() {
    let dir = std::env::temp_dir().join(format!("cartwave-autosave-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::env::set_var("CARTWAVE_DATA_DIR", &dir);
    std::env::set_var("CARTWAVE_AUDIO", "0");
    // Test hooks are read in dev mode only (a release build needs the flag).
    std::env::set_var("CARTWAVE_DEV", "1");
    std::env::set_var("CARTWAVE_AUTOSAVE_MS", INTERVAL_MS.to_string());
    // Autosave on (the hook only replaces the interval).
    let settings = Settings { autosave_secs: 1, ..Settings::default() };
    file::save_settings(&settings);

    let mut app = App::new(&dir);

    // The harness first: the first autosave writes, an unchanged project
    // doesn't, a change to the undo document does.
    assert!(app.autosaved(), "the first autosave writes the recovery file");
    let start = app.saved();
    assert!(app.nothing_autosaved(), "nothing changed: nothing is written");
    app.send(AppEvent::SetBpm(start.bpm + 10.0));
    assert!(app.autosaved(), "a tempo change is autosaved");
    assert_eq!(app.saved().bpm, start.bpm + 10.0);

    // Each change alone, with nothing else different since the last autosave.
    let (first, second) = (start.arrangement.lanes[0].id, start.arrangement.lanes[1].id);
    let filter = [engine::FilterMode::Off, engine::FilterMode::default_for(false)]
        .into_iter()
        .find(|f| *f != start.filter)
        .unwrap();
    let rate = if start.rate == 48_000 { 44_100 } else { 48_000 };
    let bits = if start.bits == 24 { 16 } else { 24 };
    type Check = Box<dyn Fn(&Project) -> bool>;
    let cases: Vec<(&str, AppEvent, Check)> = vec![
        ("mute", AppEvent::ToggleMute(0), Box::new(move |p| p.mute.contains(first))),
        ("solo", AppEvent::ToggleSolo(1), Box::new(move |p| p.solo.contains(second))),
        ("Main gain", AppEvent::SetMasterDb(-6.0), Box::new(|p| p.master_db == -6.0)),
        ("filter", AppEvent::SetFilter(FilterPick(Some(filter))), Box::new(move |p| p.filter == filter && !p.filter_auto)),
        ("sample rate", AppEvent::SetProjectRate(rate), Box::new(move |p| p.rate == rate)),
        ("bit depth", AppEvent::SetBitDepth(bits), Box::new(move |p| p.bits == bits)),
        // The lanes a track shows are in the file, outside undo (manual
        // 26.5.2): its default lane and another, then each hidden.
        ("show a lane", AppEvent::Menu(MenuAction::AutoLaneAdd(0, 0, Add::One)), Box::new(move |p| shown(p, first) == 2)),
        ("hide a lane", AppEvent::Menu(MenuAction::AutoLaneRemove(0, 0, false)), Box::new(move |p| shown(p, first) == 1)),
        ("hide the last lane", AppEvent::Menu(MenuAction::AutoLaneRemove(0, 0, false)), Box::new(move |p| shown(p, first) == 0)),
    ];
    // Automation Mode and its default lanes are view state, not in the file.
    app.send(AppEvent::Menu(MenuAction::Cmd(Action::AutomationMode)));
    assert!(app.nothing_autosaved(), "Automation Mode alone: nothing is written");
    let mut missed = Vec::new();
    for (what, event, check) in cases {
        app.send(event);
        if !app.autosaved() {
            missed.push(what);
        } else {
            assert!(check(&app.saved()), "{what}: the recovery file doesn't have the change");
        }
    }

    // All of it reached the project: the next document change saves it
    // (so a miss above is autosave's decision, not a change that didn't
    // happen).
    app.send(AppEvent::SetBpm(start.bpm + 20.0));
    assert!(app.autosaved(), "a tempo change is autosaved");
    let last = app.saved();
    assert!(last.mute.contains(first) && last.solo.contains(second), "mute and solo changed");
    assert_eq!((last.master_db, last.filter, last.rate, last.bits), (-6.0, filter, rate, bits));
    assert_eq!(shown(&last, first), 0, "the lanes were shown, then hidden");
    assert!(app.nothing_autosaved(), "nothing changed: nothing is written");

    let _ = std::fs::remove_dir_all(&dir);
    assert!(missed.is_empty(), "autosave ignored these changes when nothing else changed: {missed:?}");
    // Each "nothing is written" watched long enough to have seen a write:
    // every write that happened appeared well inside that time. This also
    // shows the millisecond interval was in effect (with the setting's 1 s
    // interval, no write could appear in under a second).
    eprintln!("slowest autosave: {:?} (watched {NOTHING:?} for none)", app.slowest);
    assert!(app.slowest * 4 <= NOTHING, "an autosave took {:?}: {NOTHING:?} can't show that none was written", app.slowest);
}

/// The automation lanes track `id` shows in a saved project.
fn shown(p: &Project, id: u32) -> usize {
    p.arrangement.automation.shown.get(&AutoOwner::Track(id)).map_or(0, Vec::len)
}
