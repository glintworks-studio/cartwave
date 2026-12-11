//! Arrangement automation (Batch 5, VISION.md "Automation", Live 12 manual
//! ch. 26): breakpoint envelopes per track parameter and for the Main gain.
//!
//! **The model.** An envelope belongs to an owner (a track, by its id, or
//! Main) and a parameter of the registry (`params.rs`, the one list: an id
//! such as "chip.duty"). Its points hold values in the parameter's own units
//! (dB, register steps, cents; the fader's −inf is stored as −70 dB) and the
//! curve of the segment that starts at each one. Envelopes are part of the
//! document (undo, files); they are shared (`Arc`) so an undo snapshot costs
//! a pointer each.
//!
//! **What reaches the engine** (`Automation::engine_*`): only parameters the
//! owner has *now* (a locked track has no fader or pan lane: its envelope is
//! kept, unheard, and comes back when the track is unlocked; a parameter its
//! channel doesn't have is skipped), and never an **overridden** one (the
//! control was moved by hand during playback: the manual value plays until
//! Re-Enable Automation).
//!
//! **Editing** (the reference's breakpoint behaviour, manual 26.6–26.7, UX.md
//! §5.6): a click on the line adds a point; a click on a point deletes it
//! (VISION.md, decision 2026-11-25; R108); points drag (never past their
//! neighbours); Alt-drag bends a segment; Draw Mode draws steps at the grid;
//! a time selection's envelope moves, copies, pastes and deletes. Each
//! gesture is one undo step (the app commits once per gesture).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use chip::auto::{AutoEnv, AutoPoint, AutoTarget};
use chip::driver::ParamId;

use crate::params::{self, Owner, Param};
use crate::state::Lane;

mod edges;
mod moves;
#[cfg(test)]
mod device_tests;
pub use moves::{Span, TimeEdit};

/// Who an envelope belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AutoOwner {
    Track(u32),
    Main,
}

/// An envelope's key: its owner and the registry id of its parameter.
pub type AutoKey = (AutoOwner, String);

/// The value stored for the fader at −inf (dB): the engine treats −70 and
/// below as silence.
pub const DB_FLOOR: f32 = -70.0;

/// One breakpoint: tick, value (parameter units), curve of the segment that
/// starts here (−1 … 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pt {
    pub t: u32,
    pub v: f32,
    pub c: f32,
}

impl Pt {
    pub const fn new(t: u32, v: f32) -> Self {
        Self { t, v, c: 0.0 }
    }
}

/// One envelope: points sorted by tick (two on one tick make a jump).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Envelope {
    pub points: Vec<Pt>,
}

fn to_auto(p: &[Pt]) -> Vec<AutoPoint> {
    p.iter().map(|p| AutoPoint { tick: p.t, value: p.v, curve: p.c }).collect()
}

impl Envelope {
    /// The points folded by a multiply-hash in four independent lanes (every
    /// field counts). `content_hash` and the lanes' draw cache use it, several
    /// times a frame while drawing: one serial chain cost 6 µs on 2,000
    /// points (B5-D14).
    pub fn points_hash(&self) -> u64 {
        const K: u64 = 0x9e37_79b9_7f4a_7c15;
        let step = |f: u64, p: &Pt| {
            let f = (f ^ (p.t as u64 | (p.v.to_bits() as u64) << 32)).wrapping_mul(K).rotate_left(29);
            (f ^ p.c.to_bits() as u64).wrapping_mul(K).rotate_left(31)
        };
        let mut f = [1u64, 2, 3, 4];
        let (chunks, rest) = self.points.as_chunks::<4>();
        for c in chunks {
            f = [step(f[0], &c[0]), step(f[1], &c[1]), step(f[2], &c[2]), step(f[3], &c[3])];
        }
        let mut h = self.points.len() as u64;
        for p in rest {
            h = step(h, p);
        }
        f.into_iter().fold(h, |h, x| (h ^ x).wrapping_mul(K).rotate_left(29))
    }

    pub fn new(points: Vec<Pt>) -> Self {
        let mut e = Self { points };
        e.sort();
        e
    }

    fn sort(&mut self) {
        // Stable: two points on one tick keep their order (a jump).
        self.points.sort_by_key(|p| p.t);
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The value at tick `t` (`None`: no points).
    pub fn value_at(&self, t: f64) -> Option<f32> {
        // In place: the lanes draw ask once per pixel column (B5-D14).
        chip::auto::eval_by(&self.points, t, |p| AutoPoint { tick: p.t, value: p.v, curve: p.c })
    }

    /// Adds a point; returns its index. On a tick that already has points
    /// it goes after them.
    pub fn add(&mut self, t: u32, v: f32) -> usize {
        let i = self.points.partition_point(|p| p.t <= t);
        self.points.insert(i, Pt::new(t, v));
        i
    }

    /// Removes point `i` (its neighbours join).
    pub fn delete(&mut self, i: usize) {
        if i < self.points.len() {
            self.points.remove(i);
        }
    }

    /// Moves point `i` to (`t`, `v`), kept between its neighbours' ticks
    /// (a point never passes another, as in the reference). Returns where it
    /// ended up.
    pub fn move_to(&mut self, i: usize, t: u32, v: f32) -> (u32, f32) {
        let lo = if i > 0 { self.points[i - 1].t } else { 0 };
        let hi = self.points.get(i + 1).map_or(u32::MAX, |p| p.t);
        let p = &mut self.points[i];
        p.t = t.clamp(lo, hi);
        p.v = v;
        (p.t, p.v)
    }

    /// Bends the segment that starts at point `i` (−1 … 1; 0 straight).
    pub fn set_curve(&mut self, i: usize, c: f32) {
        if let Some(p) = self.points.get_mut(i) {
            p.c = c.clamp(-0.95, 0.95);
        }
    }

    /// The segment containing tick `t`: the index of its first point.
    pub fn segment_at(&self, t: f64) -> Option<usize> {
        let i = self.points.partition_point(|p| (p.t as f64) <= t);
        (i > 0 && i < self.points.len()).then(|| i - 1)
    }

    /// Makes the envelope hold its current values at `t0` and `t1` (points
    /// added there if missing), so an edit between them leaves the outside
    /// unchanged. A curve cut there keeps its shape.
    fn pin(&mut self, t0: u32, t1: u32) {
        if self.points.is_empty() {
            return;
        }
        for t in [t0, t1] {
            if !self.points.iter().any(|p| p.t == t) {
                let v = self.value_at(t as f64).unwrap_or(0.0);
                let cut = edges::cut(&self.points, t);
                let i = self.add(t, v);
                if let Some((a, left, right)) = cut {
                    self.points[a].c = left;
                    self.points[i].c = right;
                }
            }
        }
    }

    /// Removes the points strictly inside `t0 .. t1`, keeping the values at
    /// both edges (the envelope runs straight between them) and both sides of
    /// a jump on one: what is outside doesn't change (T32).
    pub fn delete_range(&mut self, t0: u32, t1: u32) {
        if t1 <= t0 {
            return;
        }
        self.pin(t0, t1);
        self.points.retain(|p| p.t <= t0 || p.t >= t1);
        edges::thin(&mut self.points, t0);
        edges::thin(&mut self.points, t1);
        // A straight segment between the edges.
        if let Some(i) = self.points.iter().rposition(|p| p.t == t0) {
            self.points[i].c = 0.0;
        }
    }

    /// The points within `t0 ..= t1` as a clip of envelope relative to `t0`,
    /// with the values at both edges (copy).
    pub fn copy_range(&self, t0: u32, t1: u32) -> Vec<Pt> {
        if self.points.is_empty() || t1 <= t0 {
            return Vec::new();
        }
        let mut e = self.clone();
        e.pin(t0, t1);
        e.points.iter().filter(|p| p.t >= t0 && p.t <= t1).map(|p| Pt { t: p.t - t0, ..*p }).collect()
    }

    /// Replaces `at .. at + len` with `clip` (relative ticks, as `copy_range`
    /// gives), keeping the envelope outside it (paste).
    pub fn paste(&mut self, at: u32, len: u32, clip: &[Pt]) {
        if clip.is_empty() {
            return;
        }
        let end = at.saturating_add(len);
        // The values the outside reaches at each edge, read before anything is
        // removed (a jump on an edge: its left value in, its right value out),
        // and the curves that meet them, cut where an edge crosses one.
        let (lo, hi) = (self.points.partition_point(|p| p.t < at), self.points.partition_point(|p| p.t <= end));
        let edge_in = self.points.get(lo).filter(|p| p.t == at).map(|p| p.v).or_else(|| self.value_at(at as f64));
        let last = if hi > lo { self.points.get(hi - 1) } else { None };
        let curve_out = edges::cut(&self.points, end).map_or(0.0, |c| c.2);
        let edge_out = last.filter(|p| p.t == end).copied().or_else(|| self.value_at(end as f64).map(|v| Pt { t: end, v, c: curve_out }));
        if let Some((i, left, _)) = edges::cut(&self.points, at) {
            self.points[i].c = left;
        }
        // The pasted values meet them with a jump at each edge.
        let mid: Vec<Pt> = edge_in
            .map(|v| Pt::new(at, v))
            .into_iter()
            .chain(clip.iter().map(|p| Pt { t: p.t.saturating_add(at), ..*p }))
            .chain(edge_out)
            .collect();
        self.points.splice(lo..hi, mid);
        self.sort();
        edges::thin(&mut self.points, at);
        edges::thin(&mut self.points, end);
        self.dedup();
    }

    /// Draw Mode: the cells `t0 .. t1` of a `grid`-tick grid become flat
    /// steps at `value(cell start)`. The envelope outside is kept.
    pub fn draw_steps(&mut self, t0: u32, t1: u32, grid: u32, value: impl Fn(u32) -> f32) {
        let grid = grid.max(1);
        let a = t0 / grid * grid;
        let b = t1.div_ceil(grid).max(a / grid + 1) * grid;
        let mut clip = Vec::new();
        let mut t = a;
        while t < b {
            let v = value(t);
            clip.push(Pt::new(t - a, v));
            clip.push(Pt::new(t + grid - a, v));
            t += grid;
        }
        // Inside the drawn cells only the steps; their edges jump to the
        // outside's values.
        self.paste(a, b - a, &clip);
    }

    /// Moves the points of `t0 .. t1` by `dt` ticks, replacing what was at
    /// the destination (a clip moved with its automation, or a time
    /// selection dragged).
    pub fn shift_range(&mut self, t0: u32, t1: u32, dt: i64) {
        if dt == 0 || self.points.is_empty() {
            return;
        }
        let clip = self.copy_range(t0, t1);
        self.delete_range(t0, t1);
        let at = (t0 as i64 + dt).max(0) as u32;
        self.paste(at, t1 - t0, &clip);
    }

    /// Drops repeated identical points (same tick and value). The curve that
    /// stays is the last one's: it is the one that plays.
    fn dedup(&mut self) {
        self.points.dedup_by(|b, a| {
            let same = a.t == b.t && a.v == b.v;
            if same {
                a.c = b.c;
            }
            same
        });
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }
}

/// Every envelope of the song, plus the per-session state around them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Automation {
    /// The document: envelopes by owner and parameter.
    pub envs: BTreeMap<AutoKey, Arc<Envelope>>,
    /// Lanes shown under each track (registry ids, in order), and Main's:
    /// saved with the project (not undoable, as in the reference).
    pub shown: BTreeMap<AutoOwner, Vec<String>>,
    /// The lane Automation Mode gave a track that showed none: view state,
    /// never saved. A lane command on the track replaces it (`shown`).
    by_default: BTreeMap<AutoOwner, String>,
    /// Explicit hides of a track's default lane so far. The file says nothing
    /// about them, but they are the user's change (`saved.rs` compares this).
    pub(crate) hides: u32,
    /// The BPM range the Song Tempo lane shows (manual 26.9.1), when chosen:
    /// view state, never saved.
    pub tempo_range: Option<(f32, f32)>,
    /// Overridden by hand during playback (not saved): the manual value
    /// plays until Re-Enable Automation.
    pub overridden: BTreeSet<AutoKey>,
}

impl Automation {
    pub fn get(&self, k: &AutoKey) -> Option<&Envelope> {
        self.envs.get(k).map(|e| &**e).filter(|e| !e.is_empty())
    }

    /// The envelope for `k`, created empty if missing (copy on write).
    pub fn edit(&mut self, k: &AutoKey) -> &mut Envelope {
        Arc::make_mut(self.envs.entry(k.clone()).or_default())
    }

    /// Drops empty envelopes (after an edit removed every point).
    pub fn prune(&mut self) {
        self.envs.retain(|_, e| !e.is_empty());
        let keys: Vec<AutoKey> = self.envs.keys().cloned().collect();
        self.overridden.retain(|k| keys.contains(k));
    }

    /// Whether `owner`'s parameter `id` has automation.
    pub fn has(&self, owner: AutoOwner, id: &str) -> bool {
        self.get(&(owner, id.to_string())).is_some()
    }

    /// The parameters of `owner` with automation, in key order.
    pub fn automated(&self, owner: AutoOwner) -> Vec<String> {
        self.envs.iter().filter(|((o, _), e)| *o == owner && !e.is_empty()).map(|((_, id), _)| id.clone()).collect()
    }

    /// A track was deleted: its envelopes and lanes go.
    pub fn remove_owner(&mut self, owner: AutoOwner) {
        self.envs.retain(|(o, _), _| *o != owner);
        self.shown.remove(&owner);
        self.by_default.remove(&owner);
        self.overridden.retain(|(o, _)| *o != owner);
    }

    /// Overrides `k` (a control moved by hand during playback, not armed).
    /// Returns whether it changed.
    pub fn override_key(&mut self, k: &AutoKey) -> bool {
        self.get(k).is_some() && self.overridden.insert(k.clone())
    }

    /// Re-Enable Automation: every overridden control follows its envelope
    /// again.
    pub fn re_enable(&mut self) -> bool {
        let any = !self.overridden.is_empty();
        self.overridden.clear();
        any
    }

    /// A clip on track `owner` moved from `start .. start + len` by `dt`
    /// ticks, onto track `to`: its automation goes with it (Lock Envelopes
    /// off; manual 26.9.2). On another track, each envelope moves to the same
    /// parameter there.
    pub fn carry(&mut self, from: AutoOwner, to: AutoOwner, start: u32, len: u32, dt: i64) {
        if dt == 0 && from == to {
            return;
        }
        let keys: Vec<AutoKey> = self.envs.keys().filter(|(o, _)| *o == from).cloned().collect();
        for k in keys {
            let end = start.saturating_add(len);
            if from == to {
                self.edit(&k).shift_range(start, end, dt);
            } else {
                let clip = self.edit(&k).copy_range(start, end);
                self.edit(&k).delete_range(start, end);
                let at = (start as i64 + dt).max(0) as u32;
                self.edit(&(to, k.1.clone())).paste(at, len, &clip);
            }
        }
        self.prune();
    }

    /// The registry parameter for an owner's lane (`None`: the owner has no
    /// such parameter now, e.g. a channel track's fader).
    pub fn param_of(lanes: &[Lane], owner: AutoOwner, id: &str) -> Option<Param> {
        registry_for(lanes, owner)?.into_iter().find(|p| p.id == id)
    }

    /// The engine's envelopes for one track (by id), and their points: only
    /// parameters the track has now, never an overridden one. Its audio
    /// effects' envelopes (`AutoTarget::FxParam` / `FxActive`, for the
    /// track's engine chain: `engine::fx`) only where it plays as a studio
    /// track, which it does whenever an audio effect is on (K-07, `console`);
    /// its MIDI effects' never: the note rewrite reads them (`midi_value`).
    pub fn engine_track(&self, lane: &Lane, t: crate::state::Target) -> (Vec<AutoEnv>, Vec<AutoPoint>) {
        let owner = AutoOwner::Track(lane.id);
        // The lanes the track shows; on the console its studio features
        // aren't heard (they would have moved it off the console: `console`).
        let reg = params::registry(Owner::Track { kind: lane.voice, channel: lane.channel.is_some() });
        let on_console = self.console(lane, t).is_some();
        let mut envs = Vec::new();
        let mut pts = Vec::new();
        for ((o, id), e) in &self.envs {
            if *o != owner || e.is_empty() || self.overridden.contains(&(*o, id.clone())) {
                continue;
            }
            let target = match reg.iter().find(|p| p.id == id) {
                Some(p) if on_console && studio_only(p.id) => continue,
                Some(p) => target_of(p.id, lane.voice),
                // The console has no audio path (K-07).
                None if on_console => continue,
                None => fx_target(&lane.devices, id),
            };
            let Some(target) = target else { continue };
            envs.push(AutoEnv { target, start: pts.len() as u32, len: e.points.len() as u32 });
            pts.extend(to_auto(&e.points));
        }
        (envs, pts)
    }

    /// The envelopes of Main's audio effects (`chain`: Main's devices), for
    /// `SongSnapshot::with_main_fx_auto`: never an overridden one.
    pub fn engine_main_fx(&self, chain: &crate::devices::Chain) -> (Vec<AutoEnv>, Vec<AutoPoint>) {
        let mut envs = Vec::new();
        let mut pts = Vec::new();
        for ((o, id), e) in self.envs.range((AutoOwner::Main, String::new())..) {
            if *o != AutoOwner::Main || e.is_empty() || self.overridden.contains(&(*o, id.clone())) {
                continue;
            }
            let Some(target) = fx_target(chain, id) else { continue };
            envs.push(AutoEnv { target, start: pts.len() as u32, len: e.points.len() as u32 });
            pts.extend(to_auto(&e.points));
        }
        (envs, pts)
    }

    /// The value a MIDI effect's parameter has at tick `tick` (device-chain
    /// spec §3, §6: read at a note's start, or an arp step's, and held): its
    /// envelope's, unless it has none or it is overridden, else the device's
    /// own. `param`: an index into the kind's table; `None`: Device On (1 on,
    /// 0 off). Made a value the parameter can hold (its range and steps). No
    /// allocation unless the song has automation.
    pub fn midi_value(&self, owner: AutoOwner, d: &crate::devices::Device, param: Option<usize>, tick: f64) -> f32 {
        let own = match param {
            Some(i) => d.values.get(i).copied().unwrap_or(0.0),
            None => f32::from(u8::from(d.on)),
        };
        if self.envs.is_empty() {
            return own;
        }
        let key = (owner, params::DeviceParamId { kind: d.kind, device: d.id, param }.id().to_string());
        let Some(v) = self.get(&key).filter(|_| !self.overridden.contains(&key)).and_then(|e| e.value_at(tick)) else { return own };
        match param.and_then(|i| d.kind.params().get(i)) {
            Some(p) => p.clamp(v),
            None => f32::from(u8::from(chip::auto::quantise(v, 0, 1) != 0)),
        }
    }

    /// Device `id` left `owner`'s chain: its envelopes and lanes go with it
    /// (device-chain spec §6: in the same undo step as the removal, so the
    /// caller makes both one edit). Whether anything went.
    pub fn device_gone(&mut self, owner: AutoOwner, id: u32) -> bool {
        let mine = |o: &AutoOwner, k: &str| *o == owner && params::DeviceParamId::parse(k).is_some_and(|p| p.device == id);
        let n = (self.envs.len(), self.overridden.len());
        self.envs.retain(|(o, k), _| !mine(o, k));
        self.overridden.retain(|(o, k)| !mine(o, k));
        let mut lanes = false;
        if let Some(shown) = self.shown.get_mut(&owner) {
            let before = shown.len();
            shown.retain(|k| !mine(&owner, k));
            lanes = shown.len() != before;
        }
        if self.by_default.get(&owner).is_some_and(|k| mine(&owner, k)) {
            self.by_default.remove(&owner);
        }
        lanes || n != (self.envs.len(), self.overridden.len())
    }

    /// Device `id` moved from `from`'s chain to `to`'s, where it is `new_id`
    /// (`Arrangement::move_device`'s answer): its envelopes, overrides and
    /// shown lanes follow it (a reorder in one chain keeps its id: nothing
    /// to do).
    pub fn device_moved(&mut self, from: AutoOwner, id: u32, to: AutoOwner, new_id: u32) {
        if from == to && id == new_id {
            return;
        }
        let re = |k: &str| params::DeviceParamId::parse(k).filter(|p| p.device == id).map(|p| params::DeviceParamId { device: new_id, ..p }.id().to_string());
        let keys: Vec<AutoKey> = self.envs.keys().filter(|(o, k)| *o == from && re(k).is_some()).cloned().collect();
        for k in keys {
            if let (Some(e), Some(nk)) = (self.envs.remove(&k), re(&k.1)) {
                if self.overridden.remove(&k) {
                    self.overridden.insert((to, nk.clone()));
                }
                self.envs.insert((to, nk), e);
            }
        }
        let moved: Vec<String> = self.shown.get(&from).map(|s| s.iter().filter_map(|k| re(k)).collect()).unwrap_or_default();
        if let Some(s) = self.shown.get_mut(&from) {
            s.retain(|k| re(k).is_none());
        }
        if !moved.is_empty() {
            self.shown.entry(to).or_default().extend(moved);
        }
        if self.by_default.get(&from).is_some_and(|k| re(k).is_some()) {
            self.by_default.remove(&from);
        }
    }

    /// Where track `lane` plays under target `t`: its console channel, unless
    /// its own fields, its devices or its automation make it a studio track.
    /// Phase A spec K-08 and K-06: a pan envelope that leaves the centre, or
    /// Unison above 1 or Drift above 0, is a studio feature, as the same pan
    /// knob or dial is (`Lane::console_by_fields`); the track plays as a
    /// studio track, where the envelope is heard, and the checker marks it.
    /// K-07 (device-chain spec §5): an audio effect that is on, too: the
    /// console has no audio path, so the track plays as a studio track (its
    /// own chip voices, its chain, the mixer), which is how the editor can
    /// play it at all; the checker marks the effect. A device that is off is
    /// like a temporary delete (manual 23.2.1): the track stays on its
    /// channel.
    pub fn console(&self, lane: &Lane, t: crate::state::Target) -> Option<usize> {
        lane.console_by_fields(t).filter(|_| !has_audio_effect(lane) && self.studio_feature(lane.id, lane.voice).is_none())
    }

    /// The studio feature track `id`'s automation plays, if any (the engine's
    /// own envelopes: not an overridden one). Between two points an envelope
    /// never leaves their values, so the points are enough. Drift counts only
    /// where the track has it (`params::has_drift`: not the noise or the DPCM,
    /// T81). No allocation.
    #[cold]
    #[inline(never)]
    pub fn studio_feature(&self, id: u32, kind: chip::voice::VoiceKind) -> Option<&'static str> {
        use engine::studio::{DRIFT_MAX, PAN_MAX, UNISON_MAX};
        let owner = AutoOwner::Track(id);
        for ((o, pid), e) in self.envs.range((owner, String::new())..) {
            if *o != owner {
                break;
            }
            let any = |f: &dyn Fn(f32) -> bool| e.points.iter().any(|p| f(p.v));
            let what = match pid.as_str() {
                "track.pan" if any(&|v| chip::auto::quantise(v, -(PAN_MAX as i32), PAN_MAX as i32) != 0) => "pan automation",
                "voice.unison" if any(&|v| chip::auto::quantise(v, 1, UNISON_MAX as i32) > 1) => "Unison automation",
                "voice.drift" if crate::params::has_drift(kind) && any(&|v| chip::auto::quantise(v, 0, DRIFT_MAX as i32) > 0) => "Drift automation",
                _ => continue,
            };
            if !self.overridden.iter().any(|(oo, i)| *oo == owner && i == pid) {
                return Some(what);
            }
        }
        None
    }

    /// The Main gain's envelope for the engine (dB), unless overridden.
    pub fn engine_main(&self) -> Vec<AutoPoint> {
        let k = (AutoOwner::Main, "main.gain".to_string());
        match self.get(&k) {
            Some(e) if !self.overridden.contains(&k) => to_auto(&e.points),
            _ => Vec::new(),
        }
    }

    /// A hash of what the engine hears (envelopes and overrides): the song
    /// snapshot is rebuilt when it changes.
    pub fn content_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for ((o, id), e) in &self.envs {
            (o, id, e.points.len()).hash(&mut h);
            // Not SipHash per point: it runs on every arrangement change.
            e.points_hash().hash(&mut h);
        }
        self.overridden.hash(&mut h);
        h.finish()
    }

    /// The lanes track `l` shows in Automation Mode, in order: the project's,
    /// or else its default lane; only parameters it has now (its devices'
    /// among them). No allocation.
    pub fn lanes_of<'a>(&'a self, l: &'a Lane) -> impl Iterator<Item = &'a String> + use<'a> {
        let (owner, kind, channel) = (AutoOwner::Track(l.id), l.voice, l.channel.is_some());
        let valid = move |id: &&String| valid_for(id, kind, channel) || params::device_param(&l.devices, id).is_some();
        let shown = self.shown.get(&owner).map_or(&[][..], Vec::as_slice);
        let list = if shown.iter().any(|id| valid(&id)) { shown } else { self.by_default.get(&owner).map_or(&[][..], std::slice::from_ref) };
        list.iter().filter(valid)
    }

    /// The lanes Main shows in Automation Mode (as `lanes_of`). Its devices'
    /// lanes by their ids' form (an audio effect's): Main's chain isn't
    /// reachable from here, and a removed device takes its lanes with it
    /// (`device_gone`); the views skip a lane whose device is gone
    /// (`views::autolanes::main_lanes`).
    pub fn main_lanes(&self) -> impl Iterator<Item = &String> {
        let valid = |id: &&String| id.as_str() == "main.gain" || id.as_str() == crate::tempo::ID || params::DeviceParamId::parse(id).is_some_and(|p| !p.kind.is_midi());
        let shown = self.shown.get(&AutoOwner::Main).map_or(&[][..], Vec::as_slice);
        let list = if shown.iter().any(|id| valid(&id)) { shown } else { self.by_default.get(&AutoOwner::Main).map_or(&[][..], std::slice::from_ref) };
        list.iter().filter(valid)
    }

    /// Automation Mode's first look: a track showing no lane gets one, its
    /// first automated parameter, else its first parameter (the fader on a
    /// studio track, a channel control on a channel track). Main too (the
    /// reference: every track, Main's among them, has its main lane; manual
    /// 26.5.2). View state: the saved lanes (`shown`) stay as they are.
    pub fn default_lanes(&mut self, lanes: &[Lane]) {
        let tracks = lanes.iter().filter(|l| self.lanes_of(l).next().is_none()).map(|l| AutoOwner::Track(l.id));
        let main = self.main_lanes().next().is_none().then_some(AutoOwner::Main);
        let owners: Vec<AutoOwner> = tracks.chain(main).collect();
        for owner in owners {
            let reg = registry_for(lanes, owner).unwrap_or_default();
            let first = self.envs.iter().filter(|((o, _), e)| *o == owner && !e.is_empty()).map(|((_, id), _)| id.as_str()).find(|id| reg.iter().any(|p| p.id == *id));
            if let Some(first) = first.or_else(|| reg.first().map(|p| p.id)).map(str::to_string) {
                self.by_default.insert(owner, first);
            }
        }
    }

    /// Every point of every envelope (perf and tests).
    pub fn point_count(&self) -> usize {
        self.envs.values().map(|e| e.len()).sum()
    }
}

/// Automation Mode and the lane commands (the lane headers and the chooser).
/// Shown lanes are saved, not undoable.
impl crate::state::Arrangement {
    /// Automation Mode (A) on or off.
    pub fn set_auto_mode(&mut self, on: bool) {
        self.auto_mode = on;
        if on {
            self.automation.default_lanes(&self.lanes);
        }
    }

    /// The chooser of track `i`'s lane `k` picks the registry's parameter
    /// `n` (one another lane shows: the two swap places).
    pub fn auto_lane_choose(&mut self, i: usize, k: usize, n: usize) {
        self.edit_auto_lanes(i, |reg, shown| {
            let Some(p) = reg.get(n) else { return };
            let id = p.id.to_string();
            if let Some(j) = shown.iter().position(|x| *x == id) {
                let last = shown.len() - 1;
                shown.swap(j, k.min(last));
            } else if k < shown.len() {
                shown[k] = id;
            } else {
                shown.push(id);
            }
        });
    }

    /// Another lane under track `i`: the first parameter not shown.
    pub fn auto_lane_add(&mut self, i: usize) {
        self.edit_auto_lanes(i, |reg, shown| {
            if let Some(p) = reg.iter().find(|p| !shown.iter().any(|x| x == p.id)) {
                shown.push(p.id.to_string());
            }
        });
    }

    /// Hides track `i`'s lane `k` (its automation stays).
    pub fn auto_lane_remove(&mut self, i: usize, k: usize) {
        self.edit_auto_lanes(i, |_, shown| {
            if k < shown.len() {
                shown.remove(k);
            }
        });
    }

    /// Track `i` shows only the parameters `ids` (those it has now).
    pub fn auto_lanes_only(&mut self, i: usize, ids: Vec<String>) {
        self.edit_auto_lanes(i, |reg, shown| *shown = ids.into_iter().filter(|id| reg.iter().any(|p| p.id == id.as_str())).collect());
    }

    /// `f` edits the lanes track `i` shows (given its registry). If it changed
    /// them, they are the project's from here on.
    fn edit_auto_lanes(&mut self, i: usize, f: impl FnOnce(&[Param], &mut Vec<String>)) {
        let Some(owner) = row_owner(&self.lanes, i) else { return };
        let reg = registry_in(self, owner).unwrap_or_default();
        let before: Vec<String> = match self.lanes.get(i) {
            Some(l) => self.automation.lanes_of(l).cloned().collect(),
            None => self.automation.main_lanes().cloned().collect(),
        };
        let mut now = before.clone();
        f(&reg, &mut now);
        if now == before {
            return;
        }
        let au = &mut self.automation;
        au.by_default.remove(&owner);
        if now.is_empty() && au.shown.get(&owner).is_none_or(Vec::is_empty) {
            au.hides = au.hides.wrapping_add(1);
        }
        au.shown.insert(owner, now);
    }
}

/// The owner of row `i`'s lanes (`usize::MAX`: Main).
pub fn row_owner(lanes: &[Lane], i: usize) -> Option<AutoOwner> {
    if i == usize::MAX {
        return Some(AutoOwner::Main);
    }
    lanes.get(i).map(|l| AutoOwner::Track(l.id))
}

/// The registry id of a channel control.
pub fn chip_param_id(p: ParamId) -> &'static str {
    match p {
        ParamId::Duty => "chip.duty",
        ParamId::Volume => "chip.volume",
        ParamId::Envelope => "chip.envelope",
        ParamId::Sweep => "chip.sweep",
        ParamId::SweepRate => "chip.sweep_rate",
        ParamId::NoiseMode => "chip.noise_mode",
        ParamId::NoisePeriod => "chip.noise_period",
        ParamId::Sample => "chip.sample",
        ParamId::Rate => "chip.rate",
        ParamId::Loop => "chip.loop",
    }
}

/// The automated-control marker's state: `None` (no automation), or
/// whether it is overridden.
pub fn mark(a: &crate::state::Arrangement, owner: AutoOwner, id: &str) -> Option<bool> {
    // No envelopes (most songs): no key built (rows ask on every draw).
    if a.automation.envs.is_empty() {
        return None;
    }
    let k = (owner, id.to_string());
    a.automation.get(&k).map(|_| a.automation.overridden.contains(&k))
}

/// Draws the marker: a small white dot (grey while overridden) centred at
/// `c` (device px). The reference's LED is red; ours is neither red nor lime.
pub fn draw_mark(canvas: &vizia::vg::Canvas, c: (f32, f32), s: f32, overridden: bool) {
    let col = if overridden { crate::theme::tokens::AUTO_OVERRIDDEN } else { crate::theme::tokens::AUTO_MARK };
    canvas.draw_circle(c, crate::theme::tokens::AUTO_MARK_D * 0.5 * s, &crate::views::gfx::fill(col));
}

/// Whether a track of `kind` (on a channel or not) has parameter `id`: the
/// registry's rule without building it (no allocation: the arrangement asks
/// for every row on every frame in Automation Mode). Kept equal to
/// `params::registry` by `valid_for_matches_the_registry`.
pub fn valid_for(id: &str, kind: chip::voice::VoiceKind, channel: bool) -> bool {
    use chip::voice::VoiceKind as K;
    match id {
        "track.gain" | "track.active" => !channel,
        "track.pan" | "voice.unison" | "voice.detune" => true,
        "voice.drift" => crate::params::has_drift(kind),
        "macro.arpeggio" | "macro.pitch" | "macro.vibrato" => true,
        "macro.volume" => kind != K::Triangle,
        "macro.gate" => kind == K::Triangle,
        "macro.duty" => matches!(kind, K::Pulse | K::Vrc6Pulse | K::Noise),
        id if id.starts_with("chip.") => target_of(id, kind).is_some(),
        _ => false,
    }
}

/// The parameters a track on the console never hears: its studio features
/// (K-08, K-06). An envelope of one that leaves its neutral value moves the
/// track off the console (`Automation::console`).
pub fn studio_only(id: &str) -> bool {
    matches!(id, "track.pan" | "voice.unison" | "voice.detune" | "voice.drift")
}

/// An owner's registry (`None`: a track that doesn't exist): a track's own
/// parameters, then its devices' in signal order (DC9). Main's devices
/// aren't in `lanes`: [`registry_in`] has them.
pub fn registry_for(lanes: &[Lane], owner: AutoOwner) -> Option<Vec<Param>> {
    match owner {
        AutoOwner::Main => Some(params::registry(Owner::Main)),
        AutoOwner::Track(id) => {
            let l = lanes.iter().find(|l| l.id == id)?;
            let mut v = params::registry(Owner::Track { kind: l.voice, channel: l.channel.is_some() });
            v.extend(params::chain_params(&l.devices));
            Some(v)
        }
    }
}

/// An owner's whole registry: [`registry_for`], and Main's devices after
/// Main's own parameters (the lane chooser and its commands read this).
pub fn registry_in(a: &crate::state::Arrangement, owner: AutoOwner) -> Option<Vec<Param>> {
    let mut v = registry_for(&a.lanes, owner)?;
    if owner == AutoOwner::Main {
        v.extend(params::chain_params(&a.main_devices));
    }
    Some(v)
}

/// Whether an audio effect of track `l` is on (K-07: it plays as a studio
/// track).
pub fn has_audio_effect(l: &Lane) -> bool {
    l.devices.audio.iter().any(|d| d.on)
}

/// The engine target of an audio effect's parameter `id` in `chain`: `None`
/// for any other id, a device the chain doesn't have, or a MIDI effect's.
fn fx_target(chain: &crate::devices::Chain, id: &str) -> Option<AutoTarget> {
    let (_, d) = params::device_param(chain, id)?;
    if d.kind.is_midi() {
        return None;
    }
    target_of(id, chip::voice::VoiceKind::Pulse)
}

/// The engine target of a registry id on a track of `kind`. A device's
/// parameter (DC9) names its device: `FxParam { device, param }` with the
/// index into the kind's table (the engine's `FxKind::params()` follows it,
/// index for index: DC2), and `FxActive` for Device On, whatever the track;
/// a MIDI effect's names its device the same way, though the engine never
/// gets one (`Automation::engine_track`).
pub fn target_of(id: &str, kind: chip::voice::VoiceKind) -> Option<AutoTarget> {
    if let Some(p) = params::DeviceParamId::parse(id) {
        return Some(match p.param {
            Some(i) => AutoTarget::FxParam { device: p.device, param: i as u8 },
            None => AutoTarget::FxActive { device: p.device },
        });
    }
    let chip_param = |p: ParamId| ParamId::for_lane(kind.lane()).contains(&p).then_some(AutoTarget::Chip(p));
    Some(match id {
        "track.gain" => AutoTarget::Gain,
        "track.pan" => AutoTarget::Pan,
        "track.active" => AutoTarget::Active,
        "chip.duty" => return chip_param(ParamId::Duty),
        "chip.volume" => return chip_param(ParamId::Volume),
        "chip.envelope" => return chip_param(ParamId::Envelope),
        "chip.sweep" => return chip_param(ParamId::Sweep),
        "chip.sweep_rate" => return chip_param(ParamId::SweepRate),
        "chip.noise_mode" => return chip_param(ParamId::NoiseMode),
        "chip.noise_period" => return chip_param(ParamId::NoisePeriod),
        "chip.sample" => return chip_param(ParamId::Sample),
        "chip.rate" => return chip_param(ParamId::Rate),
        "chip.loop" => return chip_param(ParamId::Loop),
        "macro.volume" => AutoTarget::MacroVolume,
        "macro.arpeggio" => AutoTarget::MacroArp,
        "macro.pitch" => AutoTarget::MacroPitch,
        "macro.vibrato" => AutoTarget::MacroVibrato,
        "macro.duty" => AutoTarget::MacroDuty,
        "macro.gate" => AutoTarget::MacroGate,
        "voice.unison" => AutoTarget::Unison,
        "voice.detune" => AutoTarget::Detune,
        "voice.drift" => AutoTarget::Drift,
        "main.gain" => AutoTarget::MainGain,
        crate::tempo::ID => AutoTarget::Tempo,
        _ => return None,
    })
}

/// A parameter's value as a 0 … 1 position in its lane (the fader in dB
/// from the floor).
pub fn norm(p: &Param, v: f32) -> f32 {
    let lo = if p.min.is_finite() { p.min } else { DB_FLOOR };
    ((v - lo) / (p.max - lo).max(1e-6)).clamp(0.0, 1.0)
}

/// The inverse of `norm`; stepped parameters snap to their steps.
pub fn denorm(p: &Param, x: f32) -> f32 {
    let lo = if p.min.is_finite() { p.min } else { DB_FLOOR };
    let v = lo + x.clamp(0.0, 1.0) * (p.max - lo);
    if p.stepped {
        v.round()
    } else {
        v
    }
}

/// How the lane draws a value that plays: locked tracks' parameters are
/// quantised per frame, so their lanes show the steps the chip plays.
pub fn quantised(p: &Param, v: f32) -> f32 {
    if p.stepped {
        chip::auto::quantise(v, p.min as i32, p.max as i32) as f32
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(p: &[(u32, f32)]) -> Envelope {
        Envelope::new(p.iter().map(|&(t, v)| Pt::new(t, v)).collect())
    }

    fn ticks(e: &Envelope) -> Vec<(u32, f32)> {
        e.points.iter().map(|p| (p.t, p.v)).collect()
    }

    /// Left of the first breakpoint, right of the last, and with fewer than
    /// two, there is no segment (and no panic with overflow checks on).
    #[test]
    fn segment_at_outside_the_breakpoints_is_none() {
        let e = env(&[(480, 0.0), (960, 10.0)]);
        assert_eq!(e.segment_at(-1.0), None);
        assert_eq!(e.segment_at(0.0), None);
        assert_eq!(e.segment_at(479.9), None);
        assert_eq!(e.segment_at(480.0), Some(0));
        assert_eq!(e.segment_at(959.9), Some(0));
        assert_eq!(e.segment_at(960.0), None);
        assert_eq!(env(&[]).segment_at(0.0), None);
        assert_eq!(env(&[(480, 1.0)]).segment_at(0.0), None);
        assert_eq!(env(&[(480, 1.0)]).segment_at(500.0), None);
    }

    /// AU-01: add, move, delete and curve breakpoints.
    #[test]
    fn au01_add_move_delete_and_curve() {
        let mut e = env(&[(0, 0.0), (960, 10.0)]);
        let i = e.add(480, 2.0);
        assert_eq!(i, 1);
        assert_eq!(e.value_at(480.0), Some(2.0));
        // A point never passes its neighbours.
        assert_eq!(e.move_to(1, 5000, 4.0), (960, 4.0));
        assert_eq!(e.move_to(1, 700, 6.0), (700, 6.0));
        assert_eq!(e.value_at(700.0), Some(6.0));
        // Curve: the segment from point 0 bends; the ends stay.
        let straight = e.value_at(350.0).unwrap();
        e.set_curve(0, 0.8);
        let bent = e.value_at(350.0).unwrap();
        assert!(bent > straight + 1.0, "{straight} -> {bent}");
        assert_eq!(e.value_at(700.0), Some(6.0));
        assert_eq!(e.segment_at(350.0), Some(0));
        // Delete: the neighbours join.
        e.delete(1);
        assert_eq!(ticks(&e), vec![(0, 0.0), (960, 10.0)]);
    }

    /// AU-02: Draw Mode draws flat steps at the grid; outside is kept.
    #[test]
    fn au02_draw_mode_draws_steps_at_the_grid() {
        let mut e = env(&[(0, 0.0), (3840, 0.0)]);
        e.draw_steps(500, 1400, 240, |t| (t / 240) as f32);
        // Cells 480..720 (2), 720..960 (3), … 1200..1440 (5).
        for (t, want) in [(500.0, 2.0), (719.0, 2.0), (720.0, 3.0), (1300.0, 5.0)] {
            assert_eq!(e.value_at(t), Some(want), "at {t}");
        }
        assert_eq!(e.value_at(100.0), Some(0.0), "before: kept");
        assert_eq!(e.value_at(3000.0), Some(0.0), "after: kept");
    }

    /// AU-02/AU-03: drawing and pasting never change the envelope outside.
    #[test]
    fn au03_paste_and_draw_keep_the_outside() {
        // A peak inside the replaced range: the ramps outside it must not move.
        let before = env(&[(0, 0.0), (100, 1.0), (200, 0.0)]);
        let mut e = before.clone();
        e.paste(90, 20, &[Pt::new(0, 0.5), Pt::new(20, 0.5)]);
        for t in [0, 45, 89, 111, 150, 200] {
            let (a, b) = (before.value_at(t as f64).unwrap(), e.value_at(t as f64).unwrap());
            assert!((a - b).abs() < 1e-4, "paste changed tick {t}: {a} -> {b}");
        }
        let mut e = before.clone();
        e.draw_steps(90, 91, 10, |_| 0.5);
        for t in [0, 45, 89, 101, 150, 200] {
            let (a, b) = (before.value_at(t as f64).unwrap(), e.value_at(t as f64).unwrap());
            assert!((a - b).abs() < 1e-4, "draw changed tick {t}: {a} -> {b}");
        }
        // The whole envelope replaced: its end values still hold outside.
        let mut e = env(&[(100, 1.0)]);
        e.paste(50, 100, &[Pt::new(0, 0.5), Pt::new(100, 0.5)]);
        assert_eq!((e.value_at(0.0), e.value_at(400.0)), (Some(1.0), Some(1.0)));
    }

    #[test]
    fn points_hash_sees_every_field_and_position() {
        let base: Vec<Pt> = (0..11).map(|i| Pt::new(i * 10, i as f32)).collect();
        let h = Envelope { points: base.clone() }.points_hash();
        for i in 0..base.len() {
            for f in 0..3 {
                let mut q = base.clone();
                match f {
                    0 => q[i].t += 1,
                    1 => q[i].v += 0.25,
                    _ => q[i].c = 0.5,
                }
                assert_ne!(Envelope { points: q }.points_hash(), h, "point {i} field {f}");
            }
            for j in 0..i {
                let mut q = base.clone();
                q.swap(i, j);
                assert_ne!(Envelope { points: q }.points_hash(), h, "order {i} {j}");
            }
        }
        assert_ne!(Envelope { points: base[..10].to_vec() }.points_hash(), h);
    }

    /// Not a gate: prints the per-edit costs (`--ignored --nocapture`, release).
    #[test]
    #[ignore]
    fn bench_edit_costs() {
        let e0 = Envelope::new((0..2141).map(|i| Pt::new(i * 100, (i % 7) as f32)).collect());
        let t = std::time::Instant::now();
        let mut x = 0;
        for _ in 0..2000 {
            x ^= std::hint::black_box(&e0).points_hash();
        }
        println!("points_hash {:.2} us ({x:x})", t.elapsed().as_secs_f64() * 1e6 / 2000.0);
        let mut e = e0.clone();
        let t = std::time::Instant::now();
        for i in 0..2000u32 {
            std::hint::black_box(&mut e).draw_steps(100_000 + i % 400 * 10, 100_001 + i % 400 * 10, 240, |_| (i % 5) as f32);
        }
        println!("draw_steps {:.2} us ({} points)", t.elapsed().as_secs_f64() * 1e6 / 2000.0, e.len());
    }

    /// AU-03: a time selection's envelope copies, pastes and deletes.
    #[test]
    fn au03_time_selection_copy_paste_delete() {
        let mut e = env(&[(0, 0.0), (960, 8.0), (1920, 0.0), (3840, 0.0)]);
        let clip = e.copy_range(480, 1440);
        assert_eq!(clip.first().map(|p| (p.t, p.v)), Some((0, 4.0)));
        assert_eq!(clip.last().map(|p| (p.t, p.v)), Some((960, 4.0)));
        e.paste(2400, 960, &clip);
        assert_eq!(e.value_at(2400.0 + 480.0), Some(8.0), "the peak pasted");
        assert_eq!(e.value_at(3600.0), Some(0.0), "after the paste: kept");
        e.delete_range(480, 1440);
        assert_eq!(e.value_at(960.0), Some(4.0), "straight between the edges");
        assert_eq!(e.value_at(300.0), Some(2.5), "before: kept");
    }

    /// AU-04: a moved clip carries its automation (Lock Envelopes off), and
    /// to another track; a time-selection move does the same.
    #[test]
    fn au04_clips_carry_their_automation() {
        let k = (AutoOwner::Track(1), "chip.volume".to_string());
        let mut a = Automation::default();
        *a.edit(&k) = env(&[(0, 15.0), (960, 15.0), (1440, 3.0), (1920, 15.0)]);
        a.carry(AutoOwner::Track(1), AutoOwner::Track(1), 960, 960, 3840);
        let e = a.get(&k).unwrap();
        assert_eq!(e.value_at(960.0 + 3840.0 + 480.0), Some(3.0), "the dip moved with the clip");
        assert_eq!(e.value_at(1440.0), Some(15.0), "and left its old place");
        // Onto another track.
        a.carry(AutoOwner::Track(1), AutoOwner::Track(2), 4800, 960, -4800);
        let e2 = a.get(&(AutoOwner::Track(2), "chip.volume".into())).unwrap();
        assert_eq!(e2.value_at(480.0), Some(3.0));
    }

    /// AU-06: override and Re-Enable: an overridden envelope stays in the
    /// document but doesn't reach the engine until Re-Enable.
    #[test]
    fn au06_override_and_re_enable() {
        let mut lane = crate::state::Lane::studio(5, chip::voice::VoiceKind::Pulse, "T".into(), crate::theme::tokens::Rgba::hex(0x4FA8E0));
        lane.channel = None;
        let k = (AutoOwner::Track(5), "track.gain".to_string());
        let mut a = Automation::default();
        *a.edit(&k) = env(&[(0, 0.0), (960, -12.0)]);
        assert_eq!(a.engine_track(&lane, crate::state::Target::FamicomVrc6).0.len(), 1);
        assert!(a.override_key(&k));
        assert_eq!(a.engine_track(&lane, crate::state::Target::FamicomVrc6).0.len(), 0, "overridden: the manual value plays");
        assert!(a.get(&k).is_some(), "the envelope is kept");
        assert!(a.re_enable());
        assert_eq!(a.engine_track(&lane, crate::state::Target::FamicomVrc6).0.len(), 1);
        assert!(!a.override_key(&(AutoOwner::Track(5), "track.pan".into())), "nothing to override without an envelope");
    }

    /// AU-08 (T58b, phase A spec K-08): a channel track has no fader or
    /// track-switch lane (the envelope is kept, unheard), nor a lane for a
    /// parameter its channel lacks; it has a pan lane, unheard on the console.
    #[test]
    fn au08_channel_tracks_have_no_fader_lane() {
        use chip::voice::VoiceKind;
        let mut lane = crate::state::Lane::studio(3, VoiceKind::Triangle, "T".into(), crate::theme::tokens::Rgba::hex(0x4FA8E0));
        let mut a = Automation::default();
        *a.edit(&(AutoOwner::Track(3), "track.gain".into())) = env(&[(0, -6.0)]);
        *a.edit(&(AutoOwner::Track(3), "macro.gate".into())) = env(&[(0, 1.0)]);
        *a.edit(&(AutoOwner::Track(3), "track.pan".into())) = env(&[(0, 0.0)]);
        lane.channel = None;
        assert_eq!(a.engine_track(&lane, crate::state::Target::FamicomVrc6).0.len(), 3, "studio: fader, pan and gate");
        lane.channel = Some(chip::driver::LANE_TRI);
        assert_eq!(a.console(&lane, crate::state::Target::FamicomVrc6), Some(chip::driver::LANE_TRI), "a centred pan envelope keeps it on the console");
        let (envs, _) = a.engine_track(&lane, crate::state::Target::FamicomVrc6);
        assert_eq!(envs.len(), 1, "on the console: the gate only");
        assert_eq!(envs[0].target, AutoTarget::MacroGate);
        let lanes = vec![lane];
        assert!(Automation::param_of(&lanes, AutoOwner::Track(3), "track.gain").is_none());
        assert!(Automation::param_of(&lanes, AutoOwner::Track(3), "track.active").is_none());
        assert!(Automation::param_of(&lanes, AutoOwner::Track(3), "track.pan").is_some(), "pan: a lane (K-08)");
        assert!(Automation::param_of(&lanes, AutoOwner::Track(3), "chip.duty").is_none(), "the triangle has no duty");
        assert!(Automation::param_of(&lanes, AutoOwner::Track(3), "macro.volume").is_none(), "nor a volume");
        assert!(a.has(AutoOwner::Track(3), "track.gain"), "kept");
    }

    /// T58b (phase A spec K-08, K-06): an envelope that takes a channel
    /// track's pan off centre, or its Unison above 1, or its Drift above 0,
    /// plays it as a studio track, where the envelope is heard; overridden,
    /// the track's own value decides again. A studio feature of the track's
    /// own (static pan) still counts with no automation.
    #[test]
    fn studio_automation_moves_a_channel_track_off_the_console() {
        use crate::state::Target;
        use chip::voice::VoiceKind;
        let t = Target::FamicomVrc6;
        let mut lane = crate::state::Lane::studio(4, VoiceKind::Pulse, "P".into(), crate::theme::tokens::Rgba::hex(0x4FA8E0));
        lane.channel = Some(chip::driver::LANE_P1);
        for (id, pts) in [("track.pan", [(0, 0.0), (960, 30.0)]), ("voice.unison", [(0, 1.0), (960, 2.0)]), ("voice.drift", [(0, 0.0), (960, 3.0)])] {
            let mut a = Automation::default();
            let k = (AutoOwner::Track(4), id.to_string());
            *a.edit(&k) = env(&[pts[0]]);
            assert_eq!(a.console(&lane, t), Some(chip::driver::LANE_P1), "{id} at its neutral value: on the console");
            assert!(a.engine_track(&lane, t).0.is_empty(), "{id}: not heard on the console");
            *a.edit(&k) = env(&pts);
            assert!(a.studio_feature(4, chip::voice::VoiceKind::Pulse).is_some(), "{id}");
            assert_eq!(a.console(&lane, t), None, "{id}: a studio track");
            assert_eq!(a.engine_track(&lane, t).0.len(), 1, "{id}: heard as a studio track");
            assert!(a.override_key(&k));
            assert_eq!(a.console(&lane, t), Some(chip::driver::LANE_P1), "{id} overridden: the track's own value decides");
        }
        // Detune alone is no studio feature (as the dial: `Lane::studio_feature`).
        let mut a = Automation::default();
        *a.edit(&(AutoOwner::Track(4), "voice.detune".into())) = env(&[(0, 20.0)]);
        assert_eq!(a.console(&lane, t), Some(chip::driver::LANE_P1));
        // Another track's envelope changes nothing.
        *a.edit(&(AutoOwner::Track(5), "track.pan".into())) = env(&[(0, 50.0)]);
        assert_eq!(a.console(&lane, t), Some(chip::driver::LANE_P1));
        lane.pan = 10;
        assert_eq!(a.console(&lane, t), None, "the pan knob alone, as before");
    }

    /// T81: Drift is not valid on the noise or the DPCM (T73: it does
    /// nothing there), so a Drift envelope there (kept from a file, or from
    /// the track's old voice) must not take a console track off its channel.
    #[test]
    fn a_drift_envelope_on_the_noise_or_the_dpcm_is_no_studio_feature() {
        use crate::state::Target;
        use chip::voice::VoiceKind;
        let t = Target::FamicomVrc6;
        for (kind, ch, drift_counts) in [(VoiceKind::Noise, chip::driver::LANE_NOISE, false), (VoiceKind::Dpcm, chip::driver::LANE_DMC, false), (VoiceKind::Pulse, chip::driver::LANE_P1, true)] {
            let mut lane = crate::state::Lane::studio(4, kind, "L".into(), crate::theme::tokens::Rgba::hex(0x4FA8E0));
            lane.channel = Some(ch);
            let mut a = Automation::default();
            *a.edit(&(AutoOwner::Track(4), "voice.drift".into())) = env(&[(0, 0.0), (960, 3.0)]);
            assert_eq!(a.studio_feature(4, kind).is_some(), drift_counts, "{kind:?} envelope");
            assert_eq!(a.console(&lane, t), if drift_counts { None } else { Some(ch) }, "{kind:?}: where it plays");
            // The track's own field: the same.
            lane.unison.drift = 3;
            assert_eq!(lane.studio_feature().is_some(), drift_counts, "{kind:?} field");
            assert_eq!(Automation::default().console(&lane, t), if drift_counts { None } else { Some(ch) }, "{kind:?}: where it plays by its field");
        }
    }

    #[test]
    fn valid_for_matches_the_registry() {
        let ids = [
            "track.gain", "track.pan", "track.active", "chip.duty", "chip.volume", "chip.envelope", "chip.sweep", "chip.sweep_rate", "chip.noise_mode", "chip.noise_period", "chip.sample", "chip.rate", "chip.loop",
            "macro.volume", "macro.arpeggio", "macro.pitch", "macro.vibrato", "macro.duty", "macro.gate", "voice.unison", "voice.detune", "voice.drift", "main.gain",
        ];
        for kind in chip::voice::VoiceKind::ALL {
            for channel in [false, true] {
                let reg = params::registry(Owner::Track { kind, channel });
                for id in ids {
                    assert_eq!(valid_for(id, kind, channel), reg.iter().any(|p| p.id == id), "{kind:?} channel {channel} {id}");
                }
            }
        }
    }

    #[test]
    fn norm_and_denorm_round_trip_and_snap() {
        let reg = params::registry(Owner::Track { kind: chip::voice::VoiceKind::Pulse, channel: true });
        let duty = reg.iter().find(|p| p.id == "chip.duty").unwrap();
        assert_eq!(denorm(duty, norm(duty, 2.0)), 2.0);
        assert_eq!(denorm(duty, 0.4), 1.0, "snaps to a step");
        let gain = &params::registry(Owner::Main)[0];
        assert_eq!(norm(gain, f32::NEG_INFINITY), 0.0);
        assert_eq!(denorm(gain, 0.0), DB_FLOOR);
    }
}
