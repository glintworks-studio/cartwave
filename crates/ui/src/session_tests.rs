//! FX5 (Run 17): a second Cartwave doesn't take a running one's marker for a
//! crash, a dead one's marker is still a crash, Esc in the restore offer is
//! Don't Restore, and the window's size is kept for the next start.
//!
//! The running Cartwave is a stand-in: this test binary again, on
//! [`stand_in`], which returns at once unless its environment variable names
//! a data folder. There it starts a session as the app does (claims the
//! folder, starts the session, autosaves unsaved work), says so, and waits
//! until it is killed. Never a real Cartwave.
//!
//! The app-level checks build the whole app with no window, each in a
//! process of its own (the model reads its folders from the environment), as
//! `arr_view_tests`.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::file::{self, Claim, LastSession, Project, Recovery};
use crate::{AppEvent, AppState};

const STAND_IN: &str = "CARTWAVE_TEST_STAND_IN_DIR";
const CHILD: &str = "CARTWAVE_TEST_SESSION_CHILD";
const SAID: &str = "stand-in session running";

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cartwave-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A running session on `dir`, in a process of its own (killed on drop).
struct StandIn(Child);

impl StandIn {
    fn start(dir: &Path) -> StandIn {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "session_tests::stand_in", "--nocapture", "--test-threads=1"])
            .env(STAND_IN, dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut seen = String::new();
        loop {
            let mut line = String::new();
            if out.read_line(&mut line).unwrap() == 0 {
                let _ = child.kill();
                panic!("the stand-in ended before its session started: {seen}");
            }
            seen.push_str(&line);
            if line.contains(SAID) {
                break;
            }
        }
        StandIn(child)
    }

    /// Ends it the way a crash does: no chance to clean up.
    fn kill(mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }

    fn running(&mut self) -> bool {
        self.0.try_wait().unwrap().is_none()
    }
}

impl Drop for StandIn {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn stand_in() {
    let Some(dir) = std::env::var_os(STAND_IN) else { return };
    let r = Recovery::in_dir(PathBuf::from(dir)).unwrap();
    let Claim::Ours(lock) = r.claim() else { panic!("the stand-in's folder is in use") };
    assert!(lock.is_some(), "the stand-in holds the lock");
    r.start_session();
    r.autosave(&Project::new_empty()).unwrap();
    r.note(true, "");
    println!("{SAID}");
    // Until killed (or its stdin closes).
    let _ = std::io::stdin().read_line(&mut String::new());
    drop(lock);
}

fn bytes(p: &Path) -> Vec<u8> {
    std::fs::read(p).unwrap()
}

#[test]
fn a_running_cartwaves_marker_is_not_a_crash_and_a_dead_ones_is() {
    let dir = temp_dir("session-live");
    let mut other = StandIn::start(&dir);
    let r = Recovery::in_dir(dir.clone()).unwrap();
    let marker = dir.join("session.lock");
    let before = (bytes(&r.file()), bytes(&r.note_file()), bytes(&marker));
    assert!(matches!(r.claim(), Claim::InUse), "a live Cartwave holds this folder");
    assert!(matches!(r.claim(), Claim::InUse), "and still does");
    assert!(other.running(), "the stand-in is still running");
    assert_eq!((bytes(&r.file()), bytes(&r.note_file()), bytes(&marker)), before, "its copy, note and marker are untouched");
    // It crashes: the same marker is now a crash, offered as one.
    other.kill();
    let Claim::Ours(lock) = r.claim() else { panic!("a dead Cartwave holds nothing") };
    assert!(lock.is_some());
    assert_eq!(r.start_session(), Some(LastSession::Crashed), "a stale marker after a real crash still offers the restore");
    drop(lock);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_released_session_leaves_the_folder_free() {
    let dir = temp_dir("session-release");
    let r = Recovery::in_dir(dir.clone()).unwrap();
    let Claim::Ours(Some(lock)) = r.claim() else { panic!("free folder") };
    assert!(dir.join("session.running").exists());
    r.end_session();
    r.release(lock);
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "a clean quit leaves nothing: {left:?}");
    assert!(matches!(r.claim(), Claim::Ours(Some(_))), "and the next start takes the folder");
    let _ = std::fs::remove_dir_all(dir);
}

// ── On the whole app ──

/// Runs `test` in a child process on `dir`; returns its output.
fn in_child(test: &str, dir: &Path, env: &[(&str, &str)]) -> String {
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", dir)
        .env("CARTWAVE_AUDIO", "0")
        .env_remove("CARTWAVE_NO_AUTO_KEYS")
        .env(CHILD, "1");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    text
}

fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

struct App {
    cx: BackendContext,
    ev: EventManager,
}

impl App {
    fn open(w: f32, h: f32) -> App {
        let mut app = App { cx: BackendContext::new(crate::headless::app()), ev: EventManager::new() };
        app.cx.set_scale_factor(1.0);
        app.cx.set_window_size(Entity::root(), w, h);
        app.lay_out();
        app.send(AppEvent::Tick);
        app.lay_out();
        app
    }

    fn flush(&mut self) {
        self.ev.flush_events(self.cx.context(), |_| {});
    }

    fn lay_out(&mut self) {
        for _ in 0..2 {
            self.cx.process_style_updates();
            self.cx.process_visual_updates();
            self.flush();
        }
    }

    fn send(&mut self, e: AppEvent) {
        self.cx.with_current(Entity::root(), |cx| cx.emit(e));
        self.flush();
        self.lay_out();
    }

    fn window(&mut self, we: WindowEvent) {
        self.cx.emit_window_event(Entity::root(), we);
        self.flush();
    }

    fn state<R>(&mut self, f: impl FnOnce(&AppState) -> R) -> R {
        f(self.cx.context().data::<AppState>())
    }

    fn offered(&mut self) -> bool {
        self.state(|s| s.s.recovery_offer.get_untracked())
    }
}

#[test]
fn a_second_cartwave_offers_nothing_and_leaves_the_first_ones_work_alone() {
    let dir = temp_dir("session-second");
    let other = StandIn::start(&dir);
    let r = Recovery::in_dir(dir.clone()).unwrap();
    let marker = dir.join("session.lock");
    let before = (bytes(&r.file()), bytes(&r.note_file()), bytes(&marker));
    in_child("session_tests::second_in_its_own_process", &dir, &[]);
    assert_eq!((bytes(&r.file()), bytes(&r.note_file()), bytes(&marker)), before, "the first one's copy, note and marker are untouched");
    // Then the first one crashes: the next start offers its work, and Esc
    // is Don't Restore.
    other.kill();
    in_child("session_tests::esc_in_its_own_process", &dir, &[]);
    assert!(!r.file().exists() || bytes(&r.file()) != before.0, "the crashed work left recovery.cartwave");
    assert_eq!(bytes(&r.declined_file()), before.0, "Esc kept it aside as recovery-declined.cartwave");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn second_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1400.0, 1000.0);
    assert!(!app.offered(), "a running Cartwave's marker is not a crash: nothing offered");
    assert!(app.state(|s| s.recovery.is_none() && s.session_lock.is_none()), "this one keeps off the folder's recovery");
    // It quits: nothing of the first one's is removed.
    app.window(WindowEvent::WindowClose);
}

#[test]
fn esc_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1400.0, 1000.0);
    assert!(app.offered(), "a dead Cartwave's marker is a crash: the restore is offered");
    let tracks = app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.len()));
    app.window(WindowEvent::KeyDown(Code::Escape, Some(Key::Escape)));
    app.window(WindowEvent::KeyUp(Code::Escape, Some(Key::Escape)));
    app.lay_out();
    assert!(!app.offered(), "Esc answered the offer");
    let status = app.state(|s| s.s.status.get_untracked());
    assert!(status.contains("Not restored"), "Esc is Don't Restore: {status:?}");
    assert_eq!(app.state(|s| s.s.arrangement.with_untracked(|a| a.lanes.len())), tracks, "nothing restored");
}

#[test]
fn the_window_opens_at_its_last_size() {
    let dir = temp_dir("session-window");
    in_child("session_tests::resize_in_its_own_process", &dir, &[]);
    let st: file::Settings = serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap()).unwrap();
    assert_eq!(st.window_size, Some([1300, 800]), "the last size is in the settings");
    let bar = crate::menubar::height() as u32;
    let min = crate::MIN_WINDOW_SIZE;
    assert_eq!(st.start_window(None, (1440, 920), min, bar).0, (1300, 800), "and the next start opens at it");
    assert_eq!(st.start_window(Some((1200, 760)), (1440, 920), min, bar).0, (1200, 760 + bar), "--size still wins");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn resize_in_its_own_process() {
    if !is_child() {
        return;
    }
    let mut app = App::open(1440.0, 948.0);
    app.cx.set_window_size(Entity::root(), 1300.0, 800.0);
    app.lay_out();
    app.send(AppEvent::Tick);
    std::thread::sleep(std::time::Duration::from_millis(300));
    // Held still: saved on the next tick, before any quit (a kill keeps it).
    app.send(AppEvent::Tick);
    assert_eq!(file::load_settings().window_size, Some([1300, 800]));
}

#[test]
fn start_size_and_place() {
    let min = (1144, 720);
    let mut st = file::Settings::default();
    assert_eq!(st.start_window(None, (1440, 920), min, 28), ((1440, 948), None), "first start: the default, plus the bar");
    st.window_size = Some([1300, 800]);
    st.window_place = Some(file::WindowPlace { x: 300, y: 150, scale: 1.5 });
    assert_eq!(st.start_window(None, (1440, 920), min, 28), ((1300, 800), Some((200, 100))), "the last size and place (logical)");
    assert_eq!(st.start_window(Some((1500, 900)), (1440, 920), min, 28).0, (1500, 928), "--size wins");
    st.window_size = Some([400, 300]);
    assert_eq!(st.start_window(None, (1440, 920), min, 28).0, (1144, 748), "never under the minimum");
    // An older settings file has neither: the default.
    let old: file::Settings = serde_json::from_str("{\"ui_scale\": 100}").unwrap();
    assert_eq!((old.window_size, old.window_place), (None, None));
}

#[test]
fn a_place_on_a_screen_that_has_gone_is_out_of_reach() {
    let screens = [[0, 0, 1920, 1080], [1920, 0, 2560, 1440]];
    assert!(file::reachable([100, 100, 1300, 800], &screens));
    assert!(file::reachable([3000, 200, 1300, 800], &screens), "on the second screen");
    assert!(file::reachable([1800, 0, 1300, 800], &screens), "across both");
    assert!(!file::reachable([5000, 200, 1300, 800], &screens), "on a screen unplugged since");
    assert!(!file::reachable([100, -500, 1300, 800], &screens), "title bar above every screen");
    assert!(!file::reachable([-1270, 100, 1300, 800], &screens), "only 30 px showing: too little to grab");
    assert!(file::reachable([-1200, 100, 1300, 800], &screens[..1]), "100 px showing");
}
