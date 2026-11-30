//! The browser's audition on the real app model (T36): built with no window
//! and no audio device, sent the events the browser sends.
//!
//! The model reads its folders from the environment, so it runs in a process
//! of its own: this test binary again, on the `#[ignore]`d test.

use vizia::events::EventManager;
use vizia::prelude::*;

use crate::{AppEvent, AppState};

const MODEL: &str = "audition_tests::model_in_its_own_process";
const CHILD: &str = "CARTWAVE_TEST_AUDITION_CHILD";

#[test]
fn a_release_before_the_tick_leaves_no_note_to_start() {
    let dir = std::env::temp_dir().join(format!("cartwave-audition-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", MODEL, "--ignored", "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env("CARTWAVE_AUDIO", "0")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

#[test]
#[ignore = "run by a_release_before_the_tick_leaves_no_note_to_start, in a process of its own"]
fn model_in_its_own_process() {
    // Never on the user's folders, nor on their audio device.
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut cx = Context::new();
    // The window's state, which a window backend would put there.
    cx.windows.entry(Entity::root()).or_default();
    crate::build_ui(&mut cx);
    let mut em = EventManager::new();
    // One event, delivered before the next is sent. No `Tick`: what is
    // pending afterwards is what the next tick starts.
    let mut send = |cx: &mut Context, e: AppEvent| {
        cx.emit(e);
        em.flush_events(cx, |_| {});
        let s = cx.data::<AppState>();
        (s.audition_lane.is_some(), s.pending_audition.is_some())
    };
    send(&mut cx, AppEvent::BrowserSelect(Some(0)));

    // A press held over a tick: its note is there to be started.
    assert_eq!(send(&mut cx, AppEvent::Audition(Some(0))), (true, true), "pressed");
    // Released before the tick.
    assert_eq!(send(&mut cx, AppEvent::Audition(None)), (false, false), "released");
    // Pressed again: only the new press's note.
    assert_eq!(send(&mut cx, AppEvent::Audition(Some(1))), (true, true), "pressed again");
    // A press that doesn't audition (the Preview key is off) still ends the
    // one before it.
    send(&mut cx, AppEvent::TogglePreviewOnSelect);
    assert_eq!(send(&mut cx, AppEvent::Audition(Some(0))), (false, false), "Preview key off");
}
