//! Real-time host for the chip engine.
//!
//! Threads and data ownership (see ENGINE.md for the diagram):
//! - **UI thread** owns `Engine`: the command producer and the garbage
//!   consumer. It builds song snapshots, sends them, and frees the old ones.
//! - **Audio thread** (cpal's) runs `Core::process`: it owns the chip
//!   `Player` and the current snapshot; it publishes to `Shared` with atomics.
//! - **Host thread** owns the cpal `Stream` and rebuilds it on device errors.

pub mod alloc_check;
pub mod command;
pub mod console;
pub mod env;
pub mod core;
pub mod cpu;
pub mod fx;
mod host;
pub mod mixdown;
mod rate;
pub mod shared;
pub mod song;
pub mod studio;
pub mod tempo;
pub mod testkit;

pub use chip;
/// The lock-free queues the audio thread reads (for a `core::Core` driven
/// outside `Engine`: tests and probes).
pub use rtrb;
pub use chip::driver::{ParamId, Params, LANES};
pub use chip::filter::FilterMode;
pub use command::Command;
pub use host::EngineConfig;
pub use rate::khz;
pub use shared::{device_error, PositionSnapshot, Shared};
pub use song::{ClipInput, DpcmBank, NoteInput, SongSnapshot, StudioLane};
pub use mixdown::Mixdown;
pub use studio::{Rack, StudioTrack, TrackCtl, TrackFx};
pub use fx::{Chain, Device, DeviceCtl, FxKind};
pub use tempo::TempoMap;

use host::CoreCell;
use rtrb::{Consumer, Producer, RingBuffer};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Instant;

// Tests run every `Core::process` call under the allocation checker: any
// allocation or free inside it aborts the test binary.
#[cfg(test)]
#[global_allocator]
static TEST_ALLOC: alloc_check::CheckingAllocator = alloc_check::CheckingAllocator;

const COMMAND_QUEUE: usize = 1024;
const GARBAGE_QUEUE: usize = 64;

/// How long `Engine::drop` waits for the host thread to end. It ends within
/// `host::WAKE_CHECK` of `stop` plus the stream's own join (milliseconds),
/// unless it is stuck in the driver: then the engine lets it go (LX12).
const HOST_STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

pub struct Engine {
    tx: Producer<Command>,
    reconfig: Arc<host::Reconfig>,
    cfg: EngineConfig,
    garbage: Consumer<core::Garbage>,
    shared: Arc<Shared>,
    epoch: Instant,
    stop: Arc<AtomicBool>,
    host: Option<JoinHandle<()>>,
    info: Arc<Mutex<String>>,
    /// Refused by the full queue, oldest first: they go in when it drains.
    held: VecDeque<Command>,
    /// Tests: how often the held list's code ran.
    #[cfg(test)]
    held_entered: u64,
    sent: u64,
    dropped: u64,
}

impl Engine {
    pub fn start(cfg: EngineConfig) -> Self {
        let (tx, rx) = RingBuffer::new(COMMAND_QUEUE);
        let (gtx, grx) = RingBuffer::new(GARBAGE_QUEUE);
        let shared = Arc::new(Shared::default());
        let epoch = Instant::now();
        let core = core::Core::new(cfg.sample_rate, rx, gtx, shared.clone(), epoch);
        let cell = Arc::new(CoreCell::new(core));
        let stop = Arc::new(AtomicBool::new(false));
        let info = Arc::new(Mutex::new(String::from("starting")));
        let reconfig = Arc::new(host::Reconfig {
            cfg: Mutex::new(None),
            err: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            rate: std::sync::atomic::AtomicU32::new(cfg.sample_rate),
        });
        let host = {
            let (shared, stop, info, reconfig, cfg) = (shared.clone(), stop.clone(), info.clone(), reconfig.clone(), cfg.clone());
            std::thread::Builder::new()
                .name("cartwave-audio-host".into())
                .spawn(move || host::run(cell, shared, cfg, stop, info, reconfig))
                .expect("spawn audio host thread")
        };
        Self {
            tx,
            reconfig,
            cfg,
            garbage: grx,
            shared,
            epoch,
            stop,
            host: Some(host),
            info,
            held: VecDeque::new(),
            #[cfg(test)]
            held_entered: 0,
            sent: 0,
            dropped: 0,
        }
    }

    /// Tests: an engine with no host thread and no device, and the core the
    /// test runs in the device's place (the same queue sizes as `start`).
    #[cfg(test)]
    pub(crate) fn detached() -> (Self, Box<core::Core>) {
        let cfg = EngineConfig::default();
        let (tx, rx) = RingBuffer::new(COMMAND_QUEUE);
        let (gtx, grx) = RingBuffer::new(GARBAGE_QUEUE);
        let shared = Arc::new(Shared::default());
        let epoch = Instant::now();
        let core = core::Core::new(cfg.sample_rate, rx, gtx, shared.clone(), epoch);
        let e = Self {
            tx,
            reconfig: Arc::new(host::Reconfig {
                cfg: Mutex::new(None),
                err: Arc::default(),
                rate: std::sync::atomic::AtomicU32::new(cfg.sample_rate),
            }),
            garbage: grx,
            shared,
            epoch,
            stop: Arc::default(),
            host: None,
            info: Arc::default(),
            held: VecDeque::new(),
            held_entered: 0,
            sent: 0,
            dropped: 0,
            cfg,
        };
        (e, core)
    }

    /// Switches the output device, buffer size or sample rate while running
    /// (Settings > Audio). The host drops the stream and rebuilds it through
    /// the same path as a device change; the song, transport and chip state
    /// carry over. Returns false when nothing changed.
    pub fn reconfigure(&mut self, cfg: EngineConfig) -> bool {
        if cfg == self.cfg {
            return false;
        }
        self.cfg = cfg.clone();
        if let Ok(mut c) = self.reconfig.cfg.lock() {
            *c = Some(cfg);
        }
        self.reconfig.err.store(host::ERR_RECONFIG, Ordering::Release);
        if let Some(h) = &self.host {
            h.thread().unpark();
        }
        true
    }

    /// The configuration last asked for.
    pub fn config(&self) -> &EngineConfig {
        &self.cfg
    }

    /// The names of the output devices (Settings > Audio).
    pub fn output_devices() -> Vec<String> {
        host::output_devices()
    }

    pub fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    /// Queues a command. If the queue is full (no device drains it), the
    /// command is held here, on the UI thread, without the held ones it
    /// leaves nothing to do (`command::hold`), and queued in order by a later
    /// `send` or `collect_garbage`. Returns whether it was queued at once; a caller may
    /// ignore that, since nothing is lost.
    pub fn send(&mut self, cmd: Command) -> bool {
        if !self.held.is_empty() {
            self.flush_held();
        }
        if self.held.is_empty() {
            match self.tx.push(cmd) {
                Ok(()) => {
                    self.sent += 1;
                    return true;
                }
                Err(rtrb::PushError::Full(cmd)) => self.hold(cmd),
            }
        } else {
            self.hold(cmd);
        }
        false
    }

    /// Keeps a refused command. Out of line, so that a send the queue takes
    /// doesn't carry its frame.
    #[cold]
    #[inline(never)]
    fn hold(&mut self, cmd: Command) {
        #[cfg(test)]
        {
            self.held_entered += 1;
        }
        self.dropped += 1;
        command::hold(&mut self.held, cmd);
    }

    /// Queues held commands while there is room. Called only when there are
    /// some: while the queue has room the list is empty and costs its length
    /// test (`held_cost`).
    #[cold]
    #[inline(never)]
    fn flush_held(&mut self) {
        #[cfg(test)]
        {
            self.held_entered += 1;
        }
        while let Some(cmd) = self.held.pop_front() {
            if let Err(rtrb::PushError::Full(cmd)) = self.tx.push(cmd) {
                self.held.push_front(cmd);
                break;
            }
            self.sent += 1;
        }
    }

    /// Sends a new song snapshot (boxed here, on the UI thread).
    pub fn send_song(&mut self, mut song: SongSnapshot) -> bool {
        song.sent_ns = self.now_ns();
        self.send(Command::Song(Box::new(song)))
    }

    /// Frees snapshots the audio thread has finished with, and queues the
    /// commands a full queue refused. Call regularly.
    pub fn collect_garbage(&mut self) -> usize {
        if !self.held.is_empty() {
            self.flush_held();
        }
        let mut n = 0;
        while let Ok(s) = self.garbage.pop() {
            drop(s);
            n += 1;
        }
        n
    }

    pub fn shared(&self) -> &Shared {
        &self.shared
    }

    /// Commands sent but not yet applied by the audio thread.
    pub fn pending(&self) -> u64 {
        self.sent
            .saturating_sub(self.shared.commands.load(Ordering::Acquire))
            + self.held.len() as u64
    }

    /// Commands a full queue refused (held and sent later, or superseded).
    pub fn dropped_commands(&self) -> u64 {
        self.dropped
    }

    /// Device description of the running stream (or the last error).
    pub fn device_info(&self) -> String {
        self.info.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// The rate the stream runs at. It differs from the configuration's on an
    /// output that doesn't have that one.
    pub fn sample_rate(&self) -> u32 {
        self.reconfig.rate.load(Ordering::Relaxed)
    }

    /// The song position being heard right now; see `audible_position_at`.
    pub fn audible_position(&self) -> Option<(f64, bool)> {
        self.audible_position_at(Instant::now())
    }

    /// The song position (ticks) that will be heard at `at`, compensated for
    /// the output latency the driver reports, plus whether it is playing.
    /// `None` before the first callback or while commands are in flight
    /// (the caller should keep showing what it requested). The UI asks for
    /// the time its next frame will be presented, not "now".
    pub fn audible_position_at(&self, at: Instant) -> Option<(f64, bool)> {
        if self.pending() > 0 {
            return None;
        }
        let p = self.shared.position()?;
        if !p.playing {
            return Some((p.ticks, false));
        }
        let now = at.saturating_duration_since(self.epoch).as_nanos() as f64;
        let sr = p.sample_rate.max(1) as f64;
        // Frames since the first frame of the last buffer reached the speaker.
        let mut frames = (now - p.callback_ns as f64 - p.latency_ns as f64) * sr / 1e9;
        // Never extrapolate past what has been rendered (audio stalled).
        let rendered = self.shared.cb_frames_last.load(Ordering::Relaxed) as f64;
        frames = frames.min(rendered);
        let t = p.ticks + frames * p.ticks_per_frame;
        Some((chip::player::wrap_loop(t, p.loop_start, p.loop_end), true))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.host.take() {
            h.thread().unpark();
            // Joined once it has ended. A host thread still inside the driver
            // after HOST_STOP_WAIT (an ALSA open into PipeWire that never
            // returned: LX12) is let go rather than joined, so quitting never
            // waits on it; it owns only its stream and the core, through Arcs.
            let deadline = Instant::now() + HOST_STOP_WAIT;
            while !h.is_finished() && Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            if h.is_finished() {
                let _ = h.join();
            } else {
                eprintln!(
                    "audio: the output device didn't close within {} s; quitting without it",
                    HOST_STOP_WAIT.as_secs()
                );
            }
        }
        self.collect_garbage();
    }
}

#[cfg(test)]
#[path = "engine_drop_tests.rs"]
mod drop_tests;

#[cfg(test)]
mod held_cost {
    use super::*;

    /// B9: while the queue has room nothing is held, and the held list costs
    /// nothing: a pump tick, a send and a position read never enter its code
    /// (only test for empty), and it owns no memory.
    #[test]
    fn an_empty_held_list_costs_nothing() {
        let (mut e, mut c) = Engine::detached();
        let mut out = vec![0f32; 64 * 2];
        for i in 0..2_000 {
            {
                let _no_alloc = alloc_check::NoAllocGuard::new();
                assert!(e.send(Command::Bpm(150.0)));
                assert_eq!(e.collect_garbage(), 0);
                let _ = (e.pending(), e.audible_position());
            }
            if i % 100 == 0 {
                c.process(&mut out, 2, 0);
            }
        }
        assert_eq!((e.held_entered, e.held.capacity(), e.dropped), (0, 0, 0), "(held-list entries, memory, refusals)");
        // The counter counts: a full queue does enter it, and the list empties.
        while e.send(Command::Bpm(150.0)) {}
        assert!(e.held_entered > 0);
        c.process(&mut out, 2, 0);
        e.collect_garbage();
        assert_eq!(e.held.len(), 0);
        let n = e.held_entered;
        e.collect_garbage();
        assert_eq!(e.held_entered, n, "empty again: it costs nothing again");
    }
}
