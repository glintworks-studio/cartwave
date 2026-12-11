//! LX12: quitting must not wait forever on a host thread that is stuck in
//! the audio driver.
//!
//! `Engine::drop` sets `stop`, unparks the host thread and joins it. The host
//! thread can be inside a driver call that never returns: under Wayland with
//! no reachable PipeWire (the factory's wayland-quit gate), it retries
//! `cpal`'s `default_output_config` once a second, and about one open in a
//! few hundred stayed in `snd_pcm_open` → the PipeWire ALSA plugin →
//! `pw_thread_loop_stop` for good. The join never returned, so the app hung
//! after Don't Save with its window still up (train 39, runs/r20-reports/LX12.md).
//!
//! The tests put a stand-in host thread on a detached engine: one stuck in a
//! call the test holds, one that ends a little after `stop`. No device needed.

use super::{Engine, HOST_STOP_WAIT};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

/// Drops `e` on another thread; how long the drop took, or `None` if it hadn't
/// returned in 10 s.
fn drop_timed(e: Engine) -> Option<Duration> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let t = Instant::now();
        drop(e);
        let _ = tx.send(t.elapsed());
    });
    rx.recv_timeout(Duration::from_secs(10)).ok()
}

#[test]
fn a_host_stuck_in_the_driver_does_not_hold_up_the_drop() {
    let (mut e, _core) = Engine::detached();
    // The driver call: returns only when the test lets it (after the drop).
    let (release_tx, release_rx) = mpsc::channel::<()>();
    e.host = Some(
        thread::Builder::new()
            .name("lx12-stuck-host".into())
            .spawn(move || {
                let _ = release_rx.recv();
            })
            .unwrap(),
    );
    let took = drop_timed(e);
    let _ = release_tx.send(());
    let took = took.expect("Engine::drop still waiting on a stuck host thread after 10 s");
    assert!(
        took >= HOST_STOP_WAIT,
        "gave up on the host after {took:?}, before HOST_STOP_WAIT ({HOST_STOP_WAIT:?})"
    );
    assert!(
        took < HOST_STOP_WAIT + Duration::from_secs(1),
        "drop took {took:?}"
    );
}

#[test]
fn a_host_that_stops_is_still_joined() {
    let (mut e, _core) = Engine::detached();
    let stop = e.stop.clone();
    let ended = Arc::new(AtomicBool::new(false));
    let host_ended = ended.clone();
    // A host that sees `stop` and then takes a while to drop its stream.
    e.host = Some(thread::spawn(move || {
        while !stop.load(Ordering::Acquire) {
            thread::park_timeout(Duration::from_millis(5));
        }
        thread::sleep(Duration::from_millis(300));
        host_ended.store(true, Ordering::Release);
    }));
    let took = drop_timed(e).expect("drop didn't return");
    assert!(
        ended.load(Ordering::Acquire),
        "drop returned after {took:?} before the host thread ended"
    );
}
