//! DC5, the owner's condition (d-2026-12-10-38): a song with a Chip Arp is
//! opened from a file in the real app (headless, in a process of its own),
//! then its tempo is changed both ways a person can (a typed BPM in the
//! tempo field, then TAP at exact times), and after each the arp's steps are on the frame
//! grid of the new tempo.

use std::sync::Arc;
use std::time::{Duration, Instant};

use vizia::backend::BackendContext;
use vizia::events::EventManager;
use vizia::prelude::*;

use crate::automation::AutoOwner;
use crate::devices::chip_arp::{self, Clock};
use crate::devices::{midi, Kind, MidiKind};
use crate::edit::RenameTarget;
use crate::file::{self, Project};
use crate::state::{Clip, Target, TICKS_PER_BAR};
use crate::{AppEvent, AppState};

const CHILD: &str = "CARTWAVE_TEST_DC5_TEMPO_CHILD";
/// The arp's Rate in the saved song (frames per step).
const RATE: u64 = 3;

/// A saved song: NES, 150 BPM, a C-E-G-B chord over two bars on Melody
/// (Pulse 1) with a Chip Arp (Up, 3 frames).
fn saved_song(path: &std::path::Path) {
    let mut p = Project::new_empty();
    p.bpm = 150.0;
    p.target = Target::Nes2A03;
    p.arrangement.clips.clear();
    p.arrangement.lanes[0].channel = Some(0);
    let notes = [60u8, 64, 67, 71]
        .iter()
        .enumerate()
        .map(|(i, &pitch)| crate::notes::Note { id: i as u32 + 1, start: 0, len: 2 * TICKS_PER_BAR, pitch, volume: None, fx: Default::default() })
        .collect();
    p.arrangement.clips.push(Arc::new(Clip::new(900, 0, 0, 2 * TICKS_PER_BAR, "chord".into(), notes)));
    let t = AutoOwner::Track(p.arrangement.lanes[0].id);
    let id = p.arrangement.add_device(t, Kind::Midi(MidiKind::ChipArp), None).unwrap();
    p.arrangement.set_device_param(t, id, chip_arp::RATE, RATE as f32);
    file::save(&p, path).unwrap();
}

#[test]
fn the_arp_follows_a_typed_and_a_tapped_tempo_after_load() {
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    let test = "devices::chip_arp::tempo_app_tests::in_its_own_process";
    let dir = std::env::temp_dir().join(format!("cartwave-dc5-tempo-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let song = dir.join(format!("arp.{}", file::EXTENSION));
    saved_song(&song);
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env("CARTWAVE_AUDIO", "0")
        .env("CARTWAVE_DEV", "1")
        .env("CARTWAVE_PROJECT", &song)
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
    // The tempo field's value and the arp's step starts as the app's MIDI
    // chain (the snapshot's, the checker's, the exports') makes them now.
    let now = |cx: &mut BackendContext| {
        let s = cx.context().data::<AppState>();
        let bpm = s.s.transport.with_untracked(|t| t.bpm);
        let starts: Vec<u64> = s.s.arrangement.with_untracked(|a| {
            assert!(a.lanes[0].devices.midi.iter().any(|d| d.kind == Kind::Midi(MidiKind::ChipArp)), "the song opened with its Chip Arp");
            let w = midi::written(&a.resolved_clips(), 0);
            midi::rewrite(a, 0, &w.notes).iter().map(|n| n.note.start).collect()
        });
        (bpm, starts)
    };
    // Step k of the chord (at tick 0) on frame k × Rate of `bpm`'s grid.
    let grid = |bpm: f32, n: usize| -> Vec<u64> {
        let c = Clock::new(bpm, None);
        (0..n as u64).map(|k| c.tick_of(k * RATE)).collect()
    };
    let opened = now(&mut cx);
    assert_eq!(opened.0, 150.0, "the file's tempo");
    assert!(opened.1.len() > 8);
    assert_eq!(opened.1, grid(150.0, opened.1.len()), "opened: the 150 BPM grid");

    // A typed BPM in the tempo field.
    send(&mut cx, AppEvent::OpenRename(RenameTarget::Bpm));
    send(&mut cx, AppEvent::RenameSubmit(RenameTarget::Bpm, "97".into()));
    send(&mut cx, AppEvent::Tick);
    let typed = now(&mut cx);
    assert_eq!(typed.0, 97.0, "the typed tempo");
    assert_eq!(typed.1, grid(97.0, typed.1.len()), "typed: the arp's steps are on the 97 BPM grid");
    assert_ne!(typed.1, opened.1);

    // TAP: five taps exactly half a second apart, at times given to the
    // tap's clock (no sleeping, no wall clock: only an origin), which TAP
    // reads as 120 BPM.
    let origin = Instant::now();
    for i in 0..5u32 {
        send(&mut cx, AppEvent::TapAt(origin + Duration::from_millis(500) * i));
    }
    send(&mut cx, AppEvent::Tick);
    let tapped = now(&mut cx);
    assert_eq!(tapped.0, 120.0, "five taps 0.5 s apart");
    assert_eq!(tapped.1, grid(120.0, tapped.1.len()), "tapped: the arp's steps are on the 120 BPM grid");
    assert_ne!(tapped.1, typed.1);
}
