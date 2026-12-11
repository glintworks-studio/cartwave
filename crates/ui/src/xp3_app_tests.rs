//! XP3 on the real interface (the whole app built with no window, as
//! `ms13_app_tests`; in a process of its own): the editor bypasses the whole
//! of Main on the NES side (d-2026-12-10-39 4), as the NES side's export
//! does, and keeps it on the Studio side: the app tells the engine
//! (`Command::MainBypass`) when the side flips.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::parts::Side;
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_XP3_CHILD";

#[test]
fn the_nes_side_bypasses_main_in_the_editor() {
    let dir = std::env::temp_dir().join(format!("cartwave-xp3-app-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "xp3_app_tests::in_its_own_process", "--nocapture"])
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
fn in_its_own_process() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let mut cx = BackendContext::new(crate::headless::app());
    let mut ev = EventManager::new();
    cx.set_scale_factor(1.0);
    cx.set_window_size(Entity::root(), 1366.0, 768.0);
    let mut send = |cx: &mut BackendContext, e: AppEvent| {
        cx.with_current(Entity::root(), |c| c.emit(e));
        ev.flush_events(cx.context(), |_| {});
        cx.process_style_updates();
        cx.process_visual_updates();
        ev.flush_events(cx.context(), |_| {});
    };
    send(&mut cx, AppEvent::Tick);
    assert!(cx.context().data::<AppState>().s.target.get_untracked() != crate::target::Target::None, "the demo song has a console");
    for (side, bypass) in [(Side::Studio, false), (Side::Nes, true), (Side::Studio, false), (Side::Nes, true)] {
        send(&mut cx, AppEvent::SetSide(side));
        send(&mut cx, AppEvent::Tick);
        send(&mut cx, AppEvent::Tick);
        assert_eq!(cx.context().data::<AppState>().sent_main_bypass, Some(bypass), "{side:?}: Main bypassed");
    }
}
