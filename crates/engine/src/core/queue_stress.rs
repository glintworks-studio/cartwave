//! B9's stress tests: the command queue under load. Many thousands of mixed
//! commands, sent while the audio side drains slowly or not at all, over
//! several device losses. Every sequence comes from a fixed seed.
//!
//! What "nothing is lost, nothing is reordered" means here:
//! - **Order:** what the audio side receives is the sent sequence with
//!   commands left out, never moved or repeated; nothing is left out of what
//!   the queue accepted at once; every (kind, lane, control)'s last value
//!   arrives.
//! - **State:** once the queue has drained, the engine's state is that of a
//!   second core which got every command, one by one, with no queue.
//! - **Memory:** the held list, and the snapshots alive, have a fixed bound.

use super::*;
use crate::{DpcmBank, Engine, FilterMode, ParamId, StudioTrack, TrackCtl};
use chip::voice::VoiceKind;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// Plain data for one command, to compare what was sent with what arrived.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Song(u64),
    Rack(u32),
    Play,
    Stop,
    Seek(f64),
    Bpm(f64),
    LoopEnd(f64),
    LoopStart(f64),
    Preview(u8, Option<(u8, Option<u8>)>),
    Audition(u8, u8),
    Mute(u8),
    Solo(u8),
    Param(u8, ParamId, i8),
    Vrc6(bool),
    Filter(FilterMode),
    Gain(f32),
    LaneGains(f32),
    MasterGain(f32),
    Stall(u32),
    Pilot(f32),
    Click(f64),
    Marker(bool),
}

/// The most commands `Engine` may hold, whatever is sent.
const HELD_BOUND: usize = 256;

/// What the snapshots and racks in a test share: the reference counts say how
/// many snapshots are alive.
struct Parts {
    banks: Vec<Arc<DpcmBank>>,
    ctl: Arc<TrackCtl>,
    samples: [chip::samples::SampleRef; chip::samples::SAMPLE_COUNT],
}

impl Parts {
    fn new() -> Self {
        let bank = |v: u64| Arc::new(DpcmBank { data: vec![v as u8; chip::samples::USER_ROM], version: v, ..Default::default() });
        Self {
            banks: (1..=3).map(bank).collect(),
            ctl: Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0])),
            samples: chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]),
        }
    }

    /// Snapshots alive anywhere: queued, held, playing or waiting to be freed.
    fn snapshots(&self) -> usize {
        self.banks.iter().map(|b| Arc::strong_count(b) - 1).sum()
    }

    fn command(&self, op: Op) -> Command {
        match op {
            Op::Song(v) => Command::Song(Box::new(SongSnapshot::build([], v).with_dpcm(self.banks[v as usize % self.banks.len()].clone()))),
            Op::Rack(n) => {
                let track = |id, voices| StudioTrack::new(id, VoiceKind::Pulse, self.ctl.clone(), voices, self.samples);
                // Track 1 stays (its voices carry over); the other one says which rack it is.
                Command::Rack(Box::new(Rack::new(vec![track(1, 1 + n as usize % 3), track(n + 100, 1)])))
            }
            Op::Play => Command::Play,
            Op::Stop => Command::Stop,
            Op::Seek(t) => Command::Seek(t),
            Op::Bpm(b) => Command::Bpm(b),
            Op::LoopEnd(t) => Command::LoopEnd(t),
            Op::LoopStart(t) => Command::LoopStart(t),
            Op::Preview(lane, note) => Command::Preview { lane, note },
            Op::Audition(lane, pitch) => Command::Audition { lane, pitch },
            Op::Mute(m) => Command::Mute(m),
            Op::Solo(m) => Command::Solo(m),
            Op::Param(lane, id, value) => Command::Param { lane, id, value },
            Op::Vrc6(on) => Command::Vrc6(on),
            Op::Filter(f) => Command::Filter(f),
            Op::Gain(g) => Command::Gain(g),
            Op::LaneGains(g) => Command::LaneGains([g; 8]),
            Op::MasterGain(g) => Command::MasterGain(g),
            Op::Stall(us) => Command::TestStall(us),
            Op::Pilot(hz) => Command::TestPilot(hz),
            Op::Click(t) => Command::TestClickAt(t),
            Op::Marker(on) => Command::TestMarker(on),
        }
    }
}

fn op_of(c: &Command) -> Op {
    match c {
        Command::Song(s) => Op::Song(s.version),
        Command::Rack(r) => Op::Rack(r.tracks[1].id - 100),
        Command::Play => Op::Play,
        Command::Stop => Op::Stop,
        Command::Seek(t) => Op::Seek(*t),
        Command::Bpm(b) => Op::Bpm(*b),
        Command::LoopEnd(t) => Op::LoopEnd(*t),
        Command::LoopStart(t) => Op::LoopStart(*t),
        Command::Preview { lane, note } => Op::Preview(*lane, *note),
        Command::Audition { lane, pitch } => Op::Audition(*lane, *pitch),
        Command::Mute(m) => Op::Mute(*m),
        Command::Solo(m) => Op::Solo(*m),
        Command::Param { lane, id, value } => Op::Param(*lane, *id, *value),
        Command::Vrc6(on) => Op::Vrc6(*on),
        Command::Filter(f) => Op::Filter(*f),
        Command::Gain(g) => Op::Gain(*g),
        Command::LaneGains(g) => Op::LaneGains(g[0]),
        Command::MasterGain(g) => Op::MasterGain(*g),
        Command::TestStall(us) => Op::Stall(*us),
        Command::TestPilot(hz) => Op::Pilot(*hz),
        Command::TestClickAt(t) => Op::Click(*t),
        Command::TestMarker(on) => Op::Marker(*on),
        Command::Console(_) => unreachable!("the stress test sends no console"),
        Command::TrackFx { .. } | Command::MainFx(_) => unreachable!("the stress test sends no effects"),
        Command::MainBypass(_) => unreachable!("the stress test sends no Main bypass"),
    }
}

/// The state a command sets: its kind, and for a control its lane and which.
/// Play and Stop set the same one.
fn key(op: &Op) -> (std::mem::Discriminant<Op>, u8, Option<ParamId>) {
    let of = std::mem::discriminant;
    match op {
        Op::Stop => (of(&Op::Play), 0, None),
        Op::Param(lane, id, _) => (of(op), *lane, Some(*id)),
        // A preview and a browser audition sound in the same place.
        Op::Preview(lane, _) | Op::Audition(lane, _) => (of(&Op::Preview(0, None)), *lane, None),
        _ => (of(op), 0, None),
    }
}

/// splitmix64: the same sequence everywhere, from the seed alone.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Generates edits the way a session does: single commands and gestures (a
/// dial drag, a loop drag, an audition, a restart, opening a project).
struct Script {
    rng: Rng,
    n: u64,
    todo: std::collections::VecDeque<Op>,
}

impl Script {
    fn new(seed: u64) -> Self {
        Self { rng: Rng(seed), n: 0, todo: Default::default() }
    }

    fn next(&mut self) -> Op {
        while self.todo.is_empty() {
            self.gesture();
        }
        self.n += 1;
        self.todo.pop_front().unwrap()
    }

    fn gesture(&mut self) {
        let r = &mut self.rng;
        let q = &mut self.todo;
        let n = self.n;
        let lane = r.below(8) as u8;
        match r.below(27) {
            // A browser audition, and perhaps its release.
            25 => {
                q.push_back(Op::Audition(lane, 24 + r.below(60) as u8));
                if r.below(2) == 0 {
                    q.push_back(Op::Preview(lane, None));
                }
            }
            0..=3 => {
                let id = ParamId::ALL[r.below(10) as usize];
                q.extend((0..1 + r.below(30)).map(|i| Op::Param(lane, id, ((n + i) % 16) as i8)));
            }
            4 => q.push_back(Op::Mute(r.next() as u8)),
            5 => q.push_back(Op::Solo(r.next() as u8)),
            6..=8 => q.push_back(Op::Song(n + 1)),
            9 => q.push_back(Op::Rack((n % 1_000_000) as u32)),
            10 => q.push_back(Op::Play),
            11 => q.push_back(Op::Stop),
            12 => q.push_back(Op::Seek(r.below(20_000) as f64)),
            // Space twice: the transport restarts where it was.
            13 => q.extend([Op::Stop, Op::Seek(r.below(20_000) as f64), Op::Play]),
            14 => q.push_back(Op::Bpm(60.0 + r.below(200) as f64)),
            15 => q.push_back(Op::LoopEnd((4 + r.below(80)) as f64 * 240.0)),
            16 => q.push_back(Op::LoopStart(r.below(40) as f64 * 240.0)),
            // A loop drag: both ends, many times.
            17 => {
                for _ in 0..1 + r.below(12) {
                    q.extend([Op::LoopStart(r.below(8) as f64 * 240.0), Op::LoopEnd((8 + r.below(60)) as f64 * 240.0)]);
                }
            }
            18..=19 => {
                let vol = (r.below(2) == 0).then(|| r.below(16) as u8);
                q.push_back(Op::Preview(lane, Some((24 + r.below(60) as u8, vol))));
                if r.below(2) == 0 {
                    q.push_back(Op::Preview(lane, None));
                }
            }
            20 => q.push_back(Op::Vrc6(r.below(2) == 0)),
            21 => q.push_back(Op::Filter(FilterMode::ALL[r.below(4) as usize])),
            22 => q.extend([Op::Gain(r.below(100) as f32 / 100.0), Op::LaneGains(r.below(100) as f32 / 100.0)]),
            23 => q.push_back(Op::MasterGain(r.below(100) as f32 / 100.0)),
            // Opening a project.
            24 => q.extend([
                Op::Stop,
                Op::Seek(0.0),
                Op::Bpm(60.0 + r.below(200) as f64),
                Op::LoopStart(r.below(8) as f64 * 240.0),
                Op::LoopEnd((8 + r.below(60)) as f64 * 240.0),
                Op::Vrc6(r.below(2) == 0),
                Op::Rack((n % 1_000_000) as u32),
                Op::Song(n + 1),
            ]),
            _ => q.extend([Op::Stall(r.below(20) as u32), Op::Pilot(r.below(3) as f32 * 440.0), Op::Click(r.below(9) as f64 - 1.0), Op::Marker(r.below(2) == 0)]),
        }
    }
}

/// Everything the commands set that can be read back, as text (the failure
/// message shows both). The lane gains are the one thing that can't; the
/// order test covers them.
fn state(c: &Core) -> String {
    let p = &c.mix.player;
    let racks: Vec<_> = c.mix.rack.tracks.iter().map(|t| (t.id, t.capacity())).collect();
    // With the audition bit, which only a lane that has a preview reads.
    let preview: Vec<_> = (0..).zip(&p.driver.preview).map(|(lane, n)| n.map(|n| (n.pitch, n.volume, p.driver.auditions >> lane & 1))).collect();
    format!(
        "song {} dpcm {} rom {} racks {racks:?} playing {} pos {} bpm {} loop {}..{} preview {preview:?} mute {} solo {} params {:?} vrc6 {} {} filter {:?} gain {} master {} pilot {} click {} marker {}",
        c.song.version,
        c.dpcm_version,
        p.synth.rom[chip::samples::USER_BASE],
        p.playing(),
        p.position(),
        p.bpm(),
        p.loop_start(),
        p.loop_end(),
        p.driver.mute,
        p.driver.solo,
        p.driver.params.values,
        p.driver.vrc6,
        p.synth.vrc6_on(),
        p.synth.filter_mode(),
        c.gain,
        c.mix.master(),
        c.pilot_hz,
        c.click_at,
        c.marker,
    )
}

/// A core that gets every command at once, with no queue to speak of.
struct Direct {
    core: Box<Core>,
    tx: Producer<Command>,
    garbage: Consumer<Garbage>,
}

impl Direct {
    fn new() -> Self {
        let (tx, rx) = rtrb::RingBuffer::new(1);
        let (gtx, garbage) = rtrb::RingBuffer::new(1);
        Self { core: Core::new(48_000, rx, gtx, Arc::default(), Instant::now()), tx, garbage }
    }

    fn apply(&mut self, cmd: Command) {
        assert!(self.tx.push(cmd).is_ok());
        {
            let _no_alloc = NoAllocGuard::new();
            self.core.drain_commands();
        }
        assert_eq!(self.core.cmds.slots(), 0, "applied at once");
        while self.garbage.pop().is_ok() {}
    }
}

/// The audio side takes what is queued (no rendering: the position stays where
/// the commands put it), the UI ticks, until nothing is left.
fn drain_all(e: &mut Engine, c: &mut Core) {
    for _ in 0..100 {
        {
            let _no_alloc = NoAllocGuard::new();
            c.drain_commands();
        }
        e.collect_garbage();
        if e.held.is_empty() && c.cmds.slots() == 0 {
            return;
        }
    }
    panic!("the queue doesn't drain: {} held, {} queued", e.held.len(), c.cmds.slots());
}

/// The state after a full drain is the state with no queue, transport and
/// auditions included: 600 device losses, up to 4,000 commands in each, the
/// transport frozen so that even the position must match exactly.
#[test]
fn final_state_equals_no_queue() {
    for seed in 0..60u64 {
        let parts = Parts::new();
        let (mut e, mut c) = Engine::detached();
        let mut direct = Direct::new();
        let mut script = Script::new(0xB9_0000 + seed);
        let mut held_max = 0;
        for round in 0..10 {
            // No device: nothing drains. 200..4200 commands (some rounds don't
            // fill the queue, most do).
            for _ in 0..200 + script.rng.below(4_000) {
                let op = script.next();
                direct.apply(parts.command(op));
                e.send(parts.command(op));
                held_max = held_max.max(e.held.len());
                // Now and then a callback gets through, without a UI tick: it
                // takes what it has garbage room for, and the next send goes on.
                if script.rng.below(1_500) == 0 {
                    c.drain_commands();
                }
            }
            drain_all(&mut e, &mut c);
            assert_eq!(state(&c), state(&direct.core), "seed {seed}, round {round}: queued, then the same with no queue");
        }
        // Proof that the queue was full: it refused at least a whole queue's worth.
        assert!(e.dropped_commands() > 1_024, "the queue was full: {}", e.dropped_commands());
        assert!((10..=HELD_BOUND).contains(&held_max), "held: {held_max}");
    }
}

/// The exact sequence that arrives, with a consumer thread that is slow,
/// bursty or stopped: the sent sequence with superseded commands left out.
#[test]
fn nothing_reordered_nothing_lost() {
    for seed in 0..4u64 {
        let parts = Parts::new();
        let (mut e, mut c) = Engine::detached();
        let mut script = Script::new(0xB9_1000 + seed);
        let (mut sent, mut got): (Vec<Op>, Vec<Op>) = Default::default();
        for round in 0..6 {
            let stop = Arc::new(AtomicBool::new(false));
            let stop2 = stop.clone();
            let pace = Rng(seed * 100 + round).next();
            // The device: takes up to 120 commands per period. Every third
            // round it takes none.
            let idle = round % 3 == 2;
            let device = std::thread::spawn(move || {
                let mut log = Vec::new();
                let mut rng = Rng(pace);
                while !stop2.load(Ordering::Acquire) {
                    for _ in 0..if idle { 0 } else { rng.below(120) } {
                        if let Ok(Command::Song(_) | Command::Rack(_)) = c.cmds.peek() {
                            if c.garbage.slots() == 0 {
                                break;
                            }
                        }
                        let Ok(cmd) = c.cmds.pop() else { break };
                        log.push(op_of(&cmd));
                        match cmd {
                            Command::Song(s) => assert!(c.garbage.push(Garbage::Song(s)).is_ok()),
                            Command::Rack(r) => assert!(c.garbage.push(Garbage::Rack(r)).is_ok()),
                            _ => {}
                        }
                    }
                    std::thread::sleep(Duration::from_micros(50 + rng.below(300)));
                }
                (c, log)
            });
            let first = sent.len();
            let mut at_once = 0;
            for i in 0..4_000 {
                let op = script.next();
                sent.push(op);
                at_once += e.send(parts.command(op)) as usize;
                if i % 64 == 0 {
                    e.collect_garbage();
                }
            }
            stop.store(true, Ordering::Release);
            if idle {
                assert!(at_once <= 1024, "a queue of 1024 took {at_once}");
            }
            let (back, log) = device.join().unwrap();
            c = back;
            got.extend(log);
            continue_with(&mut e, &mut c, &mut got);
            check(&sent, &got, seed, round, first);
        }
        assert!(e.dropped_commands() > 1_000, "the queue was full: {}", e.dropped_commands());
        // Everything not refused arrived: nothing accepted was lost.
        assert!(got.len() as u64 >= sent.len() as u64 - e.dropped_commands());
        assert_eq!(got.len() as u64, e.sent);
    }

    /// The device is back: it takes everything that is left.
    fn continue_with(e: &mut Engine, c: &mut Core, got: &mut Vec<Op>) {
        loop {
            e.collect_garbage();
            while let Ok(cmd) = c.cmds.pop() {
                got.push(op_of(&cmd));
            }
            if e.held.is_empty() && c.cmds.slots() == 0 {
                return;
            }
        }
    }

    fn check(sent: &[Op], got: &[Op], seed: u64, round: u64, first: usize) {
        // `got` is `sent` with elements left out (the greedy match is exact).
        let mut at = 0;
        for (i, g) in got.iter().enumerate() {
            match sent[at..].iter().position(|s| s == g) {
                Some(k) => at += k + 1,
                None => panic!("seed {seed}, round {round}: arrival {i} of {} ({g:?}) is out of order, repeated or never sent", got.len()),
            }
        }
        // Every control's last value arrived last. (Not an audition's with a
        // later Play: that clears it, so it need not arrive; what is then
        // sounding is `final_state_equals_no_queue`'s to check.)
        let last = |v: &[Op]| v.iter().map(|o| (key(o), *o)).collect::<HashMap<_, _>>();
        let (s, g) = (last(&sent[first..]), last(got));
        let cleared = |op: &Op| {
            let at = |o: &Op| sent.iter().rposition(|s| s == o);
            matches!(op, Op::Preview(..) | Op::Audition(..)) && at(op) < at(&Op::Play)
        };
        for (k, want) in s {
            if cleared(&want) {
                continue;
            }
            assert_eq!(g.get(&k), Some(&want), "seed {seed}, round {round}: the last one sent");
        }
    }
}

/// The real callback on its own thread, under the allocation checker, while
/// the UI sends faster than it drains; the device goes away and comes back
/// (another sample rate each time) with commands sent in between.
#[test]
fn under_load_through_device_changes() {
    for seed in 0..6u64 {
        let parts = Parts::new();
        let (mut e, mut c) = Engine::detached();
        let mut direct = Direct::new();
        let mut script = Script::new(0xB9_2000 + seed);
        for round in 0..6u64 {
            let send = |e: &mut Engine, direct: &mut Direct, op| {
                direct.apply(parts.command(op));
                e.send(parts.command(op));
                assert!(e.held.len() <= HELD_BOUND, "held: {}", e.held.len());
            };
            // No device.
            for _ in 0..2_500 {
                let op = script.next();
                send(&mut e, &mut direct, op);
            }
            assert!(!e.held.is_empty(), "the queue is full with the device gone");
            assert!(e.audible_position().is_none(), "the engine hasn't caught up");
            // The device comes back, as the host does it.
            c.set_sample_rate([48_000, 44_100, 96_000][round as usize % 3]);
            c.stream_started();
            let stop = Arc::new(AtomicBool::new(false));
            let stop2 = stop.clone();
            let frames = [64usize, 256, 512][round as usize % 3];
            let audio = std::thread::spawn(move || {
                let mut out = vec![0f32; frames * 2];
                while !stop2.load(Ordering::Acquire) {
                    c.process(&mut out, 2, 0);
                    std::thread::sleep(Duration::from_micros(500));
                }
                c
            });
            for i in 0..2_500 {
                let op = script.next();
                send(&mut e, &mut direct, op);
                if i % 100 == 0 {
                    e.collect_garbage();
                    std::thread::sleep(Duration::from_micros(200));
                }
            }
            // The transport moves while it plays, so the round ends by
            // parking it; everything else must match as it is.
            send(&mut e, &mut direct, Op::Stop);
            send(&mut e, &mut direct, Op::Seek(960.0 * (round + 1) as f64));
            let t0 = Instant::now();
            while e.pending() > 0 {
                e.collect_garbage();
                std::thread::sleep(Duration::from_micros(500));
                assert!(t0.elapsed() < Duration::from_secs(60), "the engine never caught up: {} pending", e.pending());
            }
            stop.store(true, Ordering::Release);
            c = audio.join().unwrap();
            assert_eq!(state(&c), state(&direct.core), "seed {seed}, round {round}: queued, then the same with no queue");
            assert_eq!(e.pending(), 0);
            assert!(e.audible_position().is_some(), "caught up");
        }
        assert!(e.dropped_commands() > 2_000, "the queue was full: {}", e.dropped_commands());
    }
}

/// 200,000 commands with no device: the held list and the snapshots alive
/// have a fixed bound, and the state is still the newest. A loop end dragged
/// down one tick at a time, with no seek, is the worst case for the list.
#[test]
fn memory_is_bounded() {
    let parts = Parts::new();
    let (mut e, mut c) = Engine::detached();
    let mut script = Script::new(0xB9_3000);
    let (mut held_max, mut snapshots_max) = (0, 0);
    let mut last = HashMap::new();
    for i in 0..200_000u64 {
        let op = match i {
            150_000.. => Op::LoopEnd((400_000 - i) as f64),
            _ => script.next(),
        };
        last.insert(key(&op), op);
        e.send(parts.command(op));
        held_max = held_max.max(e.held.len());
        snapshots_max = snapshots_max.max(parts.snapshots());
    }
    assert!(held_max <= HELD_BOUND, "held: {held_max}");
    assert!(e.held.capacity() <= 2 * HELD_BOUND, "room for {}", e.held.capacity());
    // At most the queue's, and the held one (the core still has its first).
    assert!(snapshots_max <= 1024 + 1, "snapshots alive: {snapshots_max}");
    drain_all(&mut e, &mut c);
    let p = &c.mix.player;
    assert_eq!(last[&key(&Op::LoopEnd(0.0))], Op::LoopEnd(p.loop_end()), "the newest loop end");
    assert_eq!(last[&key(&Op::Bpm(0.0))], Op::Bpm(p.bpm()), "the newest tempo");
    assert_eq!(last[&key(&Op::Song(0))], Op::Song(c.song.version), "the newest song");
    assert_eq!(parts.snapshots(), 1, "all the others are freed: only the playing one is left");
}

/// Hold `Preview`, `Stop`, `Play` and then `Stop` again: the first `Stop` has
/// to stay, or the `Play` finds the transport playing and doesn't release the
/// audition, which then sounds on.
#[test]
fn a_held_restart_still_clears_the_audition() {
    let (mut e, mut c) = Engine::detached();
    e.send(Command::Play);
    c.drain_commands();
    for _ in 0..1024 {
        e.send(Command::Bpm(150.0));
    }
    e.send(Command::Preview { lane: 0, note: Some((60, None)) });
    e.send(Command::Stop);
    e.send(Command::Play);
    e.send(Command::Stop);
    drain_all(&mut e, &mut c);
    let p = &c.mix.player;
    assert_eq!((p.playing(), p.driver.preview[0].is_some()), (false, false), "(playing, auditioning)");
}

/// A held browser audition on one lane doesn't replace another lane's, and it
/// replaces (and is replaced by) a preview on its own lane only.
#[test]
fn held_auditions_keep_their_lanes() {
    let (mut e, mut c) = Engine::detached();
    for _ in 0..1024 {
        e.send(Command::Bpm(150.0));
    }
    e.send(Command::Audition { lane: 0, pitch: 60 });
    e.send(Command::Audition { lane: 1, pitch: 61 });
    e.send(Command::Preview { lane: 2, note: Some((62, None)) });
    e.send(Command::Preview { lane: 1, note: None });
    e.send(Command::Audition { lane: 2, pitch: 63 });
    assert_eq!(e.held.len(), 3, "one per lane");
    drain_all(&mut e, &mut c);
    let d = &c.mix.player.driver;
    let pitch = |lane: usize| d.preview[lane].map(|n| n.pitch);
    assert_eq!(([pitch(0), pitch(1), pitch(2)], d.auditions), ([Some(60), None, Some(63)], 0b101), "(lanes' notes, auditions)");
}

/// A seek is wrapped by the loop it was made under, not by a later one.
#[test]
fn a_held_seek_keeps_the_loop_it_was_made_under() {
    let (mut e, mut c) = Engine::detached();
    for _ in 0..1024 {
        e.send(Command::Bpm(150.0));
    }
    e.send(Command::LoopEnd(3_840.0));
    e.send(Command::Seek(4_800.0));
    e.send(Command::LoopEnd(9_600.0));
    drain_all(&mut e, &mut c);
    let p = &c.mix.player;
    assert_eq!((p.loop_end(), p.position()), (9_600.0, 960.0), "(loop end, position)");
}
