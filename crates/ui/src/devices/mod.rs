//! The device chain (VISION.md "The device chain"; DC1): every track runs its
//! MIDI effects, then its instrument, then its audio effects, and Main runs
//! audio effects after the chip mix. The how is the device-chain spec
//! (`docs/specs/device-chain.md`, a draft from Run 11): its §2 (the chain), §3
//! and §4 (each device's parameters) and §9 (the format) are followed here,
//! except its soft cap of 8 devices per kind, which VISION.md's "unlimited
//! effects per track" overrides.
//!
//! As in Live (manual ch. 23, Using Devices): left of the instrument only MIDI
//! effects, right of it only audio effects, signal left to right, so the
//! order matters. A chain is therefore two lists, [`Chain::midi`] and
//! [`Chain::audio`], and the instrument (the track's own, `instruments.rs`)
//! sits between them: a MIDI effect can never end up after the instrument.
//! Main takes audio effects only (in Live, MIDI effects go only on MIDI
//! tracks). Each device has an on/off switch, Live's Activator (23.2.1: off
//! is like a temporary delete, the signal passes unprocessed).
//!
//! This module is the model only: what a chain holds, its edits, and each
//! device's parameter table (the stubs below). Nothing here makes sound: the
//! engine (DC2) and the note rewrites (DC3) read it. Adding, removing and
//! moving a device are edits of the document, so each is one undo step
//! (`history.rs`), and the chains are saved in the project file from format
//! 14 (`file.rs`).
//!
//! The kinds are the checker's own enums where they fit: an audio effect *is*
//! a [`checker::AudioEffect`]. A MIDI effect is a [`MidiKind`], because the
//! checker's [`checker::MidiEffect::Chord`] carries a count worked out from
//! the Chord's settings (how many shifts sound), which the model keeps in the
//! device's parameters, not in its kind; [`Device::midi_effect`] gives the
//! checker's value.

pub mod chip_arp;
pub mod chord;
pub mod compressor;
pub mod delay;
pub mod engine_map;
pub mod events;
pub mod limiter;
pub mod midi;
pub mod reverb;
pub mod scale;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod app_tests;

use std::hash::{Hash, Hasher};

use crate::automation::AutoOwner;
pub use crate::checker::{AudioEffect, MidiEffect};
use crate::state::Arrangement;

/// The most parameters a device has (its values live in a fixed array, so a
/// device is `Copy` and never allocates).
pub const MAX_PARAMS: usize = 16;

/// Each device's own version (spec §2), saved with it, so a parameter can be
/// added later and a device saved before it keep its sound. Every device is
/// at 1.
pub const DEVICE_VERSION: u32 = 1;

/// A MIDI effect's kind (before the instrument).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MidiKind {
    /// Chip Arp: chords into frame-locked arpeggios.
    ChipArp,
    /// Chord: adds up to six pitches to every note.
    Chord,
    /// Scale: moves each note into a scale, one note for one note.
    Scale,
}

/// What a device is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Midi(MidiKind),
    Audio(AudioEffect),
}

impl Kind {
    /// Every device, MIDI effects first, in the browser's order.
    pub const ALL: [Kind; 7] = [
        Kind::Midi(MidiKind::ChipArp),
        Kind::Midi(MidiKind::Chord),
        Kind::Midi(MidiKind::Scale),
        Kind::Audio(AudioEffect::Compressor),
        Kind::Audio(AudioEffect::Limiter),
        Kind::Audio(AudioEffect::Delay),
        Kind::Audio(AudioEffect::Reverb),
    ];

    /// A MIDI effect (else an audio effect).
    pub fn is_midi(self) -> bool {
        matches!(self, Kind::Midi(_))
    }

    /// The name shown on the device and in the browser.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Midi(MidiKind::ChipArp) => "Chip Arp",
            Kind::Midi(MidiKind::Chord) => "Chord",
            Kind::Midi(MidiKind::Scale) => "Scale",
            Kind::Audio(AudioEffect::Compressor) => "Compressor",
            Kind::Audio(AudioEffect::Limiter) => "Limiter",
            Kind::Audio(AudioEffect::Delay) => "Delay",
            Kind::Audio(AudioEffect::Reverb) => "Reverb",
        }
    }

    /// Its key in the project file (format 14). Never changes once saved.
    pub fn key(self) -> &'static str {
        match self {
            Kind::Midi(MidiKind::ChipArp) => "chip_arp",
            Kind::Midi(MidiKind::Chord) => "chord",
            Kind::Midi(MidiKind::Scale) => "scale",
            Kind::Audio(AudioEffect::Compressor) => "compressor",
            Kind::Audio(AudioEffect::Limiter) => "limiter",
            Kind::Audio(AudioEffect::Delay) => "delay",
            Kind::Audio(AudioEffect::Reverb) => "reverb",
        }
    }

    pub fn of_key(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == key)
    }

    /// Its parameter table, in the device's display order.
    pub fn params(self) -> &'static [Param] {
        match self {
            Kind::Midi(MidiKind::ChipArp) => chip_arp::PARAMS,
            Kind::Midi(MidiKind::Chord) => chord::PARAMS,
            Kind::Midi(MidiKind::Scale) => scale::PARAMS,
            Kind::Audio(AudioEffect::Compressor) => compressor::PARAMS,
            Kind::Audio(AudioEffect::Limiter) => limiter::PARAMS,
            Kind::Audio(AudioEffect::Delay) => delay::PARAMS,
            Kind::Audio(AudioEffect::Reverb) => reverb::PARAMS,
        }
    }

    /// The index of parameter `key` in [`Kind::params`].
    pub fn param_index(self, key: &str) -> Option<usize> {
        self.params().iter().position(|p| p.key == key)
    }
}

/// One option of a choice parameter: its file key and its shown name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub key: &'static str,
    pub name: &'static str,
}

/// What a parameter's value means (how it is shown and saved).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    Db,
    Ms,
    Seconds,
    Hz,
    Percent,
    Semitones,
    /// Console frames (60.0988 Hz on the NES).
    Frames,
    /// Beats (a tempo-synced time).
    Beats,
    /// A compression ratio, n : 1.
    Ratio,
    /// A plain count.
    Count,
    /// Off (0) or on (1); saved as `false` / `true`.
    Switch,
    /// One of these options (the value is its index); saved by the option's key.
    Choice(&'static [Choice]),
}

/// One parameter of a device: its range, default and steps. The values are
/// stored in these units (dB, ms, …); `step` 0 is continuous, else a value is
/// `min` plus a whole number of steps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    /// Its key in the project file (and, later, in automation ids).
    pub key: &'static str,
    /// The name shown on the device.
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub step: f32,
    pub unit: Unit,
}

impl Param {
    /// A number between `min` and `max` (`step` 0: continuous).
    pub const fn number(key: &'static str, name: &'static str, min: f32, max: f32, default: f32, step: f32, unit: Unit) -> Self {
        Self { key, name, min, max, default, step, unit }
    }

    /// An on/off switch.
    pub const fn switch(key: &'static str, name: &'static str, on: bool) -> Self {
        Self { key, name, min: 0.0, max: 1.0, default: if on { 1.0 } else { 0.0 }, step: 1.0, unit: Unit::Switch }
    }

    /// One of `options`, `default` the index of the first one chosen.
    pub const fn choice(key: &'static str, name: &'static str, options: &'static [Choice], default: usize) -> Self {
        Self { key, name, min: 0.0, max: (options.len() - 1) as f32, default: default as f32, step: 1.0, unit: Unit::Choice(options) }
    }

    /// `v` made a value this parameter can hold: in range, on a step; a
    /// value that isn't a number is the default.
    pub fn clamp(&self, v: f32) -> f32 {
        if !v.is_finite() {
            return self.default;
        }
        let v = v.clamp(self.min, self.max);
        if self.step > 0.0 {
            (self.min + ((v - self.min) / self.step).round() * self.step).clamp(self.min, self.max)
        } else {
            v
        }
    }

    /// The options of a choice parameter (empty for any other).
    pub fn options(&self) -> &'static [Choice] {
        match self.unit {
            Unit::Choice(o) => o,
            _ => &[],
        }
    }
}

/// One device in a chain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Device {
    /// Unique within its chain (never 0); the file, the views and (later)
    /// automation refer to the device by it.
    pub id: u32,
    pub kind: Kind,
    /// The Activator: off passes the signal through unprocessed.
    pub on: bool,
    /// The parameter values, in the order of `kind.params()`; the slots
    /// after them are 0.
    pub values: [f32; MAX_PARAMS],
}

impl Device {
    /// A new device of `kind`: on, every parameter at its default.
    pub fn new(id: u32, kind: Kind) -> Self {
        let mut values = [0.0; MAX_PARAMS];
        for (v, p) in values.iter_mut().zip(kind.params()) {
            *v = p.default;
        }
        Self { id, kind, on: true, values }
    }

    /// The value of parameter `key`.
    pub fn value(&self, key: &str) -> Option<f32> {
        self.kind.param_index(key).map(|i| self.values[i])
    }

    /// Sets parameter `i` (clamped to its range and steps); whether it changed.
    pub fn set(&mut self, i: usize, v: f32) -> bool {
        let Some(p) = self.kind.params().get(i) else { return false };
        let v = p.clamp(v);
        if self.values[i] == v {
            return false;
        }
        self.values[i] = v;
        true
    }

    /// What the checker sees of a MIDI effect (`None`: an audio effect). A
    /// Chord adds one note for each distinct non-zero shift that is on (Live,
    /// 30.3: the same pitch on two shifts sounds once).
    pub fn midi_effect(&self) -> Option<MidiEffect> {
        match self.kind {
            Kind::Midi(MidiKind::ChipArp) => Some(MidiEffect::ChipArp),
            Kind::Midi(MidiKind::Scale) => Some(MidiEffect::Scale),
            Kind::Midi(MidiKind::Chord) => {
                // The table holds each shift's switch, then its interval.
                let mut shifts: Vec<i32> = chord::PARAMS
                    .iter()
                    .zip(self.values)
                    .collect::<Vec<_>>()
                    .windows(2)
                    .filter(|w| w[0].0.unit == Unit::Switch && w[1].0.unit == Unit::Semitones && w[0].1 != 0.0 && w[1].1 != 0.0)
                    .map(|w| w[1].1 as i32)
                    .collect();
                shifts.sort_unstable();
                shifts.dedup();
                Some(MidiEffect::Chord { extra: shifts.len() as u8 })
            }
            Kind::Audio(_) => None,
        }
    }

    /// What the checker sees of an audio effect (`None`: a MIDI effect).
    pub fn audio_effect(&self) -> Option<AudioEffect> {
        match self.kind {
            Kind::Audio(a) => Some(a),
            Kind::Midi(_) => None,
        }
    }

    fn hash_into<H: Hasher>(&self, h: &mut H) {
        (self.id, self.kind.key(), self.on).hash(h);
        for v in &self.values[..self.kind.params().len()] {
            v.to_bits().hash(h);
        }
    }
}

/// A track's devices around its instrument, or Main's devices (audio
/// effects only), each list in signal order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chain {
    /// The MIDI effects, before the instrument (always empty on Main).
    pub midi: Vec<Device>,
    /// The audio effects, after the instrument.
    pub audio: Vec<Device>,
}

impl Chain {
    pub fn is_empty(&self) -> bool {
        self.midi.is_empty() && self.audio.is_empty()
    }

    pub fn len(&self) -> usize {
        self.midi.len() + self.audio.len()
    }

    /// Every device in signal order (the instrument sits between the last
    /// MIDI effect and the first audio effect).
    pub fn iter(&self) -> impl Iterator<Item = &Device> {
        self.midi.iter().chain(self.audio.iter())
    }

    /// The list a device of `kind` belongs in.
    pub fn section(&self, kind: Kind) -> &[Device] {
        if kind.is_midi() {
            &self.midi
        } else {
            &self.audio
        }
    }

    fn section_mut(&mut self, kind: Kind) -> &mut Vec<Device> {
        if kind.is_midi() {
            &mut self.midi
        } else {
            &mut self.audio
        }
    }

    pub fn get(&self, id: u32) -> Option<&Device> {
        self.iter().find(|d| d.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Device> {
        self.midi.iter_mut().chain(self.audio.iter_mut()).find(|d| d.id == id)
    }

    /// Device `id`'s place in its list.
    pub fn position(&self, id: u32) -> Option<usize> {
        let d = self.get(id)?;
        self.section(d.kind).iter().position(|x| x.id == id)
    }

    /// An id no device of this chain has.
    pub fn fresh_id(&self) -> u32 {
        self.iter().map(|d| d.id).max().unwrap_or(0) + 1
    }

    /// Puts `d` into its list at `at` (clamped; `None`: at the end) and
    /// returns its id: its own, unless another device here has it.
    pub fn insert(&mut self, mut d: Device, at: Option<usize>) -> u32 {
        if d.id == 0 || self.get(d.id).is_some() {
            d.id = self.fresh_id();
        }
        let list = self.section_mut(d.kind);
        let at = at.unwrap_or(list.len()).min(list.len());
        list.insert(at, d);
        d.id
    }

    /// Takes device `id` out of the chain.
    pub fn remove(&mut self, id: u32) -> Option<Device> {
        for list in [&mut self.midi, &mut self.audio] {
            if let Some(i) = list.iter().position(|d| d.id == id) {
                return Some(list.remove(i));
            }
        }
        None
    }

    /// The MIDI effects that are on, in order, as the checker sees them (off
    /// is like a temporary delete).
    pub fn checker_midi(&self) -> Vec<MidiEffect> {
        self.midi.iter().filter(|d| d.on).filter_map(Device::midi_effect).collect()
    }

    /// The audio effects that are on, in order, as the checker sees them.
    pub fn checker_audio(&self) -> Vec<AudioEffect> {
        self.audio.iter().filter(|d| d.on).filter_map(Device::audio_effect).collect()
    }

    /// Feeds the chain into a content hash (`Arrangement::content_key`).
    pub fn hash_into<H: Hasher>(&self, h: &mut H) {
        (self.midi.len(), self.audio.len()).hash(h);
        for d in self.iter() {
            d.hash_into(h);
        }
    }
}

/// The device edits of the document. Each returns `None` / `false` and
/// changes nothing when it can't apply (no such track or device, a MIDI
/// effect for Main).
impl Arrangement {
    /// The chain of `owner`: a track (by its id) or Main.
    pub fn chain(&self, owner: AutoOwner) -> Option<&Chain> {
        match owner {
            AutoOwner::Main => Some(&self.main_devices),
            AutoOwner::Track(id) => self.lanes.iter().find(|l| l.id == id).map(|l| &l.devices),
        }
    }

    pub fn chain_mut(&mut self, owner: AutoOwner) -> Option<&mut Chain> {
        match owner {
            AutoOwner::Main => Some(&mut self.main_devices),
            AutoOwner::Track(id) => self.lanes.iter_mut().find(|l| l.id == id).map(|l| &mut l.devices),
        }
    }

    /// Whether any track or Main has a device (such a project saves as
    /// format 14).
    pub fn has_devices(&self) -> bool {
        !self.main_devices.is_empty() || self.lanes.iter().any(|l| !l.devices.is_empty())
    }

    /// Adds a new `kind` (defaults, on) to `owner`'s chain at `at` in its
    /// list (`None`: at the end, as Live appends a device double-clicked in
    /// the browser); its id.
    pub fn add_device(&mut self, owner: AutoOwner, kind: Kind, at: Option<usize>) -> Option<u32> {
        if owner == AutoOwner::Main && kind.is_midi() {
            return None;
        }
        let chain = self.chain_mut(owner)?;
        let id = chain.fresh_id();
        Some(chain.insert(Device::new(id, kind), at))
    }

    pub fn remove_device(&mut self, owner: AutoOwner, id: u32) -> Option<Device> {
        self.chain_mut(owner)?.remove(id)
    }

    /// Moves device `id` from `from`'s chain to place `at` of its list in
    /// `to`'s chain (the same chain: a reorder; `at` counts the list without
    /// the device). Its id there (a new one if `to` already has its id).
    pub fn move_device(&mut self, from: AutoOwner, id: u32, to: AutoOwner, at: usize) -> Option<u32> {
        let d = *self.chain(from)?.get(id)?;
        if to == AutoOwner::Main && d.kind.is_midi() {
            return None;
        }
        self.chain(to)?;
        self.chain_mut(from)?.remove(id);
        Some(self.chain_mut(to)?.insert(d, Some(at)))
    }

    /// Switches device `id` on or off; whether that changed it.
    pub fn set_device_on(&mut self, owner: AutoOwner, id: u32, on: bool) -> bool {
        match self.chain_mut(owner).and_then(|c| c.get_mut(id)) {
            Some(d) if d.on != on => {
                d.on = on;
                true
            }
            _ => false,
        }
    }

    /// Sets parameter `param` of device `id` (clamped); whether it changed.
    pub fn set_device_param(&mut self, owner: AutoOwner, id: u32, param: usize, v: f32) -> bool {
        self.chain_mut(owner).and_then(|c| c.get_mut(id)).is_some_and(|d| d.set(param, v))
    }
}
