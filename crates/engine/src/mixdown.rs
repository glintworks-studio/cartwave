//! Everything meets at the Main track (BATCH4A_PROMPT.md §5.6, §7): the
//! console (locked tracks through the full chip emulator and its non-linear
//! mixer), the studio bus (every studio track's voices), and the master gain.
//!
//! The same `Mixdown` runs in the engine (`core.rs`), in offline renders and
//! in every export, so what you hear is what you export.
//!
//! **Bit-identity.** With no studio tracks and the master at 0 dB, `render`
//! is `Player::render` exactly: no hook, no studio bus, no multiply. So every
//! project from before the model change renders as it did (the golden render
//! and the migration hashes).
//!
//! **Stereo (Batch 4b §4).** Studio tracks pan (`studio::pan_gains`); the
//! console and locked tracks stay centred, as the hardware is mono. The bus
//! keeps three step buffers (centre, left only, right only): until a studio
//! track is panned off centre only the centre has steps and the render is the
//! mono one, bit for bit. `render_stereo` reports whether the sides are in use.
//!
//! **Gain staging (Batch 4b §5, RUNLOG B4B-D*).** A studio voice plays at the
//! console's level (one note: +0.000 dB). Unison voices are trimmed by
//! `1/√n` (`studio::unison_trim`). The studio bus then has a safety limiter:
//! a linked peak limiter at −1 dBFS with an instant attack and a 150 ms
//! release, so chords, unison and many tracks can't drive the output past
//! full scale. It does nothing (gain exactly 1.0, no multiply) while the bus
//! stays under its ceiling, which a single note always does.
//!
//! **Audio effects (batch 4; docs/specs/device-chain.md §4).** A studio track
//! with effects renders into its own buffers (`studio::TrackFx`), runs its
//! chain, takes its fader and pan, and is added to the bus before the safety
//! limiter, in rack order. Main's effects (`set_main_fx`) run on the whole
//! mix, then the master gain, then a last safety limiter (the same −1 dBFS
//! peak limiter, on the whole output), with nothing after it, so Main's
//! devices can't take playback or an export past full scale (owner,
//! d-2026-12-10-29). The export's authentic option bypasses Main's effects
//! (`set_main_fx_bypass`, which the stems use too: they are pre-Main). The
//! NES side's export (XP3, d-2026-12-10-39 4) bypasses the whole of Main
//! (`set_main_bypass`): its devices, its gain and the gain's envelope, so
//! the authentic WAV is the console's mix, bit for bit, whatever Main has. The
//! last limiter runs while a device is on anywhere, on Main or on a track
//! (DC14: an export with effects never passes full scale); with none on, it
//! doesn't. With no effects anywhere nothing of this runs: every path above
//! is unchanged, bit for bit.
//!
//! **Tempo (DC14).** Every chain is given the song's tempo at each frame
//! tick (`Chain::tempo`), and takes it at the first control block from that
//! tick's sample on, so the tracks and Main read the same tempo at the same
//! sample whatever the host's buffer size: the editor and the export are the
//! same under a tempo map too.

use crate::fx::Chain;
use crate::song::SongSnapshot;
use chip::auto::{AutoEnv, AutoPoint};
use crate::studio::{Rack, Steps, TrackFx};
use chip::blep::{Blep, MAX_FRAMES};
use chip::dmc::ROM_SIZE;
use chip::driver::Song;
use chip::filter::{FilterMode, OutputFilter};
use chip::player::{Player, TickHook};
use chip::samples::{SampleRef, USER_SLOTS};
use chip::tables::CPU_HZ_NTSC;

/// The safety limiter's ceiling: −1 dBFS.
pub const LIMIT_CEIL: f32 = 0.891_250_9;
/// Its release time constant (seconds).
const LIMIT_RELEASE_S: f64 = 0.150;
/// A gain within this of unity snaps to exactly 1.0, so an idle limiter
/// multiplies by nothing.
const LIMIT_SNAP: f64 = 0.999_99;

/// Tracks whose effects were taken off can drain at once (their buffers
/// still hold the voices' last steps and their filters' tails).
const DRAINS: usize = 4;
/// How long a track's buffers drain after its effects are taken off: past
/// the step kernel and the slowest output filter's tail (37 Hz: about
/// −100 dB after 50 ms).
const DRAIN_S: f64 = 0.05;

/// The studio tracks' shared step buffers (centre, left only, right only),
/// their output filters and the safety limiter.
#[derive(Clone)]
pub struct Bus {
    steps: Steps,
    filter: OutputFilter,
    filter_l: OutputFilter,
    filter_r: OutputFilter,
    scratch: Box<[f32; MAX_FRAMES]>,
    /// The sides of the last chunk (left only, right only), after the limiter.
    side_l: Box<[f32; MAX_FRAMES]>,
    side_r: Box<[f32; MAX_FRAMES]>,
    /// The limiter's gain now (exactly 1.0 when it isn't working) and its
    /// per-sample release step, in f64: near unity an f32 can't take the
    /// release's last small steps (they round away and the gain stalled at
    /// 0.99979 at 48 kHz, never snapping back; review G6).
    limit: f64,
    release: f64,
    /// The bus follows the console's buffer timing (set on first use).
    synced: bool,
    /// Batch 4: the tracks with effects, summed for the chunk (left,
    /// right), and whether they have made the output stereo (latched, as a
    /// panned track does: from the first chunk whose two sides differ).
    fx_l: Box<[f32; MAX_FRAMES]>,
    fx_r: Box<[f32; MAX_FRAMES]>,
    fx_side: bool,
}

impl Bus {
    fn new(sample_rate: f64, mode: FilterMode) -> Self {
        Self {
            steps: Steps::new(CPU_HZ_NTSC, sample_rate),
            filter: OutputFilter::new(mode, sample_rate),
            filter_l: OutputFilter::new(mode, sample_rate),
            filter_r: OutputFilter::new(mode, sample_rate),
            scratch: Box::new([0.0; MAX_FRAMES]),
            side_l: Box::new([0.0; MAX_FRAMES]),
            side_r: Box::new([0.0; MAX_FRAMES]),
            limit: 1.0,
            release: 1.0 - chip::math::exp(-1.0 / (LIMIT_RELEASE_S * sample_rate)),
            synced: false,
            fx_l: Box::new([0.0; MAX_FRAMES]),
            fx_r: Box::new([0.0; MAX_FRAMES]),
            fx_side: false,
        }
    }

    /// Whether the bus is stereo: a track panned off centre, or a track's
    /// effects with two different sides.
    fn stereo(&self) -> bool {
        self.steps.side || self.fx_side
    }

    /// The limiter's gain for a sample whose louder channel is `peak`: drops
    /// at once to keep it at the ceiling, recovers over the release; snaps
    /// back to exactly 1.0 (d-2026-12-10-30 b). The state is f64, so the
    /// release reaches the snap at every rate; the gain applied is f32.
    fn limiter(limit: &mut f64, release: f64, peak: f32) -> f32 {
        let want = if peak > LIMIT_CEIL { LIMIT_CEIL / peak } else { 1.0 };
        let w = want as f64;
        let g = if w < *limit { w } else { *limit + (1.0 - *limit) * release };
        *limit = if g > LIMIT_SNAP { 1.0 } else { g };
        (*limit as f32).min(want)
    }
}

/// Batch 5: the Main gain's automation, evaluated at each frame tick and
/// applied from the output sample that tick falls on (its absolute index,
/// `cycle × rate / CPU clock`), ramping over a fixed number of samples: the
/// same render with any buffer size.
#[derive(Clone)]
struct MainAuto {
    /// Pending (sample index, linear gain) events, oldest first.
    ev: [(u64, f32); 32],
    n: usize,
    sample_rate: f64,
    /// The ramp now: from, to, its first sample.
    from: f32,
    to: f32,
    start: u64,
    /// Envelopes were playing at the last block.
    active: bool,
    /// Nothing has been rendered since `start_master`: the first event is
    /// the starting gain, not a ramp's end.
    jump: bool,
}

impl MainAuto {
    fn new(sample_rate: f64) -> Self {
        Self { ev: [(0, 0.0); 32], n: 0, sample_rate, from: 1.0, to: 1.0, start: 0, active: false, jump: false }
    }

    /// The ramp length: a quarter of a frame (about 4 ms).
    fn ramp(&self) -> u64 {
        (self.sample_rate / 240.0) as u64
    }

    fn push(&mut self, cycle: u64, g: f32) {
        let s = (cycle as f64 * self.sample_rate / CPU_HZ_NTSC) as u64;
        if self.n < self.ev.len() {
            self.ev[self.n] = (s, g);
            self.n += 1;
        }
    }

    fn at(&self, s: u64) -> f32 {
        let r = self.ramp().max(1);
        if s >= self.start + r {
            self.to
        } else {
            let f = (s - self.start + 1) as f32 / r as f32;
            self.from + (self.to - self.from) * f
        }
    }

    fn tick(&mut self, pts: &[AutoPoint], cycle: u64, pos: f64) {
        if let Some(db) = chip::auto::eval(pts, pos) {
            self.push(cycle, chip::auto::db_to_gain(db));
        }
    }
}

/// The hook for a song with Main automation or effects and no studio
/// track: it only records the Main gain and hands Main's effects their
/// envelopes and the tempo at each frame tick.
struct MainHook<'a> {
    main: &'a mut MainAuto,
    pts: &'a [AutoPoint],
    main_fx: Option<&'a mut Chain>,
    snap: &'a SongSnapshot,
    tempo: TickTempo<'a>,
}

/// The song's tempo at a frame tick, in ticks per output sample (DC14): the
/// tempo map's at the tick's position, else the project's tempo (`base`,
/// read when the render call starts: it can't change inside one).
#[derive(Clone, Copy)]
struct TickTempo<'a> {
    song: &'a Song<'a>,
    base: f64,
    rate: f64,
}

impl TickTempo<'_> {
    fn at(&self, pos: f64) -> f64 {
        let map = &self.song.tempo;
        if map.id != 0 && !map.cells.is_empty() {
            map.tpc_at(pos) * CPU_HZ_NTSC / self.rate
        } else {
            self.base
        }
    }
}

/// Main's effect envelopes at the frame tick at `cycle`.
fn main_fx_tick(chain: Option<&mut Chain>, envs: &[AutoEnv], points: &[AutoPoint], cycle: u64, pos: f64) {
    let Some(c) = chain else { return };
    if envs.is_empty() {
        return;
    }
    c.begin_tick();
    for e in envs {
        if let Some(v) = chip::auto::eval(e.points(points), pos) {
            c.auto(cycle, e.target, v);
        }
    }
    c.end_tick(cycle);
}

impl TickHook for MainHook<'_> {
    fn tick(&mut self, _: &[u8; ROM_SIZE], cycle: u64, _: Option<f64>, pos: f64, _: Option<f64>, _: bool) {
        if !self.pts.is_empty() {
            self.main.tick(self.pts, cycle, pos);
        }
        if let Some(c) = self.main_fx.as_deref_mut() {
            c.tempo(cycle, self.tempo.at(pos));
        }
        main_fx_tick(self.main_fx.as_deref_mut(), &self.snap.main_fx_auto, &self.snap.main_fx_points, cycle, pos);
    }
    fn chunk(&mut self, _: &[u8; ROM_SIZE], _: u64, _: &mut [f32]) {}
}

#[derive(Clone)]
pub struct Mixdown {
    pub player: Player,
    pub rack: Rack,
    bus: Bus,
    /// The master gain (linear): the target and where the ramp is.
    master: f32,
    master_now: f32,
    /// The imported DPCM samples' places (for voices added later).
    user: [SampleRef; USER_SLOTS],
    /// The studio bus limiter's smallest gain since the last
    /// `take_limiter` (1.0: it didn't work).
    limiter_min: f32,
    /// Output samples rendered so far (the Main automation's clock).
    samples: u64,
    main_auto: MainAuto,
    /// Batch 4: Main's audio effects, bypassed by the export's authentic
    /// option; whether they have made the output stereo (latched); the
    /// right channel for a mono render; tracks whose effects were taken off,
    /// draining.
    main_fx: Option<Box<Chain>>,
    main_fx_bypass: bool,
    /// XP3: the whole of Main bypassed (devices, gain, gain envelope, the
    /// last limiter): the NES side's export.
    main_bypass: bool,
    main_side: bool,
    main_r: Box<[f32; MAX_FRAMES]>,
    /// The last safety limiter's gain (after Main's effects and the master
    /// gain; exactly 1.0 while it isn't working), f64 as the bus's.
    out_limit: f64,
    drain: [Option<Box<TrackFx>>; DRAINS],
    /// Effects for tracks that aren't in the rack yet, one per track, linked
    /// through the boxes themselves (`TrackFx::waiting_next`): attached when
    /// a rack with the track arrives. However many tracks' effects arrive
    /// before their rack (the held queue can put a rack behind them), none
    /// is handed back unattached (review F5).
    parked: Option<Box<TrackFx>>,
}

/// Takes track `id`'s effects out of the waiting list (no allocation).
fn unlink(list: &mut Option<Box<TrackFx>>, id: u32) -> Option<Box<TrackFx>> {
    let mut cur = list;
    while cur.as_ref().is_some_and(|f| f.waiting_for != id) {
        cur = &mut cur.as_mut()?.waiting_next;
    }
    let mut fx = cur.take()?;
    *cur = fx.waiting_next.take();
    Some(fx)
}

struct Hook<'a> {
    rack: &'a mut Rack,
    bus: &'a mut Bus,
    song: &'a Song<'a>,
    snap: &'a SongSnapshot,
    /// The limiter's smallest gain this chunk (for the meters and tests).
    min_gain: f32,
    main: &'a mut MainAuto,
    main_fx: Option<&'a mut Chain>,
    drain: &'a mut [Option<Box<TrackFx>>; DRAINS],
    /// The absolute index of the next chunk's first sample, and the tempo
    /// (for chains not given one yet).
    start: u64,
    ticks_per_sample: f64,
    tempo: TickTempo<'a>,
}

impl TickHook for Hook<'_> {
    fn tick(&mut self, rom: &[u8; ROM_SIZE], cycle: u64, prev: Option<f64>, pos: f64, wrapped: Option<f64>, playing: bool) {
        if !self.snap.main_auto.is_empty() {
            self.main.tick(&self.snap.main_auto, cycle, pos);
        }
        // DC14: every chain gets the tempo at this tick (only changes queue).
        let tps = self.tempo.at(pos);
        if let Some(c) = self.main_fx.as_deref_mut() {
            c.tempo(cycle, tps);
        }
        for t in self.rack.tracks.iter_mut() {
            if let Some(f) = t.fx.as_deref_mut() {
                f.chain.tempo(cycle, tps);
            }
        }
        for d in self.drain.iter_mut().flatten() {
            d.chain.tempo(cycle, tps);
        }
        main_fx_tick(self.main_fx.as_deref_mut(), &self.snap.main_fx_auto, &self.snap.main_fx_points, cycle, pos);
        self.rack.tick(self.song, &self.snap.studio, cycle, prev, pos, wrapped, playing, rom, &mut self.bus.steps);
    }

    fn chunk(&mut self, rom: &[u8; ROM_SIZE], end: u64, out: &mut [f32]) {
        let bus = &mut *self.bus;
        self.rack.chunk(end, rom, &mut bus.steps);
        let n = out.len();
        // Batch 4: the tracks with effects (and those draining), summed.
        let (fl, fr) = (&mut bus.fx_l[..n], &mut bus.fx_r[..n]);
        let mut fx = self.rack.mix_fx(n, end, self.start, self.ticks_per_sample, fl, fr);
        for d in self.drain.iter_mut().flatten() {
            if d.drain_left > 0 {
                d.render(n, end, self.start, self.ticks_per_sample, false);
                d.sum_into(n, fl, fr, fx);
                fx = true;
                d.drain_left = d.drain_left.saturating_sub(n);
            }
        }
        self.start += n as u64;
        if fx && !(bus.steps.side || bus.fx_side) && fl.iter().zip(fr.iter()).any(|(a, b)| a.to_bits() != b.to_bits()) {
            // The effects' sides differ: stereo from now on. The side
            // buffers were never read: they start on the centre's grid.
            let c: &Blep = &bus.steps.c;
            bus.steps.l.sync_timing(c);
            bus.steps.r.sync_timing(c);
            bus.fx_side = true;
        }
        let buf = &mut bus.scratch[..n];
        bus.steps.c.read(buf, end);
        if !(bus.steps.side || bus.fx_side) {
            // Mono (no track panned yet): the centre only, as before.
            if fx {
                // The tracks with effects are mono too: into the centre,
                // before the limiter. Added as the stereo formula adds them
                // (centre × gain, then effects × gain), so the chunk where
                // the effects first go stereo, whose start depends on the
                // host's buffer, mixes the same at any gain (review G7).
                for ((o, v), f) in out.iter_mut().zip(buf.iter()).zip(fl.iter()) {
                    let c = bus.filter.process(*v);
                    let peak = (c + *f).abs();
                    let g = if peak > LIMIT_CEIL || bus.limit != 1.0 { Bus::limiter(&mut bus.limit, bus.release, peak) } else { 1.0 };
                    self.min_gain = self.min_gain.min(g);
                    *o += c * g;
                    *o += *f * g;
                }
                return;
            }
            for (o, v) in out.iter_mut().zip(buf.iter()) {
                let c = bus.filter.process(*v);
                let g = if c.abs() > LIMIT_CEIL || bus.limit != 1.0 { Bus::limiter(&mut bus.limit, bus.release, c.abs()) } else { 1.0 };
                self.min_gain = self.min_gain.min(g);
                *o += if g == 1.0 { c } else { c * g };
            }
            return;
        }
        let (sl, sr) = (&mut bus.side_l[..n], &mut bus.side_r[..n]);
        bus.steps.l.read(sl, end);
        bus.steps.r.read(sr, end);
        for i in 0..n {
            let c = bus.filter.process(buf[i]);
            let (mut l, mut r) = (bus.filter_l.process(sl[i]), bus.filter_r.process(sr[i]));
            if fx {
                // A track with effects adds to the sides: left = centre +
                // left side, right = centre + right side.
                l += fl[i];
                r += fr[i];
            }
            let peak = (c + l).abs().max((c + r).abs());
            let g = if peak > LIMIT_CEIL || bus.limit != 1.0 { Bus::limiter(&mut bus.limit, bus.release, peak) } else { 1.0 };
            self.min_gain = self.min_gain.min(g);
            out[i] += c * g;
            sl[i] = l * g;
            sr[i] = r * g;
        }
    }
}

impl Mixdown {
    pub fn new(sample_rate: f64) -> Self {
        Self {
            player: Player::new(sample_rate),
            rack: Rack::default(),
            bus: Bus::new(sample_rate, FilterMode::default()),
            master: 1.0,
            master_now: 1.0,
            user: [SampleRef::default(); USER_SLOTS],
            limiter_min: 1.0,
            samples: 0,
            main_auto: MainAuto::new(sample_rate),
            main_fx: None,
            main_fx_bypass: false,
            main_bypass: false,
            main_side: false,
            main_r: Box::new([0.0; MAX_FRAMES]),
            out_limit: 1.0,
            drain: Default::default(),
            parked: None,
        }
    }

    /// Attaches a track's audio effects (`None` takes them off); returns
    /// what the UI thread frees: the effects the track had. Audio thread, no
    /// allocation.
    ///
    /// For a track that isn't in the rack yet, the effects wait (any number
    /// of tracks', one chain per track) and are attached by the rack that
    /// brings the track (`adopt_rack`); newer effects for it replace the
    /// waiting ones, `None` withdraws them.
    ///
    /// The first effects on a track move its sounding voices into the
    /// effects' buffers without a click (the same steps leave the bus and
    /// enter the track's buffers at the same cycle). A new chain on a track
    /// that has one keeps the buffers, and each device still there (same id
    /// and kind) keeps its tail. Taking the effects off moves the voices back
    /// and drains the track's buffers for 50 ms (`take_drained` hands them
    /// back); an empty chain instead keeps the track where it is, which is
    /// the smoother choice while a song plays.
    pub fn set_track_fx(&mut self, id: u32, fx: Option<Box<TrackFx>>) -> Option<Box<TrackFx>> {
        let rate = self.player.synth.sample_rate();
        let mode = self.bus.filter.mode;
        let Some(t) = self.rack.track_mut(id) else { return self.park(id, fx) };
        match fx {
            Some(mut new) => {
                if new.chain.sample_rate() != rate {
                    new.set_sample_rate(rate);
                }
                t.attach_fx(new, &mut self.bus.steps, self.player.synth.blep(), mode)
            }
            None => {
                let mut old = t.detach_fx(&mut self.bus.steps)?;
                match self.drain.iter_mut().find(|d| d.is_none()) {
                    Some(slot) => {
                        old.drain_left = (rate * DRAIN_S) as usize;
                        *slot = Some(old);
                        None
                    }
                    None => Some(old),
                }
            }
        }
    }

    /// Effects for track `id`, which isn't in the rack: they wait for it.
    /// Returns what to free: the ones that waited for it before. No
    /// allocation: the list is linked through the boxes.
    fn park(&mut self, id: u32, fx: Option<Box<TrackFx>>) -> Option<Box<TrackFx>> {
        let old = unlink(&mut self.parked, id);
        if let Some(mut fx) = fx {
            fx.waiting_for = id;
            fx.waiting_next = self.parked.take();
            self.parked = Some(fx);
        }
        old
    }

    /// A track's effects that have finished draining, for the UI thread to
    /// free (call until `None`).
    pub fn take_drained(&mut self) -> Option<Box<TrackFx>> {
        self.drain.iter_mut().find(|d| d.as_ref().is_some_and(|f| f.drain_left == 0)).and_then(Option::take)
    }

    /// Main's audio effects (`None`: none); returns the old chain for the UI
    /// thread to free. Devices still there keep their tails. Audio thread,
    /// no allocation.
    pub fn set_main_fx(&mut self, chain: Option<Box<Chain>>) -> Option<Box<Chain>> {
        match chain {
            Some(mut new) => {
                let rate = self.player.synth.sample_rate();
                if new.sample_rate() != rate {
                    new.set_sample_rate(rate);
                }
                if let Some(old) = self.main_fx.as_deref_mut() {
                    new.adopt(old);
                }
                self.main_fx.replace(new)
            }
            None => self.main_fx.take(),
        }
    }

    /// Whether a device is on in any chain, Main's or a track's.
    pub fn fx_sounding(&self) -> bool {
        self.main_fx.as_deref().is_some_and(Chain::sounding) || self.rack.tracks.iter().any(|t| t.fx.as_deref().is_some_and(|f| f.chain.sounding()))
    }

    /// Whether it has a chain anywhere, a track's or Main's (not bypassed).
    /// An offline mixdown gets one only where a device may play
    /// (`engine_map::attach`), so this is "the export has effects".
    pub fn has_fx(&self) -> bool {
        (self.main_fx.is_some() && !self.main_fx_off()) || self.rack.tracks.iter().any(|t| t.fx.is_some())
    }

    /// How long the effects ring after the music stops (frames; UI thread,
    /// offline: `Chain::tail` clones each chain, at `ticks_per_sample`): the
    /// longest track chain's tail plus Main's (a track's tail goes on through
    /// Main), at most `max`. 0 with no chain.
    pub fn fx_tail(&self, max: usize, floor: f32, quiet: usize, ticks_per_sample: f64) -> usize {
        let tail = |c: &Chain| c.tail(max, floor, quiet, ticks_per_sample);
        let tracks = self.rack.tracks.iter().filter_map(|t| t.fx.as_deref()).map(|f| tail(&f.chain)).max().unwrap_or(0);
        let main = match self.main_fx.as_deref() {
            Some(c) if !self.main_fx_off() => tail(c),
            _ => 0,
        };
        (tracks + main).min(max)
    }

    /// Main's effects, if any.
    pub fn main_fx(&self) -> Option<&Chain> {
        self.main_fx.as_deref()
    }

    /// The export's authentic option (spec §7): Main's effects are skipped
    /// (default off).
    pub fn set_main_fx_bypass(&mut self, on: bool) {
        self.main_fx_bypass = on;
    }

    /// XP3, the NES side's export (d-2026-12-10-39 4): the whole of Main is
    /// bypassed, its effects and their envelopes, its gain (the fader and
    /// the gain's envelope) and the last safety limiter, so the output is
    /// the console's mix exactly (default off).
    pub fn set_main_bypass(&mut self, on: bool) {
        self.main_bypass = on;
    }

    /// Whether Main's effects are left out (the authentic option or the
    /// whole of Main bypassed).
    fn main_fx_off(&self) -> bool {
        self.main_fx_bypass || self.main_bypass
    }

    /// Runs Main's effects on `l` and `r` (both channels; `r` a copy of `l`
    /// while the mix is mono). Returns whether the output is stereo now.
    fn main_effects(&mut self, l: &mut [f32], r: &mut [f32], stereo: bool) -> bool {
        let start = self.samples;
        let tps = self.player.ticks_per_sample();
        let off = self.main_fx_off();
        let Some(chain) = self.main_fx.as_deref_mut().filter(|_| !off) else { return stereo };
        chain.process(l, r, start, tps);
        if !stereo && !self.main_side && l.iter().zip(r.iter()).any(|(a, b)| a.to_bits() != b.to_bits()) {
            self.main_side = true;
        }
        stereo || self.main_side
    }

    /// The studio bus limiter's smallest gain since the last call (1.0 = it
    /// didn't work), and resets it.
    pub fn take_limiter(&mut self) -> f32 {
        std::mem::replace(&mut self.limiter_min, 1.0)
    }

    /// Whether a studio track has been panned off centre (the output is
    /// stereo from then on).
    pub fn stereo(&self) -> bool {
        self.bus.stereo() || self.main_side
    }

    /// The master gain (linear, the Main track's fader): applied after the
    /// full mix, ramped over the next block.
    pub fn set_master(&mut self, g: f32) {
        self.master = g.max(0.0);
    }

    /// The master gain a render starts at (offline renders, before their
    /// first block): there from the first sample, not ramped to. A Main
    /// envelope's first value likewise.
    pub fn start_master(&mut self, g: f32) {
        self.set_master(g);
        self.master_now = self.master;
        self.main_auto.jump = true;
    }

    pub fn master(&self) -> f32 {
        self.master
    }

    pub fn set_filter(&mut self, mode: FilterMode) {
        self.player.synth.set_filter(mode);
        if mode != self.bus.filter.mode {
            let sr = self.player.synth.sample_rate();
            self.bus.filter = OutputFilter::new(mode, sr);
            self.bus.filter_l = OutputFilter::new(mode, sr);
            self.bus.filter_r = OutputFilter::new(mode, sr);
        }
        for t in self.rack.tracks.iter_mut() {
            if let Some(f) = t.fx.as_deref_mut() {
                f.set_filter(mode);
            }
        }
    }

    /// A new output rate (no stream running): the console and the bus.
    /// The effects only recompute (their buffers were sized for
    /// `fx::MAX_RATE`); tracks still draining stop.
    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.player.synth.set_sample_rate(sample_rate);
        self.main_auto = MainAuto::new(sample_rate);
        self.samples = (self.player.synth.cycle as f64 * sample_rate / CPU_HZ_NTSC) as u64;
        let mode = self.bus.filter.mode;
        let fx_side = self.bus.fx_side;
        self.bus = Bus::new(sample_rate, mode);
        self.bus.fx_side = fx_side;
        if let Some(c) = self.main_fx.as_deref_mut() {
            c.set_sample_rate(sample_rate);
        }
        for t in self.rack.tracks.iter_mut() {
            if let Some(f) = t.fx.as_deref_mut() {
                f.set_sample_rate(sample_rate);
            }
        }
        for d in self.drain.iter_mut().flatten() {
            d.drain_left = 0;
        }
    }

    /// Takes a new rack (from the UI), keeping the sounding voices; returns
    /// the old one for the UI thread to free.
    pub fn adopt_rack(&mut self, mut new: Box<Rack>) -> Box<Rack> {
        new.adopt(&mut self.rack, self.player.synth.cycle, &self.user);
        std::mem::swap(&mut self.rack, &mut *new);
        // Effects that waited for a track this rack brings; the others keep
        // waiting.
        let mut rest = self.parked.take();
        while let Some(mut fx) = rest {
            rest = fx.waiting_next.take();
            let id = fx.waiting_for;
            if self.rack.track_mut(id).is_none() {
                fx.waiting_next = self.parked.take();
                self.parked = Some(fx);
                continue;
            }
            if let Some(old) = self.set_track_fx(id, Some(fx)) {
                // Not with a rack the UI builds (its tracks never bring
                // effects): handed back with the drained ones, or, with no
                // room, kept from being freed on this thread.
                debug_assert!(false, "a new rack's track {id} brought effects");
                match self.drain.iter_mut().find(|d| d.is_none()) {
                    Some(slot) => *slot = Some(old),
                    None => std::mem::forget(old),
                }
            }
        }
        new
    }

    /// Installs imported DPCM samples (already copied into the ROM) for the
    /// console and every voice.
    pub fn set_user_samples(&mut self, refs: [SampleRef; USER_SLOTS]) {
        self.player.driver.set_user_samples(refs);
        self.rack.set_user_samples(&refs);
        self.user = refs;
    }

    /// Renders mono samples: console + studio bus, times the master gain.
    /// (A panned track's side share isn't in it: use `render_stereo` once a
    /// project can be stereo.)
    pub fn render(&mut self, snap: &SongSnapshot, out: &mut [f32]) {
        self.render_parts(snap, out, None);
        let off = self.main_fx_off();
        if let Some(chain) = self.main_fx.as_deref_mut().filter(|_| !off) {
            // Main's effects run in stereo; a mono render takes the middle
            // (exactly the left while both sides are equal).
            let (base, tps) = (self.samples, self.player.ticks_per_sample());
            let mut at = 0;
            while at < out.len() {
                let n = (out.len() - at).min(MAX_FRAMES);
                let (l, r) = (&mut out[at..at + n], &mut self.main_r[..n]);
                r.copy_from_slice(l);
                chain.process(l, r, base + at as u64, tps);
                for (a, b) in l.iter_mut().zip(r.iter()) {
                    *a = 0.5 * (*a + *b);
                }
                at += n;
            }
        }
        self.apply_master(snap, out, None);
        self.last_limiter(out, None);
    }

    /// Renders both channels: `l` and `r` get the console and the studio
    /// bus, a panned track's sides, times the master gain. Returns whether
    /// the output is stereo (a studio track has been panned): if not, `r` is
    /// a copy of `l`, which is exactly `render`'s output.
    pub fn render_stereo(&mut self, snap: &SongSnapshot, l: &mut [f32], r: &mut [f32]) -> bool {
        debug_assert_eq!(l.len(), r.len());
        self.render_parts(snap, l, Some(r));
        let mut stereo = self.bus.stereo();
        if self.main_fx.is_some() {
            stereo = self.main_effects(l, r, stereo);
        }
        if stereo {
            self.apply_master(snap, l, Some(r));
            self.last_limiter(l, Some(r));
        } else {
            self.apply_master(snap, l, None);
            self.last_limiter(l, None);
            r.copy_from_slice(l);
        }
        stereo
    }

    /// The last stage: the safety limiter on the whole output, after Main's
    /// effects and the master gain (d-2026-12-10-29). It runs while a device
    /// plays anywhere, on Main or a track (and until it has recovered after
    /// they stop), never for the stems (`set_main_fx_bypass`) or the NES side
    /// (`set_main_bypass`), so a song with
    /// no device on is unchanged, bit for bit. Linked on both sides.
    fn last_limiter(&mut self, l: &mut [f32], mut r: Option<&mut [f32]>) {
        // DC14: while a device is on anywhere (Main, or a track: the console
        // plus the studio bus could pass full scale), not for the stems
        // (pre-Main: `set_main_fx_bypass`).
        let active = !self.main_fx_off() && self.fx_sounding();
        if !active && self.out_limit == 1.0 {
            return;
        }
        let release = self.bus.release;
        for i in 0..l.len() {
            let peak = match r.as_deref() {
                Some(r) => l[i].abs().max(r[i].abs()),
                None => l[i].abs(),
            };
            if peak <= LIMIT_CEIL && self.out_limit == 1.0 {
                continue;
            }
            let g = Bus::limiter(&mut self.out_limit, release, peak);
            l[i] *= g;
            if let Some(r) = r.as_deref_mut() {
                r[i] *= g;
            }
        }
    }

    /// The mix before the master gain: the centre into `out`; with `right`,
    /// the right channel there and the left side added into `out`.
    fn render_parts(&mut self, snap: &SongSnapshot, out: &mut [f32], mut right: Option<&mut [f32]>) {
        let song = snap.view();
        if snap.main_fx_auto.is_empty() {
            // No envelope on Main's effects (any more): the controls rule.
            if let Some(c) = self.main_fx.as_deref_mut() {
                c.release_all(self.player.synth.cycle);
            }
        }
        // DC14: Main's effects get the tempo at each frame tick, so with
        // effects on Main the console runs with the hook too.
        // XP3: with the whole of Main bypassed none of Main's ticks are kept
        // (the console renders as it does with no Main at all).
        let bypass = self.main_bypass;
        let main_fx_ticks = self.main_fx.is_some() && !bypass;
        let tempo = TickTempo { song: &song, base: self.player.ticks_per_sample(), rate: self.player.synth.sample_rate() };
        if self.rack.is_empty() {
            // No track to drain into the bus any more.
            for d in self.drain.iter_mut().flatten() {
                d.drain_left = 0;
            }
        }
        if self.rack.is_empty() && !bypass && (!snap.main_auto.is_empty() || main_fx_ticks) {
            // Main automation, no studio track: the console with a hook that
            // only records the Main gain's (and Main's effects') frame ticks.
            self.bus.synced = false;
            let mut at = 0;
            while at < out.len() {
                let n = (out.len() - at).min(MAX_FRAMES);
                let mut hook = MainHook { main: &mut self.main_auto, pts: &snap.main_auto, main_fx: self.main_fx.as_deref_mut(), snap, tempo };
                self.player.render_with(&song, &mut out[at..at + n], &mut hook);
                at += n;
            }
            if let Some(r) = right {
                r.copy_from_slice(out);
            }
            return;
        }
        if self.rack.is_empty() {
            self.bus.synced = false;
            self.player.render(&song, out);
            if let Some(r) = right {
                r.copy_from_slice(out);
            }
            return;
        }
        if !self.bus.synced {
            // Start the bus on the console's sample grid (all three buffers).
            let b = self.player.synth.blep();
            self.bus.steps.c.sync_timing(b);
            self.bus.steps.l.sync_timing(b);
            self.bus.steps.r.sync_timing(b);
            self.bus.synced = true;
            for t in self.rack.tracks.iter_mut() {
                if let Some(f) = t.fx.as_deref_mut() {
                    f.sync(b);
                }
            }
        }
        // A track's effects attached since (or after a rate change) start on
        // the grid too.
        for t in self.rack.tracks.iter_mut() {
            if let Some(f) = t.fx.as_deref_mut().filter(|f| !f.synced()) {
                f.sync(self.player.synth.blep());
            }
        }
        let tps = self.player.ticks_per_sample();
        // Pieces of at most one chunk (the player's own chunking), so each
        // piece's sides are the bus's last chunk.
        let mut at = 0;
        while at < out.len() {
            let n = (out.len() - at).min(MAX_FRAMES);
            let piece = &mut out[at..at + n];
            let mut hook = Hook {
                rack: &mut self.rack,
                bus: &mut self.bus,
                song: &song,
                snap,
                min_gain: 1.0,
                main: &mut self.main_auto,
                main_fx: self.main_fx.as_deref_mut().filter(|_| !bypass),
                drain: &mut self.drain,
                start: self.samples + at as u64,
                ticks_per_sample: tps,
                tempo,
            };
            self.player.render_with(&song, piece, &mut hook);
            let min_gain = hook.min_gain;
            self.limiter_min = self.limiter_min.min(min_gain);
            if let Some(r) = right.as_deref_mut() {
                let r = &mut r[at..at + n];
                if self.bus.stereo() {
                    for i in 0..n {
                        r[i] = piece[i] + self.bus.side_r[i];
                        piece[i] += self.bus.side_l[i];
                    }
                } else {
                    r.copy_from_slice(piece);
                }
            }
            at += n;
        }
    }

    fn apply_master(&mut self, snap: &SongSnapshot, out: &mut [f32], mut right: Option<&mut [f32]>) {
        let base = self.samples;
        self.samples += out.len() as u64;
        if self.main_bypass {
            // XP3: no Main gain; its envelope's events (a studio track's
            // hook still records them) are dropped.
            self.main_auto.n = 0;
            return;
        }
        // Batch 5: the Main gain's envelope drives it (the fader is ignored
        // while it plays; it takes over again from the envelope's last value).
        if !snap.main_auto.is_empty() || self.main_auto.n > 0 {
            let m = &mut self.main_auto;
            if !m.active {
                m.active = true;
                m.from = self.master_now;
                m.to = self.master_now;
                m.start = base;
            }
            let mut k = 0;
            for (i, v) in out.iter_mut().enumerate() {
                let s = base + i as u64;
                while k < m.n && m.ev[k].0 <= s {
                    let now = if m.jump { m.ev[k].1 } else { m.at(s) };
                    m.jump = false;
                    m.from = now;
                    m.to = m.ev[k].1;
                    m.start = s;
                    k += 1;
                }
                let g = m.at(s);
                *v *= g;
                if let Some(r) = right.as_deref_mut() {
                    r[i] *= g;
                }
            }
            // Events for later samples stay queued.
            m.ev.copy_within(k..m.n, 0);
            m.n -= k;
            self.master_now = m.at(base + out.len() as u64);
            return;
        }
        if self.main_auto.active {
            self.main_auto.active = false;
        }
        self.main_auto.jump = false;
        if self.master == 1.0 && self.master_now == 1.0 {
            return;
        }
        let (g0, g1) = (self.master_now, self.master);
        if g0 == g1 {
            for v in out.iter_mut() {
                *v *= g1;
            }
            if let Some(r) = right.as_deref_mut() {
                for v in r.iter_mut() {
                    *v *= g1;
                }
            }
        } else {
            // De-zippered: a linear ramp across this block.
            let n = out.len().max(1) as f32;
            for (i, v) in out.iter_mut().enumerate() {
                *v *= g0 + (g1 - g0) * (i + 1) as f32 / n;
            }
            if let Some(r) = right {
                for (i, v) in r.iter_mut().enumerate() {
                    *v *= g0 + (g1 - g0) * (i + 1) as f32 / n;
                }
            }
        }
        self.master_now = g1;
    }
}

#[cfg(test)]
#[path = "mixdown_release_tests.rs"]
mod release_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::{ClipInput, StudioLane};
    use crate::studio::{max_polyphony, pool_size, StudioTrack, TrackCtl, PARAMS};
    use chip::driver::{Note, Params};
    use chip::instrument::NONE;
    use chip::voice::VoiceKind;
    use std::sync::Arc;

    fn pulse_params() -> [i8; PARAMS] {
        Params::default().values[0]
    }

    fn rack_with(kind: VoiceKind, voices: usize, cap: u16) -> (Box<Rack>, Arc<TrackCtl>) {
        let ctl = Arc::new(TrackCtl::new(1.0, true, cap, pulse_params()));
        let samples = chip::samples::build(&mut [0u8; ROM_SIZE]);
        (Box::new(Rack::new(vec![StudioTrack::new(7, kind, ctl.clone(), voices, samples)])), ctl)
    }

    fn chord(pitches: &[u8], start: u32, len: u32) -> Vec<(u32, u32, u8, Option<u8>)> {
        pitches.iter().map(|&p| (start, len, p, None)).collect()
    }

    fn snap_with(notes: &[(u32, u32, u8, Option<u8>)]) -> SongSnapshot {
        let lane = StudioLane::build(7, NONE, [ClipInput { lane: 0, start: 0, len: 96_000, inst: NONE, notes }]);
        SongSnapshot::default().with_studio(vec![lane])
    }

    fn play(m: &mut Mixdown, snap: &SongSnapshot, secs: f64) -> Vec<f32> {
        m.player.set_bpm(150.0);
        m.player.play();
        let mut out = vec![0f32; (secs * 48_000.0) as usize];
        for c in out.chunks_mut(256) {
            m.render(snap, c);
        }
        out
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt()
    }

    /// No studio track and the master at 0 dB: exactly the console's render.
    #[test]
    fn no_studio_tracks_is_the_console_bit_for_bit() {
        let notes = [(0, 1920, 60u8, None), (1920, 960, 64, None)];
        let snap = SongSnapshot::build([ClipInput { lane: 0, start: 0, len: 3840, inst: NONE, notes: &notes }], 1);
        let mut m = Mixdown::new(48_000.0);
        let mut p = Player::new(48_000.0);
        p.set_bpm(150.0);
        p.play();
        let a = play(&mut m, &snap, 1.0);
        let mut b = vec![0f32; a.len()];
        for c in b.chunks_mut(256) {
            p.render(&snap.view(), c);
        }
        assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()));
    }

    /// A studio track plays an 8-note chord on 8 voices at once.
    #[test]
    fn a_chord_sounds_on_eight_voices() {
        let notes = chord(&[48, 52, 55, 59, 62, 65, 69, 72], 0, 3840);
        let snap = snap_with(&notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 16, 0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        let out = play(&mut m, &snap, 0.5);
        assert_eq!(ctl.sounding.load(std::sync::atomic::Ordering::Relaxed), 8);
        assert_eq!(ctl.steals.load(std::sync::atomic::Ordering::Relaxed), 0);
        assert!(rms(&out[4800..]) > 0.05);
        assert_eq!(max_polyphony(&snap.studio[0].notes), 8);
    }

    /// An exhausted pool steals the quietest voice: the newest note always
    /// sounds, the pool never grows on the audio thread.
    #[test]
    fn an_exhausted_pool_steals_the_quietest() {
        // Four held notes with falling volumes, then a fifth on a 4-voice pool.
        let notes = vec![(0, 9600, 60u8, Some(15)), (0, 9600, 64, Some(4)), (0, 9600, 67, Some(12)), (0, 9600, 70, Some(9)), (960, 9600, 74, Some(15))];
        let snap = snap_with(&notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 4, 0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        play(&mut m, &snap, 0.6); // past the fifth note (0.4 s)
        assert_eq!(ctl.steals.load(std::sync::atomic::Ordering::Relaxed), 1);
        let held: Vec<u8> = m.rack.tracks[0].slots.iter().filter_map(|s| s.voice.held.map(|h| h.1)).collect();
        assert!(held.contains(&74), "the new note sounds: {held:?}");
        assert!(!held.contains(&64), "the quietest (volume 4) was stolen: {held:?}");
        assert_eq!(m.rack.tracks[0].capacity(), 4);
    }

    /// The Voices setting caps a track below its pool.
    #[test]
    fn the_voices_setting_caps_polyphony() {
        let notes = chord(&[48, 52, 55, 59, 62, 65], 0, 3840);
        let snap = snap_with(&notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 16, 2);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        play(&mut m, &snap, 0.3);
        assert_eq!(ctl.sounding.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    /// Plays 1.4 s of the loop 960..1920 (0.4 s a pass: three wraps) on one
    /// studio track and returns its (note-ons, steals).
    fn loop_late(notes: &[(u32, u32, u8, Option<u8>)], voices: usize) -> (u32, u32) {
        let snap = snap_with(notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, voices, 0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        m.player.set_loop_start(960.0);
        m.player.set_loop_end(1920.0);
        m.player.seek(960.0);
        play(&mut m, &snap, 1.4);
        let get = |a: &std::sync::atomic::AtomicU32| a.load(std::sync::atomic::Ordering::Relaxed);
        (get(&ctl.note_ons), get(&ctl.steals))
    }

    /// B7: on a studio track too, a loop wrap with a late start replays no
    /// note that ended before the loop start.
    #[test]
    fn a_loop_wrap_with_a_late_start_replays_no_ended_studio_note() {
        // A chord that ended long before the loop, and a note inside it.
        let mut notes = chord(&[48, 52, 55, 59], 0, 240);
        notes.push((1200, 240, 72, None));
        assert_eq!(loop_late(&notes, 8), (4, 0), "only the note inside the loop, once a pass");
    }

    /// B7: a note that runs across the loop start is chased at the wrap, and
    /// takes a busy voice at once if it has to, as after a seek.
    #[test]
    fn a_loop_wrap_gives_a_running_studio_note_a_voice_at_once() {
        // One voice: the second note holds it up to the loop end.
        let notes = [(0, 1200, 60, None), (1800, 120, 72, None)];
        // (The render ends halfway through pass 4, before its second note.)
        assert_eq!(loop_late(&notes, 1), (4 + 3, 3), "both notes every pass; each wrap steals the voice");
    }

    /// The note-ons of the start and ten wraps (4.3 s) of the loop 960..1936,
    /// whose passes' first ticks fall 1.5 to 36.7 ticks after its start.
    fn loop_late_long(notes: &[(u32, u32, u8, Option<u8>)], voices: usize) -> u32 {
        let snap = snap_with(notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, voices, 0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        m.player.set_loop_start(960.0);
        m.player.set_loop_end(1936.0);
        m.player.seek(960.0);
        play(&mut m, &snap, 4.3);
        ctl.note_ons.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// B7: on a studio track too, a note that runs across the loop start
    /// sounds at every wrap, however little of it is left, and one that ended
    /// at or before the loop start never does.
    #[test]
    fn a_loop_wrap_drops_no_studio_note_with_less_than_a_frame_left() {
        for left in [1, 10, 20, 30, 39, 40, 60] {
            assert_eq!(loop_late_long(&[(480, 480 + left, 69, None)], 8), 11, "{left} ticks left: in every pass");
        }
        for len in [120, 479, 480] {
            assert_eq!(loop_late_long(&[(480, len, 69, None)], 8), 0, "ended at {}", 480 + len);
        }
    }

    /// B7: such a note takes no voice from a note that starts or runs on at
    /// the loop start: with one voice, that one plays in every pass.
    #[test]
    fn a_note_with_less_than_a_frame_left_takes_no_voice_at_a_wrap() {
        let start = [(480, 490, 69, None), (960, 240, 72, None)];
        let runs_on = [(480, 490, 69, None), (600, 600, 72, None)];
        for notes in [start, runs_on] {
            let (with, without) = (loop_first(&notes), loop_first(&notes[1..]));
            assert!(with == [true; 10] && without == [true; 10], "{with:?} {without:?}");
        }
    }

    /// Ten wraps on one voice: whether the pitch-72 note holds it from the
    /// first frame tick after each.
    fn loop_first(notes: &[(u32, u32, u8, Option<u8>)]) -> Vec<bool> {
        let snap = snap_with(notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 1, 0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        m.player.set_loop_start(960.0);
        m.player.set_loop_end(1920.0);
        m.player.seek(960.0);
        m.player.set_bpm(150.0);
        m.player.play();
        let mut out = vec![0f32; 64];
        let (mut last, mut v) = (0.0, Vec::new());
        for _ in 0..(4.2 * 750.0) as usize {
            let tick = m.player.next_tick_cycle();
            m.render(&snap, &mut out);
            if m.player.next_tick_cycle() == tick {
                continue;
            }
            let pos = m.player.position_at(tick);
            if pos < last {
                let held = m.rack.tracks[0].slots[0].voice.held;
                v.push(held.map(|h| h.1) == Some(72) && ctl.sounding.load(std::sync::atomic::Ordering::Relaxed) == 1);
            }
            last = pos;
        }
        v
    }

    /// Growing the pool (a bigger rack from the UI) keeps the sounding voices
    /// and their notes; the old rack comes back to be freed.
    #[test]
    fn pool_growth_keeps_sounding_voices() {
        let notes = chord(&[48, 52, 55, 59], 0, 19_200);
        let snap = snap_with(&notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 4, 0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        play(&mut m, &snap, 0.2);
        let before: Vec<_> = m.rack.tracks[0].slots.iter().map(|s| s.voice.held).collect();
        let samples = chip::samples::build(&mut [0u8; ROM_SIZE]);
        let bigger = Box::new(Rack::new(vec![StudioTrack::new(7, VoiceKind::Pulse, ctl.clone(), pool_size(12, 0), samples)]));
        let old = m.adopt_rack(bigger);
        assert_eq!(old.tracks[0].capacity(), 4);
        assert_eq!(m.rack.tracks[0].capacity(), 24);
        let after: Vec<_> = m.rack.tracks[0].slots.iter().take(4).map(|s| s.voice.held).collect();
        assert_eq!(before, after);
        // And the render goes on without a click: the next block continues.
        let out = play(&mut m, &snap, 0.1);
        assert!(rms(&out) > 0.05);
    }

    /// The master gain scales the whole mix; at 0 dB nothing is touched.
    #[test]
    fn master_gain_scales_the_mix() {
        let notes = [(0, 19_200, 69u8, None)];
        let snap = SongSnapshot::build([ClipInput { lane: 0, start: 0, len: 19_200, inst: NONE, notes: &notes }], 1);
        let mut a = Mixdown::new(48_000.0);
        let mut b = Mixdown::new(48_000.0);
        b.set_master(0.5);
        let x = play(&mut a, &snap, 0.5);
        let y = play(&mut b, &snap, 0.5);
        // After the first block's ramp, exactly half.
        for (p, q) in x[512..].iter().zip(&y[512..]) {
            assert!((p * 0.5 - q).abs() < 1e-7);
        }
    }

    #[test]
    fn pool_sizes_have_headroom() {
        assert_eq!(pool_size(0, 0), 8);
        assert_eq!(pool_size(8, 0), 16);
        assert_eq!(pool_size(8, 4), 4);
        assert!(pool_size(100, 0) >= 150);
        let n = |s, e| Note::new(s, e, 60);
        assert_eq!(max_polyphony(&[n(0, 10), n(5, 20), n(10, 30), n(25, 40)]), 2);
    }


    // ───────────── Batch 4b: stereo, unison, gain staging ─────────────

    fn play_stereo(m: &mut Mixdown, snap: &SongSnapshot, secs: f64) -> (Vec<f32>, Vec<f32>, bool) {
        m.player.set_bpm(150.0);
        m.player.play();
        let n = (secs * 48_000.0) as usize;
        let (mut l, mut r) = (vec![0f32; n], vec![0f32; n]);
        let mut stereo = false;
        for (a, b) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            stereo |= m.render_stereo(snap, a, b);
        }
        (l, r, stereo)
    }

    fn db(x: f64) -> f64 {
        20.0 * x.max(1e-12).log10()
    }

    /// B4B-01: the pan law. Equal power (l² + r² = 2), centre exactly unity
    /// in each channel, −3 dB against a hard pan's side, hard pans silent on
    /// the other side.
    #[test]
    fn b4b_pan_law_is_equal_power_minus_3_db_at_centre() {
        use crate::studio::pan_gains;
        assert_eq!(pan_gains(0), (1.0, 1.0));
        for p in -50..=50i8 {
            let (l, r) = pan_gains(p);
            assert!((l * l + r * r - 2.0).abs() < 1e-12, "{p}: {l} {r}");
        }
        let (l, r) = pan_gains(-50);
        assert!((l - 2f64.sqrt()).abs() < 1e-12 && r.abs() < 1e-12);
        let (l, r) = pan_gains(50);
        assert!(l.abs() < 1e-12 && (r - 2f64.sqrt()).abs() < 1e-12);
        // Centre vs a hard pan's side: −3.01 dB.
        assert!((db(1.0) - db(2f64.sqrt()) + 3.0103).abs() < 1e-3);
        assert!(pan_gains(-20).0 > pan_gains(-20).1);
    }

    /// B4B-02: the mono path. A centred studio track renders the same in
    /// both channels, bit for bit the mono render, and never starts the
    /// sides.
    #[test]
    fn b4b_centred_studio_tracks_take_the_mono_path() {
        let notes = chord(&[48, 55, 64], 0, 3840);
        let snap = snap_with(&notes);
        let (rack, _) = rack_with(VoiceKind::Pulse, 8, 0);
        let mut a = Mixdown::new(48_000.0);
        a.adopt_rack(rack);
        let mono = play(&mut a, &snap, 0.5);
        let (rack, _) = rack_with(VoiceKind::Pulse, 8, 0);
        let mut b = Mixdown::new(48_000.0);
        b.adopt_rack(rack);
        let (l, r, stereo) = play_stereo(&mut b, &snap, 0.5);
        assert!(!stereo && !b.stereo());
        assert!(mono.iter().zip(&l).all(|(x, y)| x.to_bits() == y.to_bits()));
        assert!(l.iter().zip(&r).all(|(x, y)| x.to_bits() == y.to_bits()));
    }

    /// B4B-03: a panned studio track: the channels follow the pan law (RMS
    /// ratio = the gains' ratio); hard left leaves the right silent; the
    /// louder side is +3 dB over the centred render.
    #[test]
    fn b4b_a_panned_track_follows_the_law() {
        let notes = [(0u32, 19_200u32, 69u8, None)];
        let snap = snap_with(&notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 8, 0);
        ctl.set_pan(-25);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        let (l, r, stereo) = play_stereo(&mut m, &snap, 0.6);
        assert!(stereo);
        let (gl, gr) = crate::studio::pan_gains(-25);
        let ratio = db(rms(&l[4800..]) / rms(&r[4800..]));
        assert!((ratio - db(gl / gr)).abs() < 0.05, "{ratio} vs {}", db(gl / gr));
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 8, 0);
        ctl.set_pan(-50);
        let mut h = Mixdown::new(48_000.0);
        h.adopt_rack(rack);
        let (l, r, _) = play_stereo(&mut h, &snap, 0.6);
        assert!(rms(&r[4800..]) < 1e-6 && rms(&l[4800..]) > 0.05);
        let (rack, _) = rack_with(VoiceKind::Pulse, 8, 0);
        let mut c = Mixdown::new(48_000.0);
        c.adopt_rack(rack);
        let mono = play(&mut c, &snap, 0.6);
        assert!((db(rms(&l[4800..]) / rms(&mono[4800..])) - 3.0103).abs() < 0.05);
    }

    /// B4B-04: unison. Three voices per note sound (from the pool), each
    /// detuned across the spread, trimmed by 1/√3 so the note keeps about
    /// one voice's loudness. The Voices cap counts unison voices.
    #[test]
    fn b4b_unison_voices_detune_and_keep_the_loudness() {
        use crate::studio::{unison_cents, unison_trim};
        assert_eq!((unison_cents(0, 1, 50), unison_cents(0, 3, 0)), (0.0, 0.0));
        assert_eq!((unison_cents(0, 3, 20), unison_cents(1, 3, 20), unison_cents(2, 3, 20)), (-10.0, 0.0, 10.0));
        assert_eq!((unison_trim(1), unison_trim(4)), (1.0, 0.5));
        let notes = [(0u32, 19_200u32, 57u8, None)];
        let snap = snap_with(&notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 8, 0);
        let mut one = Mixdown::new(48_000.0);
        one.adopt_rack(rack);
        let x = play(&mut one, &snap, 1.0);
        assert_eq!(ctl.sounding.load(std::sync::atomic::Ordering::Relaxed), 1);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 8, 0);
        ctl.set_unison(3, 30, 0);
        let mut uni = Mixdown::new(48_000.0);
        uni.adopt_rack(rack);
        let y = play(&mut uni, &snap, 1.0);
        assert_eq!(ctl.sounding.load(std::sync::atomic::Ordering::Relaxed), 3);
        let det: Vec<f64> = uni.rack.tracks[0].slots.iter().filter(|s| !s.voice.free()).map(|s| s.voice.driver.detune[s.voice.kind.lane()]).collect();
        assert_eq!(det.len(), 3);
        assert!(det.iter().any(|d| *d < -0.1) && det.iter().any(|d| *d > 0.1), "{det:?}");
        let d = db(rms(&y[4800..]) / rms(&x[4800..]));
        assert!(d.abs() < 2.0, "unison 3 vs one voice: {d:+.2} dB");
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 8, 2);
        ctl.set_unison(4, 10, 0);
        let mut capped = Mixdown::new(48_000.0);
        capped.adopt_rack(rack);
        play(&mut capped, &snap, 0.3);
        assert_eq!(ctl.sounding.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    /// B4B-05: drift wanders slowly within ±drift cents, the same on every
    /// run (pure arithmetic on the tick count).
    #[test]
    fn b4b_drift_is_slow_bounded_and_deterministic() {
        use crate::studio::drift_cents;
        assert_eq!(drift_cents(3, 1234, 0), 0.0);
        let w: Vec<f64> = (0..3600).map(|t| drift_cents(2, t, 10)).collect();
        assert!(w.iter().all(|c| c.abs() <= 10.0));
        assert!(w.iter().cloned().fold(f64::MIN, f64::max) > 5.0);
        assert!(w.windows(2).all(|p| (p[1] - p[0]).abs() < 0.2), "slow");
        assert_ne!(drift_cents(1, 500, 10), drift_cents(2, 500, 10), "per voice");
    }

    /// B4B-06: gain staging. One note is untouched (the limiter never works,
    /// so it stays at the console's level); a 16-note chord at +6 dB is held
    /// at the −1 dBFS ceiling; the track's peak bound says it went over full
    /// scale (the clip mark).
    #[test]
    fn b4b_gain_staging_keeps_one_note_and_bounds_chords() {
        let notes = [(0u32, 9_600u32, 69u8, None)];
        let snap = snap_with(&notes);
        let (rack, _) = rack_with(VoiceKind::Pulse, 8, 0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        play(&mut m, &snap, 0.5);
        assert_eq!(m.take_limiter(), 1.0, "one note: the limiter never works");
        let pitches: Vec<u8> = (0..16).map(|k| 40 + 3 * k).collect();
        let notes = chord(&pitches, 0, 19_200);
        let snap = snap_with(&notes);
        let (rack, ctl) = rack_with(VoiceKind::Pulse, 32, 0);
        ctl.set_gain(2.0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        let out = play(&mut m, &snap, 1.0);
        let peak = out.iter().fold(0f32, |a, v| a.max(v.abs()));
        assert!(peak <= LIMIT_CEIL + 1e-6, "peak {peak}");
        assert!(m.take_limiter() < 0.9, "the limiter worked");
        assert!(ctl.take_out_peak() > 1.0, "the track went over full scale (clip mark)");
    }

    /// B4B-07: idle voices report no level (a triangle powers up at 15, not
    /// 0), so a lone triangle's peak bound stays far under full scale and
    /// its clip mark stays dark.
    #[test]
    fn b4b_idle_voices_report_nothing() {
        let notes = [(0u32, 960u32, 40u8, None), (960, 960, 45, None)];
        let snap = snap_with(&notes);
        let (rack, ctl) = rack_with(VoiceKind::Triangle, 8, 0);
        let mut m = Mixdown::new(48_000.0);
        m.adopt_rack(rack);
        m.player.set_bpm(150.0);
        m.player.play();
        let mut out = vec![0f32; 256];
        let mut mx = 0f32;
        let mut lv = 0f32;
        for _ in 0..400 {
            m.render(&snap, &mut out);
            mx = mx.max(ctl.take_out_peak());
            lv = lv.max(ctl.take_level());
        }
        assert!(mx < 0.3, "a lone triangle's bound: {mx}");
        assert!(lv > 0.5, "while it plays its meter moves: {lv}");
        // After the notes end, nothing.
        for _ in 0..100 {
            m.render(&snap, &mut out);
        }
        let _ = (ctl.take_out_peak(), ctl.take_level());
        m.render(&snap, &mut out);
        assert_eq!((ctl.take_out_peak(), ctl.take_level()), (0.0, 0.0), "a halted triangle is silent on the meter");
    }

    // ───────────── Batch 5: automation ─────────────

    fn pts(v: &[(u32, f32)]) -> Vec<chip::auto::AutoPoint> {
        v.iter().map(|&(tick, value)| chip::auto::AutoPoint { tick, value, curve: 0.0 }).collect()
    }

    /// Renders `secs` of `snap` with a fresh mixdown and rack, in chunks of `chunk`.
    fn render_chunks(snap: &SongSnapshot, kind: VoiceKind, chunk: usize, secs: f64) -> Vec<f32> {
        let (rack, _ctl) = rack_with(kind, 16, 0);
        let mut m = Mixdown::new(48_000.0);
        if !snap.studio.is_empty() {
            m.adopt_rack(rack);
        }
        m.player.set_bpm(150.0);
        m.player.play();
        let mut out = vec![0f32; (secs * 48_000.0) as usize];
        for c in out.chunks_mut(chunk) {
            m.render(snap, c);
        }
        out
    }

    /// AU (engine): a studio track's fader, pan-free, automated from 0 dB to
    /// silence over two bars; a held note fades out. The render is the same
    /// bit for bit with any audio block size (the ramps sit at fixed cycles).
    #[test]
    fn studio_fader_automation_is_block_size_independent() {
        use chip::auto::{AutoEnv, AutoTarget};
        let notes = [(0u32, 7680u32, 60u8, None)];
        let lane = StudioLane::build(7, NONE, [ClipInput { lane: 0, start: 0, len: 96_000, inst: NONE, notes: &notes }])
            .with_auto(vec![AutoEnv { target: AutoTarget::Gain, start: 0, len: 2 }], pts(&[(0, 0.0), (3840, -70.0)]));
        let snap = SongSnapshot::default().with_studio(vec![lane]);
        let a = render_chunks(&snap, VoiceKind::Pulse, 64, 2.0);
        for chunk in [480, 1000, 4096] {
            let b = render_chunks(&snap, VoiceKind::Pulse, chunk, 2.0);
            assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()), "chunk {chunk}");
        }
        // 150 BPM: the fade ends at 1.6 s.
        let (early, late) = (rms(&a[2400..9600]), rms(&a[79_000..86_000]));
        assert!(early > 0.03 && late < early * 0.01, "{early} {late}");
    }

    /// The Main gain's envelope on a console-only song: the same with any
    /// block size; -inf at the end silences it; a song without one renders
    /// exactly the console (the bit-identity rule).
    #[test]
    fn main_gain_automation_is_block_size_independent() {
        let notes = [(0u32, 7680u32, 60u8, None)];
        let plain = SongSnapshot::build([ClipInput { lane: 0, start: 0, len: 7680, inst: NONE, notes: &notes }], 1);
        let auto = plain.clone().with_auto(Default::default(), Vec::new(), pts(&[(0, 0.0), (1920, 0.0), (3840, -70.0)]));
        let a = render_chunks(&auto, VoiceKind::Pulse, 64, 2.0);
        for chunk in [333, 4096] {
            let b = render_chunks(&auto, VoiceKind::Pulse, chunk, 2.0);
            assert!(a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()), "chunk {chunk}");
        }
        let p = render_chunks(&plain, VoiceKind::Pulse, 256, 2.0);
        // Before the fade starts (0 dB) the two are the same sound.
        assert!(a[4800..30_000].iter().zip(&p[4800..30_000]).all(|(x, y)| (x - y).abs() < 1e-6));
        assert!(rms(&a[80_000..86_000]) < 1e-4 && rms(&p[80_000..86_000]) > 0.01);
    }

    /// A studio voice's channel control under automation: the volume
    /// register follows the envelope per frame (a quieter second half).
    #[test]
    fn studio_register_automation_is_heard() {
        use chip::auto::{AutoEnv, AutoTarget};
        let notes = [(0u32, 7680u32, 60u8, None)];
        let lane = StudioLane::build(7, NONE, [ClipInput { lane: 0, start: 0, len: 96_000, inst: NONE, notes: &notes }])
            .with_auto(vec![AutoEnv { target: AutoTarget::Chip(chip::driver::ParamId::Volume), start: 0, len: 3 }], pts(&[(0, 15.0), (1920, 15.0), (1921, 3.0)]));
        let snap = SongSnapshot::default().with_studio(vec![lane]);
        let a = render_chunks(&snap, VoiceKind::Pulse, 256, 1.5);
        let (loud, quiet) = (rms(&a[4800..33_000]), rms(&a[45_000..70_000]));
        assert!(quiet < loud * 0.4, "{loud} {quiet}");
    }
}
