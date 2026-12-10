//! EN1: dropping the engine while the host thread is still building the
//! stream must end the host thread.
//!
//! `Engine::drop` sets `stop` and unparks the host thread once. If that
//! unpark lands while the host is inside `build`, anything there that blocks
//! through `thread::park` eats the wake-up: cpal's CoreAudio stream waits for
//! its property-listener threads with `mpsc::Receiver::recv`, which parks
//! (std's channel waits are park-based). The host then reached its wait with
//! `stop` already set and no wake-up left, parked for good, and the join in
//! `Engine::drop` never returned (a Mac test run hung 4 h, R20-D45).
//!
//! The tests do what cpal does on the host thread (a channel handshake) with
//! the stop or the rebuild request arriving during it, and need no device.

use super::{wait_for_wake, ERR_NONE, ERR_RECONFIG};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

/// Runs a host-like thread that does a channel handshake (cpal's "listener
/// ready") and then waits; `signal` fires while the handshake is still open,
/// followed by one unpark, as `Engine::drop` and `Engine::reconfigure` do.
/// Returns what the wait returned, or `None` if it hadn't returned in 2 s.
fn wait_after_handshake(signal: impl FnOnce(&AtomicBool, &AtomicU32)) -> Option<u32> {
    let stop = Arc::new(AtomicBool::new(false));
    let err = Arc::new(AtomicU32::new(ERR_NONE));
    let (ready_tx, ready_rx) = mpsc::channel::<()>();
    let (done_tx, done_rx) = mpsc::channel::<u32>();
    let host = {
        let (stop, err) = (stop.clone(), err.clone());
        thread::Builder::new()
            .name("en1-host".into())
            .spawn(move || {
                // `build`: cpal's CoreAudio handshake blocks here.
                let _ = ready_rx.recv();
                let _ = done_tx.send(wait_for_wake(&stop, &err));
            })
            .unwrap()
    };
    // Let the host block in the handshake, then signal it the engine's way.
    thread::sleep(Duration::from_millis(50));
    signal(&stop, &err);
    host.thread().unpark();
    thread::sleep(Duration::from_millis(50));
    // The handshake completes; `build` returns.
    ready_tx.send(()).unwrap();
    let r = done_rx.recv_timeout(Duration::from_secs(2)).ok();
    if r.is_some() {
        host.join().unwrap();
    } else {
        // Left parked: unblock it so the test process can end cleanly.
        stop.store(true, Ordering::Release);
        let t = Instant::now();
        while !host.is_finished() && t.elapsed() < Duration::from_secs(2) {
            host.thread().unpark();
            thread::sleep(Duration::from_millis(10));
        }
    }
    r
}

#[test]
fn a_stop_sent_while_the_stream_is_being_built_ends_the_host_wait() {
    let r = wait_after_handshake(|stop, _| stop.store(true, Ordering::Release));
    assert_eq!(r, Some(ERR_NONE), "the host thread stayed parked after stop: Engine::drop would hang");
}

#[test]
fn a_rebuild_asked_while_the_stream_is_being_built_ends_the_host_wait() {
    let r = wait_after_handshake(|_, err| err.store(ERR_RECONFIG, Ordering::Release));
    assert_eq!(r, Some(ERR_RECONFIG), "the host thread stayed parked after a reconfigure");
}
