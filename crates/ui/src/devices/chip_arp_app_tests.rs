//! DC5 in the real app (built with no window, in a process of its own, as
//! `devices::app_tests`): the arrangement's tempo copy follows the tempo
//! field and Undo, so a Chip Arp's notes follow the song's tempo.

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::automation::AutoOwner;
use crate::devices::events::DeviceEvent;
use crate::devices::{Kind, MidiKind};
use crate::state::Target;
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_DC5_CHILD";

#[test]
fn the_tempo_copy_follows_the_tempo_in_the_app() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    let test = "devices::chip_arp::app_tests::in_its_own_process";
    let dir = std::env::temp_dir().join(format!("cartwave-dc5-{}", std::process::id()));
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
        cx.with_current(Entity::root(), |cx| cx.emit(e));
        ev.flush_events(cx.context(), |_| {});
        cx.process_style_updates();
        cx.process_visual_updates();
        ev.flush_events(cx.context(), |_| {});
    };
    send(&mut cx, AppEvent::Tick);
    send(&mut cx, AppEvent::Tick);
    // (tempo field, arrangement's copy, the song's key).
    let now = |cx: &mut BackendContext| {
        let s = cx.context().data::<AppState>();
        let bpm = s.s.transport.with_untracked(|t| t.bpm);
        s.s.arrangement.with_untracked(|a| (bpm, a.bpm, a.content_key(Target::Nes2A03)))
    };
    let start = now(&mut cx);
    assert_eq!(start.0, start.1, "opened: the copy is the song's tempo");
    let t = AutoOwner::Track(cx.context().data::<AppState>().s.arrangement.with_untracked(|a| a.lanes[0].id));
    send(&mut cx, AppEvent::Device(DeviceEvent::Add { owner: t, kind: Kind::Midi(MidiKind::ChipArp), at: None }));
    send(&mut cx, AppEvent::Tick);
    let with_arp = now(&mut cx);
    let new = if start.0 == 120.0 { 133.0 } else { 120.0 };
    send(&mut cx, AppEvent::SetBpm(new));
    send(&mut cx, AppEvent::Tick);
    let changed = now(&mut cx);
    assert_eq!((changed.0, changed.1), (new, new), "a tempo change reaches the copy");
    assert_ne!(changed.2, with_arp.2, "and the song's key, so the snapshot and the checker re-run");
    send(&mut cx, AppEvent::Undo);
    send(&mut cx, AppEvent::Tick);
    let undone = now(&mut cx);
    if undone.0 == start.0 {
        assert_eq!(undone.1, start.0, "Undo of the tempo puts the copy back");
        assert_eq!(undone.2, with_arp.2);
    } else {
        assert_eq!(undone.1, undone.0, "the copy is the tempo field's");
    }
}
