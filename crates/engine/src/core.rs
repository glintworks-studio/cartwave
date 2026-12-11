//! The audio-thread side: owns the chip `Player` and the current song
//! snapshot, applies commands, renders, and publishes state.
//!
//! Rules (enforced with `NoAllocGuard` while `process` runs): no locks, no
//! allocation or freeing, no I/O or logging. Old song snapshots go back to
//! the UI thread through the garbage queue. Time stamps use `Instant::now`
//! (QueryPerformanceCounter on Windows, a user-mode read; cpal reads it on
//! this thread too).

use crate::alloc_check::NoAllocGuard;
use crate::command::Command;
use crate::console::Live;
use crate::fx::Chain;
use chip::engine6502::console::Queued;
use crate::mixdown::Mixdown;
use crate::studio::{Rack, TrackFx};
use crate::shared::{PositionSnapshot, Shared};
use crate::song::SongSnapshot;
use chip::blep::DELAY as BLEP_DELAY;
use chip::driver::LANES;
use chip::tables::CPU_HZ_NTSC;
use rtrb::{Consumer, Producer};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

/// Largest chunk rendered at once; bigger callbacks are split.
const SCRATCH_FRAMES: usize = 4096;
/// Callbacks ignored by the underrun detectors after a stream (re)start: the
/// first ones legitimately see an empty device buffer.
const WARMUP_CALLBACKS: u64 = 3;
/// Length of the A/V sync test click.
const CLICK_FRAMES: u32 = 48;

/// What the audio thread hands back to the UI thread to free.
pub enum Garbage {
    Song(Box<SongSnapshot>),
    Rack(Box<Rack>),
    Console(Box<Live>),
    /// Batch 4: a track's audio effects (replaced, taken off and drained,
    /// or sent for a track that isn't there), and Main's old chain.
    TrackFx(Box<TrackFx>),
    Chain(Box<Chain>),
}

pub struct Core {
    mix: Box<Mixdown>,
    song: Box<SongSnapshot>,
    cmds: Consumer<Command>,
    garbage: Producer<Garbage>,
    shared: Arc<Shared>,
    epoch: Instant,
    scratch: Box<[f32; SCRATCH_FRAMES]>,
    /// The right channel (a copy of `scratch` until a studio track is panned).
    scratch_r: Box<[f32; SCRATCH_FRAMES]>,
    sample_rate: u32,
    gain: f32,
    /// Version of the DPCM bank in the sample ROM.
    dpcm_version: u64,
    // Underrun detection.
    last_cb_ns: Option<u64>,
    /// Last callback of any stream (not reset on a rebuild), so the largest
    /// gap includes the silence while a stream is rebuilt.
    prev_any_cb_ns: Option<u64>,
    stream_callbacks: u64,
    /// Largest callback seen (the device buffer; the first callback gets it all).
    capacity: u32,
    /// Smallest callback seen (the device period).
    period_frames: u32,
    // Test hooks.
    stall_us: u32,
    pilot_hz: f32,
    pilot_phase: f64,
    click_at: f64,
    click_left: u32,
    marker: bool,
    marker_state: u32,
    commands_seen: u64,
    /// Serial numbers for audition notes (each one retriggers).
    preview_serial: u32,
    /// Live playback through our 6502 engine (T49b): the timeline and the
    /// snapshots of the console the player holds (`Command::Console`).
    live: Option<Box<Live>>,
    /// The timeline's next frame to queue for the player; `None`: the
    /// player follows its own clock (stopped, not joined, or a change the
    /// console wasn't built for).
    live_next: Option<usize>,
}

impl Core {
    pub fn new(
        sample_rate: u32,
        cmds: Consumer<Command>,
        garbage: Producer<Garbage>,
        shared: Arc<Shared>,
        epoch: Instant,
    ) -> Box<Self> {
        Box::new(Self {
            mix: Box::new(Mixdown::new(sample_rate as f64)),
            song: Box::default(),
            cmds,
            garbage,
            shared,
            epoch,
            scratch: Box::new([0.0; SCRATCH_FRAMES]),
            scratch_r: Box::new([0.0; SCRATCH_FRAMES]),
            sample_rate,
            gain: 1.0,
            dpcm_version: 0,
            last_cb_ns: None,
            prev_any_cb_ns: None,
            stream_callbacks: 0,
            capacity: 0,
            period_frames: 0,
            stall_us: 0,
            pilot_hz: 0.0,
            pilot_phase: 0.0,
            click_at: -1.0,
            click_left: 0,
            marker: false,
            marker_state: 0x9E37_79B9,
            commands_seen: 0,
            preview_serial: 0,
            live: None,
            live_next: None,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// The console's player (read-only: tests and probes).
    pub fn player(&self) -> &chip::player::Player {
        &self.mix.player
    }

    /// A new output sample rate (host only, with no stream running).
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        if sample_rate != self.sample_rate {
            self.mix.set_sample_rate(sample_rate as f64);
            self.sample_rate = sample_rate;
        }
    }

    /// Called by the host after a stream (re)build, before the first callback.
    pub fn stream_started(&mut self) {
        self.last_cb_ns = None;
        self.stream_callbacks = 0;
        self.capacity = 0;
        self.period_frames = 0;
    }

    fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    fn drain_commands(&mut self) {
        loop {
            // A new song or rack needs a free garbage slot for the old one;
            // otherwise leave it queued until the UI has collected garbage.
            if let Ok(Command::Song(_) | Command::Rack(_) | Command::Console(_) | Command::TrackFx { .. } | Command::MainFx(_)) = self.cmds.peek() {
                if self.garbage.slots() == 0 {
                    break;
                }
            }
            let Ok(cmd) = self.cmds.pop() else { break };
            self.commands_seen += 1;
            let mix = &mut self.mix;
            match cmd {
                Command::Song(mut s) => {
                    let now = self.epoch.elapsed().as_nanos() as u64;
                    if s.sent_ns > 0 {
                        self.shared
                            .send_to_engine_max_ns
                            .fetch_max(now.saturating_sub(s.sent_ns), Ordering::Relaxed);
                    }
                    std::mem::swap(&mut self.song, &mut s);
                    // New imported samples: copy them into the sample ROM (no
                    // allocation; the old snapshot keeps its bank alive).
                    if self.song.dpcm.version != self.dpcm_version {
                        let d = &self.song.dpcm;
                        if d.data.len() == chip::samples::USER_ROM {
                            mix.player.synth.rom[chip::samples::USER_BASE..].copy_from_slice(&d.data);
                            mix.set_user_samples(d.refs);
                        }
                        self.dpcm_version = d.version;
                    }
                    // Cannot fail: checked above.
                    let _ = self.garbage.push(Garbage::Song(s));
                    let p = &mut mix.player;
                    // The driver reads the song on every frame tick: the edit
                    // is heard at the next one.
                    let wait = p.next_tick_cycle().saturating_sub(p.synth.cycle);
                    let wait_ns = (wait as f64 / CPU_HZ_NTSC * 1e9) as u64;
                    self.shared.edit_to_tick_max_ns.fetch_max(wait_ns, Ordering::Relaxed);
                    self.shared.edits_applied.fetch_add(1, Ordering::Relaxed);
                    // Notes don't move the timeline; a new tempo map does.
                    self.check_live();
                }
                Command::Rack(r) => {
                    let old = mix.adopt_rack(r);
                    // Cannot fail: checked above.
                    let _ = self.garbage.push(Garbage::Rack(old));
                }
                Command::Console(mut b) => {
                    // Where the old timeline was: a console with the same
                    // timeline carries on at the same frame.
                    let at = mix.player.console.as_ref().and_then(|c| c.queued_frame()).or(self.live_next);
                    let same = self.live.as_ref().is_some_and(|l| l.timeline_id == b.timeline_id);
                    std::mem::swap(&mut mix.player.console, &mut b.console);
                    // The old console holds nothing on the heap: dropped here.
                    b.console = None;
                    if let Some(old) = self.live.replace(b) {
                        // Cannot fail: checked above.
                        let _ = self.garbage.push(Garbage::Console(old));
                    }
                    self.join_live(if same { at } else { None });
                }
                Command::MasterGain(g) => mix.set_master(g),
                Command::MainBypass(on) => mix.set_main_bypass(on),
                Command::TrackFx { id, fx } => {
                    if let Some(old) = mix.set_track_fx(id, fx) {
                        // Cannot fail: checked above.
                        let _ = self.garbage.push(Garbage::TrackFx(old));
                    }
                }
                Command::MainFx(chain) => {
                    if let Some(old) = mix.set_main_fx(chain) {
                        // Cannot fail: checked above.
                        let _ = self.garbage.push(Garbage::Chain(old));
                    }
                }
                Command::Play => {
                    let from_stop = !mix.player.playing();
                    mix.player.play();
                    if from_stop {
                        self.join_live(None);
                    }
                }
                Command::Stop => {
                    mix.player.stop();
                    self.leave_live();
                }
                Command::Seek(t) => {
                    mix.player.seek(t);
                    self.join_live(None);
                }
                Command::Bpm(b) => {
                    mix.player.set_bpm(b);
                    self.check_live();
                }
                Command::LoopEnd(t) => {
                    mix.player.set_loop_end(t);
                    self.check_live();
                }
                Command::LoopStart(t) => {
                    mix.player.set_loop_start(t);
                    self.check_live();
                }
                Command::Preview { lane, note } => preview(&mut mix.player, &mut self.preview_serial, lane, note, false),
                Command::Audition { lane, pitch } => preview(&mut mix.player, &mut self.preview_serial, lane, Some((pitch, None)), true),
                Command::Mute(m) => {
                    mix.player.driver.mute = m;
                    self.check_live();
                }
                Command::Solo(m) => {
                    mix.player.driver.solo = m;
                    self.check_live();
                }
                Command::Param { lane, id, value } => {
                    if (lane as usize) < LANES {
                        mix.player.driver.params.set(lane as usize, id, value as i32);
                        self.check_live();
                    }
                }
                Command::Vrc6(on) => {
                    mix.player.set_vrc6(on);
                    self.check_live();
                }
                Command::Filter(m) => mix.set_filter(m),
                Command::Gain(g) => self.gain = g,
                Command::LaneGains(g) => mix.player.synth.set_gains(g),
                Command::TestStall(us) => self.stall_us = us,
                Command::TestPilot(hz) => self.pilot_hz = hz,
                Command::TestClickAt(t) => self.click_at = t,
                Command::TestMarker(on) => self.marker = on,
            }
        }
    }

    /// Whether the live console was built for what plays now (its song,
    /// tempo, loop and controls).
    fn live_fits(&self) -> bool {
        let p = &self.mix.player;
        self.live.as_ref().is_some_and(|l| {
            p.console.is_some() && l.version == self.song.version && l.setup == crate::console::Setup::of(p, &self.song.view())
        })
    }

    /// Live playback joins the console's timeline (T49b, spec §6.1): at
    /// frame `at`, or else the first one at or after the position; the
    /// console and the driver take that frame's state from the snapshot
    /// before it (`Player::join_console`). Only while playing what the
    /// console was built for; otherwise the player follows its own clock.
    fn join_live(&mut self, at: Option<usize>) {
        self.leave_live();
        if !self.mix.player.playing() || !self.live_fits() {
            return;
        }
        let Some(live) = self.live.as_ref() else { return };
        let p = &mut self.mix.player;
        let Some(k) = at.filter(|&k| k < live.ticks.len()).or_else(|| live.frame_at(p.position())) else { return };
        let s = live.snap_before(k);
        if p.join_console(&self.song.view(), k, (s.engine.as_ref(), &s.driver), &live.ticks[s.frame..k]) {
            self.live_next = Some(k);
            self.shared.console_joins.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The player follows its own clock from here.
    fn leave_live(&mut self) {
        self.live_next = None;
        if let Some(c) = self.mix.player.console.as_mut() {
            c.clear_ticks();
        }
    }

    /// After a change: the timeline stops if the console no longer fits.
    fn check_live(&mut self) {
        if self.live_next.is_some() && !self.live_fits() {
            self.leave_live();
        }
    }

    /// Queues the timeline's next ticks for the player (more than a piece
    /// of `SCRATCH_FRAMES` uses); after the last, the loop goes back.
    fn feed_live(&mut self) {
        let (Some(live), Some(mut k)) = (self.live.as_ref(), self.live_next) else { return };
        let Some(c) = self.mix.player.console.as_mut() else { return };
        while c.queue_room() > 0 {
            if k < live.ticks.len() {
                c.push_tick(Queued { tick: live.ticks[k], frame: k, back: false });
                k += 1;
            } else if let (Some(w), true) = (live.loop_frame, c.loop_point.is_some()) {
                c.push_tick(Queued { tick: live.ticks[w], frame: w, back: true });
                k = w + 1;
            } else {
                break;
            }
        }
        self.live_next = Some(k);
    }

    /// The test click and pilot (harness hooks) on the left channel
    /// (`left`) or the right one, `n` frames from song position `p0`.
    #[allow(clippy::too_many_arguments)]
    fn test_signals(&mut self, left: bool, p0: f64, tpf: f64, playing: bool, sr: u64, n: usize) {
        let buf = if left { &mut self.scratch[..n] } else { &mut self.scratch_r[..n] };
        // Test: click when the song position crosses `click_at`.
        if self.click_at >= 0.0 && playing && self.click_left == 0 {
            let k = ((self.click_at - p0) / tpf).ceil();
            if k >= 0.0 && (k as usize) < n {
                self.click_left = CLICK_FRAMES;
                for v in &mut buf[k as usize..] {
                    if self.click_left == 0 {
                        break;
                    }
                    *v = 0.9;
                    self.click_left -= 1;
                }
            }
        } else if self.click_left > 0 {
            for v in buf.iter_mut() {
                if self.click_left == 0 {
                    break;
                }
                *v = 0.9;
                self.click_left -= 1;
            }
        }
        if self.pilot_hz > 0.0 {
            let inc = self.pilot_hz as f64 / sr as f64;
            for v in buf.iter_mut() {
                self.pilot_phase = (self.pilot_phase + inc).fract();
                *v += 0.01 * (self.pilot_phase * std::f64::consts::TAU).sin() as f32;
            }
        }
        if self.marker {
            for v in buf.iter_mut() {
                *v += crate::testkit::marker_next(&mut self.marker_state);
            }
        }
    }

    /// Fills an interleaved output buffer. `ahead_ns` is cpal's
    /// playback - callback time for this buffer.
    pub fn process(&mut self, out: &mut [f32], channels: usize, ahead_ns: u64) {
        let _no_alloc = NoAllocGuard::new();
        let t0 = self.now_ns();
        let channels = channels.max(1);
        let frames = (out.len() / channels) as u32;
        let sr = self.sample_rate as u64;
        let period_ns = frames as u64 * 1_000_000_000 / sr;
        // A second handle (an atomic increment, no allocation) so `self` stays free.
        let shared = self.shared.clone();
        let sh = &*shared;
        sh.audio_tid
            .store(crate::cpu::current_thread_id(), Ordering::Relaxed);

        // ---- underrun detectors
        self.stream_callbacks += 1;
        let warm = self.stream_callbacks > WARMUP_CALLBACKS;
        // (1) Starved: WASAPI asks for more than one device period only after
        // the device ran dry (validated against loopback capture: every stall
        // that produced a dropout, and none that didn't; ENGINE.md). The margin
        // tolerates drivers that alternate e.g. 441/442 frames.
        if warm
            && self.period_frames > 0
            && frames >= self.period_frames + (self.period_frames / 16).max(16)
        {
            sh.xrun_starved.fetch_add(1, Ordering::Relaxed);
        }
        if self.period_frames == 0 || frames < self.period_frames {
            self.period_frames = frames;
        }
        self.capacity = self.capacity.max(frames);
        // (2) Late: more time passed since the last callback than the whole
        // device buffer holds. Coarser on WASAPI (it missed 22-23 ms stalls on
        // a 23.5 ms buffer); kept as an independent second signal.
        if let Some(prev) = self.prev_any_cb_ns {
            sh.max_gap_ns.fetch_max(t0 - prev, Ordering::Relaxed);
        }
        self.prev_any_cb_ns = Some(t0);
        if let Some(last) = self.last_cb_ns {
            let gap = t0 - last;
            let capacity_ns = self.capacity as u64 * 1_000_000_000 / sr;
            // CoreAudio calls back with exactly one period every time, so the
            // largest callback is the period and ordinary scheduling jitter
            // (measured up to 2.3% at 64 frames) would cross it. When no
            // callback has been bigger than the period, allow 1/8 of it (at
            // least 0.25 ms). WASAPI's first callback is the whole device
            // buffer, so its threshold is unchanged.
            let jitter_ns = if self.capacity == self.period_frames {
                (capacity_ns / 8).max(250_000)
            } else {
                0
            };
            if warm && gap > capacity_ns + jitter_ns {
                sh.xrun_late.fetch_add(1, Ordering::Relaxed);
            }
        }
        self.last_cb_ns = Some(t0);
        sh.cb_frames_last.store(frames, Ordering::Relaxed);
        sh.cb_frames_max.fetch_max(frames, Ordering::Relaxed);
        let min = sh.cb_frames_min.load(Ordering::Relaxed);
        if min == 0 || frames < min {
            sh.cb_frames_min.store(frames, Ordering::Relaxed);
        }
        sh.ahead_ns.store(ahead_ns, Ordering::Relaxed);

        self.drain_commands();
        // Tracks whose effects have drained go back to the UI thread.
        while self.garbage.slots() > 0 {
            let Some(d) = self.mix.take_drained() else { break };
            let _ = self.garbage.push(Garbage::TrackFx(d));
        }

        // ---- render
        self.mix.player.sync_tempo(&self.song.view());
        let pos0 = self.mix.player.position();
        let tpf = self.mix.player.ticks_per_sample();
        let playing = self.mix.player.playing();
        let mut done = 0usize;
        while done < frames as usize {
            let n = (frames as usize - done).min(SCRATCH_FRAMES);
            self.feed_live();
            let buf = &mut self.scratch[..n];
            let right = &mut self.scratch_r[..n];
            // Stereo once a studio track is panned; until then `right` is a
            // copy and the output is the mono build's (every channel the same).
            let stereo = self.mix.render_stereo(&self.song, buf, right);
            // The test click and pilot go into both channels (the same
            // samples: the state is replayed for the right one).
            let saved = (self.click_left, self.pilot_phase, self.marker_state);
            self.test_signals(true, pos0 + done as f64 * tpf, tpf, playing, sr, n);
            if stereo {
                let after = (self.click_left, self.pilot_phase, self.marker_state);
                (self.click_left, self.pilot_phase, self.marker_state) = saved;
                self.test_signals(false, pos0 + done as f64 * tpf, tpf, playing, sr, n);
                debug_assert!(after == (self.click_left, self.pilot_phase, self.marker_state));
            }
            let (buf, right) = (&self.scratch[..n], &self.scratch_r[..n]);
            // The Main track's peak (after the master gain; the test click and
            // pilot are in it when a harness turns them on).
            let peak_l = buf.iter().fold(0f32, |m, v| m.max(v.abs()));
            sh.merge_out_peak(peak_l);
            if stereo {
                sh.merge_out_peaks(peak_l, right.iter().fold(0f32, |m, v| m.max(v.abs())));
            } else {
                sh.merge_out_peaks(peak_l, peak_l);
            }
            let dst = &mut out[done * channels..(done + n) * channels];
            if stereo && channels >= 2 {
                sh.merge_out_peak(right.iter().fold(0f32, |m, v| m.max(v.abs())));
                // Left, right; any further channels get the centre (L+R)/2.
                for ((frame, &l), &r) in dst.chunks_exact_mut(channels).zip(buf.iter()).zip(right.iter()) {
                    frame[0] = l * self.gain;
                    frame[1] = r * self.gain;
                    for v in frame[2..].iter_mut() {
                        *v = 0.5 * (l + r) * self.gain;
                    }
                }
            } else if stereo {
                // A mono device: the two channels folded.
                for (frame, (&l, &r)) in dst.iter_mut().zip(buf.iter().zip(right.iter())) {
                    *frame = 0.5 * (l + r) * self.gain;
                }
            } else {
                for (frame, &v) in dst.chunks_exact_mut(channels).zip(buf.iter()) {
                    frame.fill(v * self.gain);
                }
            }
            // Test only: the reference match's copy of what the device gets.
            if let Some(tap) = sh.tap.get() {
                tap.write(&out[done * channels..(done + n) * channels], channels);
            }
            done += n;
        }

        // ---- publish
        let blep_ns = BLEP_DELAY as u64 * 1_000_000_000 / sr;
        sh.publish_position(&PositionSnapshot {
            ticks: pos0,
            ticks_per_frame: tpf,
            loop_start: self.mix.player.loop_start(),
            loop_end: self.mix.player.loop_end(),
            playing,
            callback_ns: t0,
            latency_ns: ahead_ns + blep_ns,
            sample_rate: self.sample_rate,
        });
        let levels = self.mix.player.synth.take_peaks();
        sh.merge_levels(&levels);
        for (a, &v) in sh.note_ons.iter().zip(self.mix.player.driver.note_ons.iter()) {
            a.store(v, Ordering::Relaxed);
        }
        sh.sounding.store(self.mix.player.driver.sounding, Ordering::Relaxed);
        sh.driver_ticks.store(self.mix.player.driver.ticks, Ordering::Relaxed);
        if let Some(c) = self.mix.player.console.as_ref() {
            sh.console_engine_frames.store(c.stats.engine_frames, Ordering::Relaxed);
            sh.console_driver_frames.store(c.stats.driver_frames, Ordering::Relaxed);
        }
        sh.frames.fetch_add(frames as u64, Ordering::Relaxed);
        // After the position: a reader that sees this count sees that position.
        sh.commands.store(self.commands_seen, Ordering::Release);

        // ---- test stall (busy-wait, like a long computation would)
        if self.stall_us > 0 {
            let until = t0 + self.stall_us as u64 * 1000;
            self.stall_us = 0;
            while self.now_ns() < until {
                std::hint::spin_loop();
            }
        }

        let dur = self.now_ns() - t0;
        sh.record_callback(dur, period_ns);
        if dur > period_ns {
            sh.xrun_overrun.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Puts `note` in `lane`'s preview slot (`None` releases). `audition`: it
/// plays the song's preview instrument.
fn preview(p: &mut chip::player::Player, serial: &mut u32, lane: u8, note: Option<(u8, Option<u8>)>, audition: bool) {
    if let Some(slot) = p.driver.preview.get_mut(lane as usize) {
        p.driver.auditions = p.driver.auditions & !(1 << lane) | (audition as u8) << lane;
        *serial = serial.wrapping_add(1);
        let start = *serial;
        *slot = note.map(|(pitch, volume)| chip::driver::Note { start, end: u32::MAX, pitch, volume, inst: chip::instrument::NONE });
    }
}

#[cfg(test)]
mod queue_stress;
#[cfg(test)]
mod fx_swap_tests;
#[cfg(test)]
mod fx_park_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::ClipInput;

    const LANE_PRESET: &str = "Snare";
    const AUDITIONED: &str = "Flute";

    /// Renders `blocks` callbacks of 512 frames (left channel).
    fn pull(c: &mut Core, blocks: usize) -> Vec<f32> {
        let mut out = vec![0f32; 512 * 2];
        let mut all = Vec::new();
        for _ in 0..blocks {
            c.process(&mut out, 2, 30_000_000);
            all.extend(out.iter().step_by(2));
        }
        all
    }

    /// A song with nothing in it but instruments: the factory presets `lane`
    /// (on every channel) and `audition` (the browser's, if any).
    fn bank_song(lane: &str, audition: Option<&str>) -> Command {
        let find = |n: &str| chip::presets::find(n).unwrap().inst;
        let bank = [Some(find(lane)), audition.map(find)].into_iter().flatten().collect();
        let idx = if audition.is_some() { 1 } else { chip::instrument::NONE };
        let song = SongSnapshot::build(std::iter::empty::<ClipInput>(), 1);
        Command::Song(Box::new(song.with_instruments(bank, [0; LANES], idx)))
    }

    /// The sound of `cmds`, sent before the first callback, from a new core.
    fn sound(cmds: Vec<Command>) -> Vec<f32> {
        let (mut c, mut tx, _grx, _) = core();
        for cmd in cmds {
            tx.push(cmd).ok().unwrap();
        }
        pull(&mut c, 40)
    }

    fn key(lane: u8, pitch: u8) -> Command {
        Command::Preview { lane, note: Some((pitch, None)) }
    }

    /// T20: the song keeps the preset auditioned last; a track's own preview
    /// (a piano-roll key) plays the track's instrument all the same.
    #[test]
    fn a_preview_after_an_audition_plays_the_lanes_instrument() {
        for lane in [0u8, 1, 2, 3] {
            let want = sound(vec![bank_song(LANE_PRESET, None), key(lane, 60)]);
            let got = sound(vec![bank_song(LANE_PRESET, Some(AUDITIONED)), key(lane, 60)]);
            assert!(want.iter().any(|&v| v != 0.0));
            assert!(got == want, "lane {lane}: the preview plays the auditioned preset");
        }
    }

    /// T20: the whole gesture. An audition, its release, then a key: bit for
    /// bit what the key sounds like when the preset is taken out in between.
    /// With the key while the audition is still held, too.
    #[test]
    fn the_audition_gesture_then_a_key() {
        for held in [false, true] {
            let run = |take_out: bool| {
                let (mut c, mut tx, _grx, _) = core();
                let mut send = |cmd| tx.push(cmd).ok().unwrap();
                send(bank_song(LANE_PRESET, Some(AUDITIONED)));
                send(Command::Audition { lane: 0, pitch: 60 });
                pull(&mut c, 40);
                if !held {
                    send(Command::Preview { lane: 0, note: None });
                    pull(&mut c, 40);
                }
                if take_out {
                    send(bank_song(LANE_PRESET, None));
                }
                send(key(0, 64));
                pull(&mut c, 40)
            };
            let want = run(true);
            assert!(want.iter().any(|&v| v != 0.0));
            assert!(run(false) == want, "held {held}: the key plays the auditioned preset");
        }
    }

    /// T20: the audition itself plays the preset, as before.
    #[test]
    fn an_audition_plays_the_preset() {
        for lane in [0u8, 1] {
            let got = sound(vec![bank_song(LANE_PRESET, Some(AUDITIONED)), Command::Audition { lane, pitch: 60 }]);
            assert!(got == sound(vec![bank_song(AUDITIONED, None), key(lane, 60)]), "lane {lane}");
            assert!(got != sound(vec![bank_song(LANE_PRESET, None), key(lane, 60)]), "lane {lane}");
        }
        // No preset in the bank (it didn't fit): the lane's instrument.
        let got = sound(vec![bank_song(LANE_PRESET, None), Command::Audition { lane: 0, pitch: 60 }]);
        assert!(got == sound(vec![bank_song(LANE_PRESET, None), key(0, 60)]));
    }

    fn core() -> (Box<Core>, Producer<Command>, Consumer<Garbage>, Arc<Shared>) {
        let (tx, rx) = rtrb::RingBuffer::new(64);
        let (gtx, grx) = rtrb::RingBuffer::new(4);
        let shared = Arc::new(Shared::default());
        let c = Core::new(48_000, rx, gtx, shared.clone(), Instant::now());
        (c, tx, grx, shared)
    }

    /// Audition: `Preview` sounds while stopped and is released by `None`;
    /// it runs inside `process`, under the no-allocation checker like
    /// everything else here.
    #[test]
    fn preview_while_stopped() {
        let (mut c, mut tx, _grx, shared) = core();
        let mut out = vec![0f32; 512 * 2];
        tx.push(Command::Preview { lane: 2, note: Some((45, None)) }).ok().unwrap();
        for _ in 0..4 {
            c.process(&mut out, 2, 30_000_000);
        }
        assert_eq!(shared.note_ons[2].load(Ordering::Relaxed), 1);
        assert!(out.iter().any(|&v| v != 0.0));
        tx.push(Command::Preview { lane: 2, note: None }).ok().unwrap();
        tx.push(Command::Preview { lane: 0, note: Some((69, Some(8))) }).ok().unwrap();
        for _ in 0..4 {
            c.process(&mut out, 2, 30_000_000);
        }
        assert_eq!(shared.note_ons[0].load(Ordering::Relaxed), 1);
        assert_eq!(c.mix.player.driver.sounding, 1, "only the pulse preview sounds");
        // Play clears auditions.
        tx.push(Command::Play).ok().unwrap();
        c.process(&mut out, 2, 30_000_000);
        assert!(c.mix.player.driver.preview.iter().all(|p| p.is_none()));
    }

    /// Batch 4c's audio gate: with the tap set and the marker on, `process`
    /// (under the allocation checker) copies exactly the first output
    /// channel, and the marker is the only change to the sound.
    #[test]
    fn the_output_tap_copies_the_first_channel() {
        let (mut c, mut tx, _grx, shared) = core();
        let tap = Arc::new(crate::testkit::OutputTap::new(1 << 14));
        assert!(shared.tap.set(tap.clone()).is_ok());
        let mut plain = vec![0f32; 480 * 2];
        c.process(&mut plain, 2, 30_000_000);
        assert!(plain.iter().all(|&v| v == 0.0), "silent while stopped, no marker");
        tx.push(Command::TestMarker(true)).ok().unwrap();
        let mut out = vec![0f32; 480 * 2];
        c.process(&mut out, 2, 30_000_000);
        let mut d = std::collections::VecDeque::new();
        let (next, lost) = tap.read(0, &mut d);
        assert_eq!((next, lost), (960, 0));
        let left: Vec<f32> = out.chunks(2).map(|f| f[0]).collect();
        assert_eq!(d.iter().skip(480).copied().collect::<Vec<_>>(), left);
        assert!(left.iter().all(|v| v.abs() <= crate::testkit::MARKER_AMP && *v != 0.0));
        assert!(out.chunks(2).all(|f| f[0] == f[1]), "the marker is in both channels");
    }

    #[test]
    fn plays_and_publishes() {
        let (mut c, mut tx, mut grx, shared) = core();
        let notes = [(0, 960, 69u8, None)];
        let s = SongSnapshot::build([ClipInput { lane: 0, start: 0, len: 960, inst: chip::instrument::NONE, notes: &notes }], 1);
        tx.push(Command::Song(Box::new(s))).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        let mut out = vec![0f32; 512 * 2];
        for _ in 0..10 {
            c.process(&mut out, 2, 30_000_000);
        }
        let p = shared.position().unwrap();
        assert!(p.playing && p.ticks > 0.0);
        assert!(out.iter().any(|&v| v != 0.0));
        assert_eq!(out[0], out[1], "mono duplicated to both channels");
        assert_eq!(shared.note_ons[0].load(Ordering::Relaxed), 1);
        assert_eq!(shared.edits_applied.load(Ordering::Relaxed), 1);
        // The old (empty) snapshot came back for freeing on this thread.
        assert!(grx.pop().is_ok());
        let wait = shared.edit_to_tick_max_ns.load(Ordering::Relaxed);
        assert!(wait <= 16_640_000, "edit heard within one frame tick: {wait}");
    }

    /// Studio tracks in the engine: a rack (two tracks, 8-note chords) and a
    /// bigger rack while playing, all inside `process` under the allocation
    /// checker; the old racks come back to this thread.
    #[test]
    fn studio_rack_plays_and_grows_without_allocating() {
        use crate::song::StudioLane;
        use crate::studio::{StudioTrack, TrackCtl};
        use chip::voice::VoiceKind;
        let (mut c, mut tx, mut grx, _shared) = core();
        let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
        let params = chip::driver::Params::default();
        let ctl: Vec<_> = (0..2).map(|i| Arc::new(TrackCtl::new(1.0, true, 0, params.values[[0, 7][i]]))).collect();
        let rack = |n: usize| {
            Box::new(crate::studio::Rack::new(vec![
                StudioTrack::new(1, VoiceKind::Pulse, ctl[0].clone(), n, samples),
                StudioTrack::new(2, VoiceKind::Saw, ctl[1].clone(), n, samples),
            ]))
        };
        let chord: Vec<_> = [48u8, 52, 55, 59, 62, 65, 69, 72].iter().map(|&p| (0, 19_200, p, None)).collect();
        let lane = |id| StudioLane::build(id, chip::instrument::NONE, [ClipInput { lane: 0, start: 0, len: 19_200, inst: chip::instrument::NONE, notes: &chord }]);
        let s = SongSnapshot::default().with_studio(vec![lane(1), lane(2)]);
        tx.push(Command::Rack(rack(8))).ok().unwrap();
        tx.push(Command::Song(Box::new(s))).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        let mut out = vec![0f32; 256 * 2];
        for _ in 0..40 {
            c.process(&mut out, 2, 0);
        }
        assert_eq!(ctl[0].sounding.load(Ordering::Relaxed), 8);
        assert_eq!(ctl[1].sounding.load(Ordering::Relaxed), 8);
        tx.push(Command::Rack(rack(16))).ok().unwrap();
        tx.push(Command::MasterGain(0.5)).ok().unwrap();
        for _ in 0..40 {
            c.process(&mut out, 2, 0);
        }
        assert_eq!(c.mix.rack.tracks[0].capacity(), 16);
        assert_eq!(ctl[0].sounding.load(Ordering::Relaxed), 8, "the chord kept sounding through the swap");
        assert!(out.iter().any(|&v| v != 0.0));
        let mut racks = 0;
        while let Ok(g) = grx.pop() {
            racks += matches!(g, Garbage::Rack(_)) as usize;
        }
        assert_eq!(racks, 2, "the empty first rack and the 8-voice one came back");
    }

    /// Batch 5: automation on every kind of target (a console lane's
    /// register and macro, a studio track's fader, pan, register and
    /// macro, the Main gain), played inside `process` under the allocation
    /// checker (debug builds abort on an allocation).
    #[test]
    fn automation_plays_without_allocating() {
        use crate::song::StudioLane;
        use crate::studio::{StudioTrack, TrackCtl};
        use chip::auto::{AutoEnv, AutoPoint, AutoTarget};
        use chip::driver::ParamId;
        use chip::voice::VoiceKind;
        let (mut c, mut tx, _grx, shared) = core();
        let samples = chip::samples::build(&mut [0u8; chip::dmc::ROM_SIZE]);
        let ctl = Arc::new(TrackCtl::new(1.0, true, 0, chip::driver::Params::default().values[0]));
        let rack = Box::new(crate::studio::Rack::new(vec![StudioTrack::new(1, VoiceKind::Pulse, ctl.clone(), 8, samples)]));
        let ramp = |a: f32, b: f32| vec![AutoPoint { tick: 0, value: a, curve: 0.0 }, AutoPoint { tick: 3840, value: b, curve: 0.5 }];
        let mut pts = Vec::new();
        let mut envs = Vec::new();
        for (t, a, b) in [(AutoTarget::Gain, 0.0, -20.0), (AutoTarget::Pan, -50.0, 50.0), (AutoTarget::Chip(ParamId::Duty), 0.0, 3.0), (AutoTarget::MacroArp, 0.0, 12.0)] {
            envs.push(AutoEnv { target: t, start: pts.len() as u32, len: 2 });
            pts.extend(ramp(a, b));
        }
        let chord = [(0u32, 19_200u32, 60u8, None), (0, 19_200, 64, None)];
        let lane = StudioLane::build(1, chip::instrument::NONE, [ClipInput { lane: 0, start: 0, len: 19_200, inst: chip::instrument::NONE, notes: &chord }]).with_auto(envs, pts);
        let notes = [(0u32, 19_200u32, 69u8, None)];
        let mut console: [Vec<AutoEnv>; chip::driver::LANES] = Default::default();
        console[0] = vec![AutoEnv { target: AutoTarget::Chip(ParamId::Volume), start: 0, len: 2 }, AutoEnv { target: AutoTarget::MacroPitch, start: 2, len: 2 }];
        let mut cpts = ramp(15.0, 2.0);
        cpts.extend(ramp(-100.0, 100.0));
        let s = SongSnapshot::build([ClipInput { lane: 0, start: 0, len: 19_200, inst: chip::instrument::NONE, notes: &notes }], 1)
            .with_studio(vec![lane])
            .with_auto(console, cpts, ramp(0.0, -12.0));
        assert!(s.has_auto());
        tx.push(Command::Rack(rack)).ok().unwrap();
        tx.push(Command::Song(Box::new(s))).ok().unwrap();
        tx.push(Command::Play).ok().unwrap();
        let mut out = vec![0f32; 256 * 2];
        for _ in 0..400 {
            c.process(&mut out, 2, 0);
        }
        assert!(out.iter().any(|&v| v != 0.0));
        assert_eq!(ctl.sounding.load(Ordering::Relaxed), 2);
        assert!(shared.position().unwrap().ticks > 3840.0, "past the envelopes' ends");
        assert_eq!(c.mix.player.driver.effective(0, ParamId::Volume), 2, "the console lane's register follows its envelope");
    }

    #[test]
    fn song_waits_for_garbage_space() {
        let (mut c, mut tx, mut grx, shared) = core();
        for v in 0..6 {
            tx.push(Command::Song(Box::default())).ok().unwrap();
            let _ = v;
        }
        let mut out = vec![0f32; 256 * 2];
        c.process(&mut out, 2, 0);
        assert_eq!(shared.edits_applied.load(Ordering::Relaxed), 4, "garbage queue holds 4");
        while grx.pop().is_ok() {}
        c.process(&mut out, 2, 0);
        assert_eq!(shared.edits_applied.load(Ordering::Relaxed), 6);
    }

    /// Fills the command queue, as edits do while no device drains it.
    fn fill(e: &mut crate::Engine) {
        for _ in 0..1024 {
            assert!(e.send(Command::Bpm(150.0)));
        }
        assert_eq!(e.tx.slots(), 0, "the queue is full");
    }

    /// The device comes back: callbacks, with the UI's pump tick (which
    /// collects the garbage) between them.
    fn catch_up(e: &mut crate::Engine, c: &mut Core) {
        let mut out = vec![0f32; 512 * 2];
        for _ in 0..8 {
            c.process(&mut out, 2, 0);
            e.collect_garbage();
        }
    }

    /// B9: a command sent while the queue is full (no device, or a stalled
    /// one) still reaches the engine once the queue drains. The UI records
    /// each value as sent and never sends it again, so a lost one stays
    /// wrong: a mute that doesn't mute, an edit that isn't heard.
    #[test]
    fn a_command_the_full_queue_refuses_still_arrives() {
        use chip::driver::ParamId;
        let (mut e, mut c) = crate::Engine::detached();
        fill(&mut e);
        e.send(Command::Mute(0b101));
        e.send(Command::Param { lane: 0, id: ParamId::Duty, value: 3 });
        e.send(Command::Param { lane: 1, id: ParamId::Duty, value: 1 });
        e.send(Command::Bpm(90.0));
        e.send_song(SongSnapshot::default());
        e.send(Command::Play);
        assert!(e.audible_position().is_none(), "the engine hasn't caught up");
        catch_up(&mut e, &mut c);
        let p = &c.mix.player;
        // All at once, so a failure shows everything that was lost.
        let got = (
            p.driver.mute,
            p.driver.params.get(0, ParamId::Duty),
            p.driver.params.get(1, ParamId::Duty),
            p.bpm(),
            c.shared.edits_applied.load(Ordering::Relaxed),
            p.playing(),
        );
        assert_eq!(got, (0b101, 3, 1, 90.0, 1, true), "(mute, duty 1, duty 2, tempo, songs, playing)");
        assert_eq!(e.pending(), 0, "nothing left over");
    }

    /// B9: a refused command keeps its place: a later one never overtakes it.
    #[test]
    fn refused_commands_keep_their_order() {
        let (mut e, mut c) = crate::Engine::detached();
        fill(&mut e);
        e.send(Command::Seek(1920.0));
        e.send(Command::Play);
        e.send(Command::Stop);
        e.send(Command::Mute(1));
        // The queue has room again, but the UI hasn't ticked yet.
        c.process(&mut vec![0f32; 512 * 2], 2, 0);
        e.send(Command::Mute(2));
        catch_up(&mut e, &mut c);
        let p = &c.mix.player;
        assert_eq!((p.position(), p.playing(), p.driver.mute), (1920.0, false, 2), "(position, playing, mute)");
    }

    /// B9: an hour of edits with no device holds one of each command, not
    /// every snapshot; the newest song is the one heard.
    #[test]
    fn held_commands_stay_bounded() {
        let (mut e, mut c) = crate::Engine::detached();
        fill(&mut e);
        for i in 0..10_000u64 {
            e.send_song(SongSnapshot::build([], i));
            for lane in 0..2 {
                e.send(Command::Param { lane, id: chip::driver::ParamId::Duty, value: (i % 4) as i8 });
            }
            e.send(Command::Seek(i as f64));
        }
        assert_eq!(e.held.len(), 4, "a song, two duties, a seek");
        assert_eq!(e.pending(), 1024 + 4);
        catch_up(&mut e, &mut c);
        assert_eq!(c.shared.edits_applied.load(Ordering::Relaxed), 1);
        assert_eq!((c.song.version, c.mix.player.position()), (9_999, 9_999.0));
        assert_eq!(e.pending(), 0);
    }

    #[test]
    fn detects_injected_stall_as_late_callback() {
        let (mut c, mut tx, _grx, shared) = core();
        let mut out = vec![0f32; 512 * 2];
        // Simulate a real-time cadence: process, then sleep the period.
        for i in 0..12 {
            if i == 8 {
                tx.push(Command::TestStall(40_000)).ok().unwrap();
            }
            c.process(&mut out, 2, 0);
            std::thread::sleep(std::time::Duration::from_micros(10_000));
        }
        assert!(shared.xrun_late.load(Ordering::Relaxed) >= 1);
        assert!(shared.xrun_overrun.load(Ordering::Relaxed) >= 1);
    }

    /// T49: the console played by our 6502 engine inside `process` (under the
    /// allocation checker, like everything here): every frame tick the
    /// engine's, 2A03 and VRC6 lanes busy. Prints the cost per callback.
    #[test]
    fn the_6502_engine_plays_in_the_callback_without_allocating() {
        let run = |engine: bool| {
            let (mut c, mut tx, _grx, shared) = core();
            let notes: Vec<(u32, u32, u8, Option<u8>)> = (0..64).map(|i| (i * 240, 200, 48 + (i % 24) as u8, None)).collect();
            let clips: Vec<ClipInput> = [0, 1, 2, 3, 5, 6, 7].iter().map(|&lane| ClipInput { lane, start: 0, len: 64 * 240, inst: chip::instrument::NONE, notes: &notes }).collect();
            tx.push(Command::Vrc6(true)).ok().unwrap();
            tx.push(Command::Song(Box::new(SongSnapshot::build(clips, 1)))).ok().unwrap();
            tx.push(Command::Play).ok().unwrap();
            c.drain_commands();
            if engine {
                let con = crate::console::build(&c.mix.player, &c.song.view(), &crate::console::Plan { frames: 400, looping: false, stop_at: None, reserve: 0 }).expect("compiles");
                c.mix.player.console = Some(con);
            }
            let mut out = vec![0f32; 512 * 2];
            let t = Instant::now();
            for _ in 0..600 {
                c.process(&mut out, 2, 30_000_000);
            }
            let ns = t.elapsed().as_nanos() as f64 / 600.0;
            assert!(shared.note_ons[5].load(Ordering::Relaxed) > 0, "the VRC6 plays");
            (ns, c.mix.player.console.as_ref().map(|c| c.stats))
        };
        let (with, stats) = run(true);
        let (without, _) = run(false);
        let s = stats.unwrap();
        // 600 callbacks of 512 frames: 6.4 s, 384 frame ticks (400 compiled).
        assert_eq!(s.driver_frames, 0, "{s:?}");
        assert!(s.engine_frames >= 380, "{s:?}");
        println!(
            "engine: {:.1} us per callback (512 frames), driver: {:.1} us; 6502: {} cycles over {} ticks, peak {} a tick, latest write {} cycles after its tick",
            with / 1e3,
            without / 1e3,
            s.cycles,
            s.engine_frames,
            s.peak,
            s.max_offset
        );
    }
    /// The reference for live playback: a fresh player set up like the
    /// core's, `song` compiled from the top (T49's offline path), each
    /// frame's engine writes (register, value) and the engine's register
    /// state before each frame.
    #[allow(clippy::type_complexity)]
    fn offline_frames(tpl: &chip::player::Player, song: &SongSnapshot, frames: usize) -> (Vec<Vec<(u16, u8)>>, Vec<[Option<u8>; chip::engine6502::SOUND_REGS]>) {
        let mut p = Box::new(tpl.clone());
        p.console = Some(crate::console::build(tpl, &song.view(), &crate::console::Plan { frames, looping: false, stop_at: None, reserve: 0 }).expect("compiles"));
        let (mut writes, mut regs) = (Vec::new(), Vec::new());
        let mut buf = [0f32; 64];
        regs.push([None; chip::engine6502::SOUND_REGS]);
        while writes.len() < frames {
            let t = p.driver.ticks;
            p.render(&song.view(), &mut buf);
            if p.driver.ticks > t {
                let c = p.console.as_ref().unwrap();
                assert!(c.running(), "offline frame {}", writes.len());
                writes.push(c.frame_writes().collect());
                regs.push(c.regs());
            }
        }
        (writes, regs)
    }

    /// T49b: live playback plays the console through our 6502 engine on the
    /// compiled run's timeline (frame for frame the offline run's writes),
    /// loops back to the second pass after it, joins at a seek from the
    /// snapshot before it (the engine's registers and every later frame's
    /// writes as from the top), and takes a new console while playing: all
    /// inside `process`, under the allocation checker.
    #[test]
    fn live_playback_plays_the_engine_seeks_and_swaps_without_allocating() {
        let (mut c, mut tx, mut grx, shared) = core();
        let notes: Vec<(u32, u32, u8, Option<u8>)> = (0..64).map(|i| (i * 240, 200, 48 + (i % 24) as u8, None)).collect();
        let song = || {
            let clips: Vec<ClipInput> = [0, 1, 2, 3, 5, 6, 7].iter().map(|&lane| ClipInput { lane, start: 0, len: 64 * 240, inst: chip::instrument::NONE, notes: &notes }).collect();
            SongSnapshot::build(clips, 1)
        };
        // Four bars at 150 BPM: 385 frames a pass.
        let loop_end = 4.0 * 4.0 * 960.0;
        let mut tpl = chip::player::Player::new(48_000.0);
        tpl.set_vrc6(true);
        tpl.set_loop_end(loop_end);
        tpl.play();
        let live = crate::console::build_live(&tpl, &song().view(), 1, crate::console::MAX_FRAMES).expect("compiles");
        let (len, w) = (live.ticks.len(), live.loop_frame.expect("loops"));
        assert!(len > 700 && w > 300, "{len} {w}");
        let (want, want_regs) = offline_frames(&tpl, &song(), len);
        // Frame n of the live run plays compiled frame `at(n)`: the second
        // pass again after the last (the loop export's passes).
        let at = |n: usize| if n < len { n } else { w + (n - len) % (len - w) };
        for cmd in [Command::Vrc6(true), Command::LoopEnd(loop_end), Command::Song(Box::new(song())), Command::Console(live), Command::Play] {
            tx.push(cmd).ok().unwrap();
        }
        let mut out = vec![0f32; 512 * 2];
        // 512 frames at 48 kHz: at most one frame tick a callback.
        let mut frames = |c: &mut Core, n: usize, from: usize| -> usize {
            let mut k = from;
            for _ in 0..n {
                let t = c.player().driver.ticks;
                c.process(&mut out, 2, 30_000_000);
                if c.player().driver.ticks > t {
                    let con = c.player().console.as_ref().unwrap();
                    assert!(con.running(), "live frame {k} not the engine's: {:?}", con.stats);
                    let got: Vec<(u16, u8)> = con.frame_writes().collect();
                    assert_eq!(got, want[at(k)], "live frame {k} (compiled frame {})", at(k));
                    k += 1;
                }
            }
            k
        };
        // From the top, through the loop and back twice.
        // 512 frames are 0.64 frame ticks.
        let n = frames(&mut c, 2 * len * 8 / 5 + 40, 0);
        assert!(n > 2 * len - w + 10, "{n} frames");
        // Seeks while playing: the engine's registers before the frame, and
        // the frames after it, are the run's from the top.
        for pos in [100.0, 3_000.0, 7_777.0, 12_000.0, loop_end - 50.0] {
            tx.push(Command::Seek(pos)).ok().unwrap();
            {
                // The seek's join runs where `process` runs it: no allocation.
                let _g = NoAllocGuard::new();
                c.drain_commands();
            }
            let k = c.live_next.expect("joined");
            assert!(k < w && (k == 0 || c.live.as_ref().unwrap().ticks[k - 1].pos < pos) && c.live.as_ref().unwrap().ticks[k].pos >= pos);
            assert_eq!(c.player().console.as_ref().unwrap().regs(), want_regs[k], "registers before frame {k}");
            frames(&mut c, 60, k);
        }
        // A new console for the same song and timeline carries on at the
        // frame the old one was at; the old one comes back as garbage.
        let next = c.player().console.as_ref().unwrap().next_frame().unwrap();
        let joins = shared.console_joins.load(Ordering::Relaxed);
        let live2 = crate::console::build_live(&tpl, &song().view(), 1, crate::console::MAX_FRAMES).unwrap();
        tx.push(Command::Console(live2)).ok().unwrap();
        {
            let _g = NoAllocGuard::new();
            c.drain_commands();
        }
        assert_eq!(c.live_next, Some(next));
        assert_eq!(shared.console_joins.load(Ordering::Relaxed), joins + 1);
        frames(&mut c, 60, next);
        let mut consoles = 0;
        while let Ok(g) = grx.pop() {
            consoles += matches!(g, Garbage::Console(_)) as usize;
        }
        assert_eq!(consoles, 1);
        // A tempo change leaves the timeline (the driver's writes play, on
        // the player's clock); a stop and a play from there joins again.
        tx.push(Command::Bpm(120.0)).ok().unwrap();
        c.drain_commands();
        assert_eq!(c.live_next, None);
        let s = c.player().console.as_ref().unwrap().stats;
        assert_eq!(s.differed, 0, "{s:?}");
    }
    /// T49b: what live playback through the engine adds to a 512-frame
    /// callback (as T49a measured it: the same song, with and without the
    /// console), and the worst seek: a join 31 frames past a snapshot.
    #[test]
    fn the_live_console_cost_per_callback() {
        let notes: Vec<(u32, u32, u8, Option<u8>)> = (0..64).map(|i| (i * 240, 200, 48 + (i % 24) as u8, None)).collect();
        let song = || {
            let clips: Vec<ClipInput> = [0, 1, 2, 3, 5, 6, 7].iter().map(|&lane| ClipInput { lane, start: 0, len: 64 * 240, inst: chip::instrument::NONE, notes: &notes }).collect();
            SongSnapshot::build(clips, 1)
        };
        let mut tpl = chip::player::Player::new(48_000.0);
        tpl.set_vrc6(true);
        tpl.play();
        let run = |live: bool| {
            let (mut c, mut tx, _grx, _shared) = core();
            tx.push(Command::Vrc6(true)).ok().unwrap();
            tx.push(Command::Song(Box::new(song()))).ok().unwrap();
            if live {
                tx.push(Command::Console(crate::console::build_live(&tpl, &song().view(), 1, crate::console::MAX_FRAMES).unwrap())).ok().unwrap();
            }
            tx.push(Command::Play).ok().unwrap();
            let mut out = vec![0f32; 512 * 2];
            c.process(&mut out, 2, 30_000_000);
            let t = Instant::now();
            for _ in 0..600 {
                c.process(&mut out, 2, 30_000_000);
            }
            let ns = t.elapsed().as_nanos() as f64 / 600.0;
            // The worst seek: 31 frames past a snapshot, timed on its own.
            let mut join = 0f64;
            if live {
                let k = 31 * crate::console::SNAP_EVERY + 31;
                let pos = c.live.as_ref().unwrap().ticks[k].pos;
                let t = Instant::now();
                for _ in 0..20 {
                    tx.push(Command::Seek(pos)).ok().unwrap();
                    let _g = NoAllocGuard::new();
                    c.drain_commands();
                }
                join = t.elapsed().as_nanos() as f64 / 20.0;
                assert_eq!(c.live_next, Some(k));
                let s = c.player().console.as_ref().unwrap().stats;
                assert_eq!((s.driver_frames, s.differed), (0, 0), "{s:?}");
            }
            (ns, join)
        };
        // Interleaved rounds, the median of each.
        let (mut with, mut without, mut joins) = (Vec::new(), Vec::new(), Vec::new());
        for _ in 0..5 {
            let (w, j) = run(true);
            with.push(w);
            joins.push(j);
            without.push(run(false).0);
        }
        let med = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        println!(
            "live console: {:.1} us per callback (512 frames), driver only: {:.1} us; worst seek (31 PLAYs from a snapshot): {:.1} us",
            med(&mut with) / 1e3,
            med(&mut without) / 1e3,
            med(&mut joins) / 1e3
        );
    }
}


