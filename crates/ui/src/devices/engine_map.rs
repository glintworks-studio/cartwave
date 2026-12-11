//! The UI's audio-effect chains → the engine's (DC3, on DC2's interface; the
//! device-chain spec §4).
//!
//! In Live an audio effect sits after the instrument, a device switched off
//! passes the signal through (manual ch. 23), and Main's effects act on the
//! whole mix. The engine (DC2) runs a studio track's chain in the track's own
//! buffer and Main's after the mix; everything it needs is built here, on
//! the UI thread, and handed over whole by command:
//! - a **structure** change (a device added, removed, moved, or a new
//!   sample rate) builds a whole new chain: `Command::TrackFx` for a studio
//!   track, `Command::MainFx` for Main. Devices that stay (same id and kind)
//!   keep their controls here and their state in the engine;
//! - a **live** edit (on/off, a parameter) writes the device's
//!   [`DeviceCtl`] (atomics), with no command.
//!
//! Console (locked) tracks have no engine chain (DC2): an audio effect on one
//! is K-07's, left out on the NES side, where the part plays dry on its
//! channel (owner, d-2026-12-10-39 (2)); on the Studio side it is a studio
//! track and gets its chain here.
//!
//! [`FxSync`] remembers what the engine has and sends only the difference;
//! the app runs it once per pump tick after the rack. A parameter's value
//! goes over in the device's own units, index for index: the engine's
//! effects define their `FxKind::params()` to match the UI's tables
//! (`devices/<effect>.rs`, DC10-DC13).

use super::{AudioEffect, Chain, Device, Kind, MAX_PARAMS};
use crate::state::{Arrangement, Target};
use engine::{Command, DeviceCtl, FxKind};
use std::sync::Arc;

/// The engine's kind for an audio effect.
pub fn fx_kind(e: AudioEffect) -> FxKind {
    match e {
        AudioEffect::Compressor => FxKind::Compressor,
        AudioEffect::Limiter => FxKind::Limiter,
        AudioEffect::Delay => FxKind::Delay,
        AudioEffect::Reverb => FxKind::Reverb,
    }
}

/// One device as the engine has it: its id and kind, its controls, and the
/// switch and values last written to them.
#[derive(Clone, Debug)]
pub struct Sent {
    pub id: u32,
    pub kind: FxKind,
    pub ctl: Arc<DeviceCtl>,
    on: bool,
    values: [f32; MAX_PARAMS],
}

impl Sent {
    fn new(d: &Device, kind: FxKind) -> Self {
        Self { id: d.id, kind, ctl: Arc::new(DeviceCtl::with(d.on, d.values)), on: d.on, values: d.values }
    }

    /// Writes `d`'s switch and changed values to the controls.
    fn update(&mut self, d: &Device) {
        if d.on != self.on {
            self.ctl.set_on(d.on);
            self.on = d.on;
        }
        for (i, (&v, old)) in d.values.iter().zip(self.values.iter_mut()).enumerate() {
            if v.to_bits() != old.to_bits() {
                self.ctl.set_param(i, v);
                *old = v;
            }
        }
    }
}

/// A chain's audio effects as the engine runs them, in order.
fn audio(c: &Chain) -> impl Iterator<Item = (&Device, FxKind)> {
    c.audio.iter().filter_map(|d| match d.kind {
        Kind::Audio(e) => Some((d, fx_kind(e))),
        Kind::Midi(_) => None,
    })
}

/// Whether `sent` is `c`'s structure (the same devices, ids and kinds, in
/// the same order).
fn same_shape(sent: &[Sent], c: &Chain) -> bool {
    sent.len() == audio(c).count() && sent.iter().zip(audio(c)).all(|(s, (d, k))| s.id == d.id && s.kind == k)
}

/// A new engine chain for `c` at `rate`: the controls of devices in `old`
/// (same id and kind) are kept, so their state carries over.
fn build(c: &Chain, old: &[Sent], rate: f64) -> (engine::Chain, Vec<Sent>) {
    let mut sent = Vec::with_capacity(c.audio.len());
    let mut devices = Vec::with_capacity(c.audio.len());
    for (d, kind) in audio(c) {
        let mut s = match old.iter().find(|s| s.id == d.id && s.kind == kind) {
            Some(s) => s.clone(),
            None => Sent::new(d, kind),
        };
        s.update(d);
        devices.push(engine::Device::new(d.id, kind, s.ctl.clone(), rate));
        sent.push(s);
    }
    (engine::Chain::new(devices, rate), sent)
}

/// What the engine has of the project's audio-effect chains, and the
/// commands that bring it up to date.
#[derive(Debug, Default)]
pub struct FxSync {
    /// Per studio track with a chain in the engine: its id and devices.
    tracks: Vec<(u32, Vec<Sent>)>,
    /// Main's devices in the engine (`None`: no chain).
    main: Option<Vec<Sent>>,
    /// The rate the chains were built at.
    rate: f64,
    /// The engine may hold chains this doesn't know of (a new engine, a new
    /// project): the next sync clears every track and Main it doesn't give a
    /// chain.
    stale: bool,
}

impl FxSync {
    pub fn new() -> Self {
        Self { stale: true, ..Self::default() }
    }

    /// The engine forgot, or the project changed: the next [`Self::sync`]
    /// sends everything, and `None` for tracks and Main without effects
    /// (the engine carries chains over by track id when a new rack comes).
    pub fn forget(&mut self) {
        *self = Self::new();
    }

    /// The devices the engine has on studio track `id`.
    pub fn track(&self, id: u32) -> Option<&[Sent]> {
        self.tracks.iter().find(|(t, _)| *t == id).map(|(_, s)| s.as_slice())
    }

    /// The devices the engine has on Main.
    pub fn main(&self) -> Option<&[Sent]> {
        self.main.as_deref()
    }

    /// Brings the engine's chains up to `a` under `t` at `rate` (UI thread):
    /// the commands to send (after the rack, so the tracks are there), in
    /// track order then Main. Live edits are written to the controls here.
    /// Runs every pump tick: with nothing to change it allocates nothing.
    pub fn sync(&mut self, a: &Arrangement, t: Target, rate: f64) -> Vec<Command> {
        let mut cmds = Vec::new();
        let rebuild = self.rate != rate;
        self.rate = rate;
        let stale = std::mem::take(&mut self.stale);
        for l in a.lanes.iter().filter(|l| a.console(l, t).is_none()) {
            match self.tracks.iter_mut().find(|(id, _)| *id == l.id) {
                Some((_, sent)) if !rebuild && same_shape(sent, &l.devices) => {
                    for (s, (d, _)) in sent.iter_mut().zip(audio(&l.devices)) {
                        s.update(d);
                    }
                }
                // A device added, removed or moved. Its last effect removed
                // during the session: an empty chain keeps the track on its
                // own buffer (DC2: no click; `None` would drain it back into
                // the shared mix).
                Some((_, sent)) => {
                    let (chain, new) = build(&l.devices, sent, rate);
                    *sent = new;
                    cmds.push(Command::TrackFx { id: l.id, fx: Some(Box::new(engine::TrackFx::new(chain))) });
                }
                None if audio(&l.devices).next().is_some() => {
                    let (chain, sent) = build(&l.devices, &[], rate);
                    cmds.push(Command::TrackFx { id: l.id, fx: Some(Box::new(engine::TrackFx::new(chain))) });
                    self.tracks.push((l.id, sent));
                }
                None if stale => cmds.push(Command::TrackFx { id: l.id, fx: None }),
                None => {}
            }
        }
        // Tracks gone or locked: the rack drops them, and their chains with
        // them.
        self.tracks.retain(|(id, _)| a.lanes.iter().any(|l| l.id == *id && a.console(l, t).is_none()));
        let any = audio(&a.main_devices).next().is_some();
        match &mut self.main {
            Some(sent) if !rebuild && same_shape(sent, &a.main_devices) => {
                for (s, (d, _)) in sent.iter_mut().zip(audio(&a.main_devices)) {
                    s.update(d);
                }
            }
            _ if any => {
                let (chain, sent) = build(&a.main_devices, self.main.as_deref().unwrap_or(&[]), rate);
                cmds.push(Command::MainFx(Some(Box::new(chain))));
                self.main = Some(sent);
            }
            _ => {
                if self.main.take().is_some() || stale {
                    cmds.push(Command::MainFx(None));
                }
            }
        }
        cmds
    }
}

/// Whether audio effect `d` of `owner` may play in a render: its switch is
/// on, or a Device On envelope (not overridden) switches it (review G2).
pub fn may_play(a: &Arrangement, owner: crate::automation::AutoOwner, d: &Device) -> bool {
    if d.on {
        return true;
    }
    let key = (owner, crate::params::DeviceParamId { kind: d.kind, device: d.id, param: None }.id().to_string());
    a.automation.get(&key).is_some_and(|e| !e.is_empty()) && !a.automation.overridden.contains(&key)
}

/// Puts `a`'s chains on an offline mixdown under `t` at `rate`, after its
/// rack (`Mixdown::adopt_rack`), for offline renders and exports (DC14). A
/// track or Main none of whose devices may play (`may_play`) gets no chain,
/// so switching every device off renders exactly as deleting them (spec §8
/// d); one a Device On envelope switches gets it, as in the editor. The
/// app's live chain keeps them all, for a switch without a rebuild.
pub fn attach(m: &mut engine::Mixdown, a: &Arrangement, t: Target, rate: f64) {
    use crate::automation::AutoOwner;
    let on = |c: &Chain, o: AutoOwner| audio(c).any(|(d, _)| may_play(a, o, d));
    for l in a.lanes.iter().filter(|l| a.console(l, t).is_none() && on(&l.devices, AutoOwner::Track(l.id))) {
        let (chain, _) = build(&l.devices, &[], rate);
        drop(m.set_track_fx(l.id, Some(Box::new(engine::TrackFx::new(chain)))));
    }
    if on(&a.main_devices, AutoOwner::Main) {
        let (chain, _) = build(&a.main_devices, &[], rate);
        drop(m.set_main_fx(Some(Box::new(chain))));
    }
}

#[cfg(test)]
#[path = "engine_map_app_tests.rs"]
mod app_tests;
