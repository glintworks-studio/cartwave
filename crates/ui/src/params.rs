//! The automatable-parameter registry (BATCH4A_PROMPT.md §6), ready for
//! Batch 5's automation. No UI: one table of every parameter a track kind
//! (and the Main track) can automate, with its id, name, unit, range,
//! default and **rate class**:
//!
//! - **frame-tick**: stepped at the driver's frame tick (60.0988 Hz), as game
//!   sound drivers did: the chip registers and instrument macros on tracks
//!   that play on a console channel (VISION.md "Automation").
//!   Studio tracks' channel controls and macros are frame-tick too: a studio
//!   voice runs the same driver code, which reads them once per frame tick
//!   (RUNLOG B4A-D11).
//! - **smooth**: per audio block, de-zippered (a ramp over the block): a
//!   studio track's gain and pan, and the Main gain; an audio effect's
//!   parameters (the engine's control blocks, `engine::fx`; its switches step
//!   at the block boundary).
//! - **note**: a MIDI effect's parameters, read at each note's start (each
//!   arp step's) and held (device-chain spec §3, §6).
//!
//! **Devices** (DC9; device-chain spec §6): every parameter of a device in a
//! chain, and its Device On switch (Live's Activator, automatable as in the
//! reference), has a registry id naming the device: `fx.<kind>.<id>.<param>`
//! for an audio effect, `midi.<kind>.<id>.<param>` for a MIDI effect, where
//! `<kind>` is the device's file key ("delay"), `<id>` its id in its chain
//! (DC1: unique there, so two Delays on one track are two sets of lanes) and
//! `<param>` the parameter's file key, or `on`. The kind in the id keeps a
//! device's envelopes off another kind that later takes its id. These ids
//! are made on demand ([`DeviceParamId::id`]); the fixed ones are literals.
//!
//! Documented in `docs/batch4a/parameters.md`.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use chip::driver::ParamId;
use chip::voice::VoiceKind;

use crate::devices::{self, Chain, Device, Kind, Unit};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rate {
    FrameTick,
    Smooth,
    /// Read at each note's start and held (a MIDI effect's parameters).
    Note,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// A track of this voice type; `channel`: it has a console channel. A
    /// channel track's fader and track switch aren't automatable (the
    /// console channel has no gain or switch to automate); its pan and its
    /// Unison, Detune and Drift are, last: moving them takes the track off
    /// the console (phase A spec K-08, K-06; `Automation::studio_feature`).
    Track { kind: VoiceKind, channel: bool },
    Main,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    /// Stable id ("track.gain", "chip.duty", "macro.volume", "main.gain").
    pub id: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Discrete steps (register values) or continuous.
    pub stepped: bool,
    pub rate: Rate,
}

fn chip_param(p: ParamId, lane: usize) -> Param {
    let (lo, hi, def) = p.range(lane);
    let (id, name, unit) = match p {
        ParamId::Duty => ("chip.duty", "Duty", "step"),
        ParamId::Volume => ("chip.volume", "Volume", "register (0–15)"),
        ParamId::Envelope => ("chip.envelope", "Envelope", "mode"),
        ParamId::Sweep => ("chip.sweep", "Sweep", "shift"),
        ParamId::SweepRate => ("chip.sweep_rate", "Sweep rate", "period"),
        ParamId::NoiseMode => ("chip.noise_mode", "Noise mode", "mode"),
        ParamId::NoisePeriod => ("chip.noise_period", "Noise period", "index"),
        ParamId::Sample => ("chip.sample", "Sample", "slot"),
        ParamId::Rate => ("chip.rate", "Rate", "index"),
        ParamId::Loop => ("chip.loop", "Loop", "on/off"),
    };
    Param { id, name, unit, min: lo as f32, max: hi as f32, default: def as f32, stepped: true, rate: Rate::FrameTick }
}

/// The instrument macros (VISION.md: volume, arpeggio, pitch, duty, vibrato):
/// automating one sets its value for the frame (a held step).
fn macros(kind: VoiceKind) -> Vec<Param> {
    let mut v = vec![
        Param { id: "macro.volume", name: "Volume macro", unit: "step (0–15)", min: 0.0, max: 15.0, default: 15.0, stepped: true, rate: Rate::FrameTick },
        Param { id: "macro.arpeggio", name: "Arpeggio", unit: "semitones", min: -12.0, max: 12.0, default: 0.0, stepped: true, rate: Rate::FrameTick },
        Param { id: "macro.pitch", name: "Pitch", unit: "cents", min: -100.0, max: 100.0, default: 0.0, stepped: true, rate: Rate::FrameTick },
        Param { id: "macro.vibrato", name: "Vibrato depth", unit: "cents", min: 0.0, max: 100.0, default: 0.0, stepped: true, rate: Rate::FrameTick },
    ];
    // Duty only where the channel has one (pulse, VRC6 pulse; the noise's
    // "duty" is its mode).
    if matches!(kind, VoiceKind::Pulse | VoiceKind::Vrc6Pulse | VoiceKind::Noise) {
        v.push(Param { id: "macro.duty", name: "Duty macro", unit: "step", min: 0.0, max: 15.0, default: 0.0, stepped: true, rate: Rate::FrameTick });
    }
    // The triangle has no volume (its macro only gates it on and off).
    if kind == VoiceKind::Triangle {
        v.retain(|p| p.id != "macro.volume");
        v.push(Param { id: "macro.gate", name: "Gate", unit: "on/off", min: 0.0, max: 1.0, default: 1.0, stepped: true, rate: Rate::FrameTick });
    }
    v
}

/// Whether a track of `kind` has Drift (pitch wander, 0–10 cents): every
/// pitched voice, not the noise or the DPCM, where it does nothing (the
/// owner, 2026-12-05). The device and the registry both follow it.
pub fn has_drift(kind: VoiceKind) -> bool {
    !matches!(kind, VoiceKind::Noise | VoiceKind::Dpcm)
}

/// Every automatable parameter of `o`, in display order.
pub fn registry(o: Owner) -> Vec<Param> {
    match o {
        Owner::Main => vec![Param { id: "main.gain", name: "Main gain", unit: "dB", min: f32::NEG_INFINITY, max: crate::state::VOL_DB_MAX, default: 0.0, stepped: false, rate: Rate::Smooth }, crate::tempo::param()],
        Owner::Track { kind, channel } => {
            let lane = kind.lane();
            let mut v = Vec::new();
            let pan = Param { id: "track.pan", name: "Pan", unit: "L/R", min: -(crate::state::PAN_MAX as f32), max: crate::state::PAN_MAX as f32, default: 0.0, stepped: false, rate: Rate::Smooth };
            if !channel {
                v.push(Param { id: "track.gain", name: "Volume", unit: "dB", min: f32::NEG_INFINITY, max: crate::state::VOL_DB_MAX, default: 0.0, stepped: false, rate: Rate::Smooth });
                v.push(pan.clone());
                // Batch 5: the track's on/off (the mixer's track switch), read
                // at the frame tick.
                v.push(Param { id: "track.active", name: "Track On", unit: "on/off", min: 0.0, max: 1.0, default: 1.0, stepped: true, rate: Rate::FrameTick });
            }
            v.extend(ParamId::for_lane(lane).iter().map(|&p| chip_param(p, lane)));
            v.extend(macros(kind));
            // A channel track's studio features come after its channel's
            // own controls (its first lane stays a channel control).
            if channel {
                v.push(pan);
            }
            // Studio voices (Batch 4b §5, RUNLOG B4B-D8): frame-tick, like
            // every pitch control; Unison is structural (it re-allocates
            // voices at the next tick).
            v.push(Param { id: "voice.unison", name: "Unison", unit: "voices", min: 1.0, max: engine::studio::UNISON_MAX as f32, default: 1.0, stepped: true, rate: Rate::FrameTick });
            v.push(Param { id: "voice.detune", name: "Detune", unit: "cents (spread)", min: 0.0, max: engine::studio::DETUNE_MAX as f32, default: 0.0, stepped: true, rate: Rate::FrameTick });
            if has_drift(kind) {
                v.push(Param { id: "voice.drift", name: "Drift", unit: "cents", min: 0.0, max: engine::studio::DRIFT_MAX as f32, default: 0.0, stepped: true, rate: Rate::FrameTick });
            }
            v
        }
    }
}

/// A device parameter's registry id, read: which device (its kind and its
/// id in its chain) and which of its parameters (`None`: Device On).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeviceParamId {
    pub kind: Kind,
    pub device: u32,
    /// An index into `kind.params()`; `None`: the Device On switch.
    pub param: Option<usize>,
}

/// The id's last part for Device On.
const ON_KEY: &str = "on";

impl DeviceParamId {
    /// Reads `fx.<kind>.<id>.<param>` / `midi.<kind>.<id>.<param>`; `None`
    /// for any other id (the prefix must be the kind's, the id a plain
    /// number above 0, the parameter one of the kind's). No allocation.
    pub fn parse(id: &str) -> Option<Self> {
        let mut it = id.split('.');
        let (prefix, kind, device, param) = (it.next()?, it.next()?, it.next()?, it.next()?);
        if it.next().is_some() {
            return None;
        }
        let kind = Kind::of_key(kind)?;
        if prefix != if kind.is_midi() { "midi" } else { "fx" } {
            return None;
        }
        // One spelling per device: no sign, no leading zero.
        if device.is_empty() || device.starts_with('0') || !device.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let device: u32 = device.parse().ok()?;
        let param = if param == ON_KEY { None } else { Some(kind.param_index(param)?) };
        Some(Self { kind, device, param })
    }

    /// The registry id. Made once per device and parameter and kept for the
    /// session (the registry's ids are `&'static str`, so every lane, menu
    /// and view reads a device's as it reads "track.gain"); a few bytes each,
    /// and only for devices that existed.
    pub fn id(self) -> &'static str {
        type Ids = HashMap<(usize, u32, Option<usize>), &'static str>;
        static IDS: OnceLock<Mutex<Ids>> = OnceLock::new();
        let k = Kind::ALL.iter().position(|&k| k == self.kind).unwrap_or(0);
        let mut ids = IDS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        ids.entry((k, self.device, self.param)).or_insert_with(|| {
            let prefix = if self.kind.is_midi() { "midi" } else { "fx" };
            let param = self.param.map_or(ON_KEY, |i| self.kind.params()[i].key);
            Box::leak(format!("{prefix}.{}.{}.{param}", self.kind.key(), self.device).into_boxed_str())
        })
    }

    /// The device of `chain` this id names (its id and its kind).
    pub fn device_in(self, chain: &Chain) -> Option<&Device> {
        chain.get(self.device).filter(|d| d.kind == self.kind)
    }
}

/// How a device parameter's unit reads in the registry.
fn unit_text(u: Unit) -> &'static str {
    match u {
        Unit::Db => "dB",
        Unit::Ms => "ms",
        Unit::Seconds => "s",
        Unit::Hz => "Hz",
        Unit::Percent => "%",
        Unit::Semitones => "semitones",
        Unit::Frames => "frames",
        Unit::Beats => "beats",
        Unit::Ratio => "ratio (n : 1)",
        Unit::Count => "count",
        Unit::Switch => "on/off",
        Unit::Choice(_) => "choice",
    }
}

/// Device `d`'s automatable parameters: Device On first (as the reference's
/// control chooser lists it), then its table in the device's order. Audio
/// effects are smooth (their switches and choices stepped at the block),
/// MIDI effects read at each note.
pub fn device_params(d: &Device) -> Vec<Param> {
    let rate = if d.kind.is_midi() { Rate::Note } else { Rate::Smooth };
    let on = DeviceParamId { kind: d.kind, device: d.id, param: None };
    let mut v = vec![Param { id: on.id(), name: "Device On", unit: "on/off", min: 0.0, max: 1.0, default: 1.0, stepped: true, rate }];
    for (i, p) in d.kind.params().iter().enumerate() {
        let id = DeviceParamId { param: Some(i), ..on }.id();
        // Whole steps only: a lane snaps to integers (`automation::denorm`);
        // a finer step (Delay's quarter beats) is the device's to snap.
        let stepped = p.step >= 1.0;
        v.push(Param { id, name: p.name, unit: unit_text(p.unit), min: p.min, max: p.max, default: p.default, stepped, rate });
    }
    v
}

/// Every device parameter of `chain`, in signal order (its MIDI effects,
/// then its audio effects: the reference's device chooser lists the chain
/// left to right).
pub fn chain_params(chain: &Chain) -> Vec<Param> {
    chain.iter().flat_map(device_params).collect()
}

/// The device parameter `id` names in `chain`, with its device: `None` when
/// `id` isn't a device id or the chain has no such device (of that kind).
/// No allocation.
pub fn device_param<'a>(chain: &'a Chain, id: &str) -> Option<(DeviceParamId, &'a Device)> {
    let p = DeviceParamId::parse(id)?;
    Some((p, p.device_in(chain)?))
}

/// A device parameter's table entry (`None`: Device On).
pub fn device_table_param(p: DeviceParamId) -> Option<&'static devices::Param> {
    p.param.and_then(|i| p.kind.params().get(i))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_owners() -> Vec<Owner> {
        let mut o = vec![Owner::Main];
        for kind in VoiceKind::ALL {
            o.push(Owner::Track { kind, channel: false });
            o.push(Owner::Track { kind, channel: true });
        }
        o
    }

    #[test]
    fn ids_are_unique_and_defaults_in_range() {
        for o in all_owners() {
            let r = registry(o);
            let mut ids: Vec<&str> = r.iter().map(|p| p.id).collect();
            ids.sort();
            let n = ids.len();
            ids.dedup();
            assert_eq!(ids.len(), n, "{o:?}");
            for p in &r {
                assert!(p.min <= p.default && p.default <= p.max, "{o:?} {}", p.id);
                assert!(!p.name.is_empty() && !p.unit.is_empty());
            }
        }
    }

    #[test]
    fn rate_classes_follow_the_rules() {
        // A channel track: every parameter on the frame tick but pan; no
        // fader or track switch; its channel's controls first, pan after.
        for kind in VoiceKind::ALL {
            let channel = registry(Owner::Track { kind, channel: true });
            assert!(channel.iter().all(|p| (p.rate == Rate::FrameTick && p.stepped) == (p.id != "track.pan")), "{kind:?}");
            assert!(!channel.iter().any(|p| p.id == "track.gain" || p.id == "track.active"));
            assert!(channel[0].id.starts_with("chip.") || channel[0].id.starts_with("macro."), "{kind:?}: a channel control first");
            let pan = channel.iter().position(|p| p.id == "track.pan").expect("pan");
            assert!(channel[..pan].iter().all(|p| p.id.starts_with("chip.") || p.id.starts_with("macro.")), "{kind:?}");
            // Studio: gain and pan smooth, the chip and macros on the frame tick.
            let studio = registry(Owner::Track { kind, channel: false });
            for p in &studio {
                let smooth = p.id == "track.gain" || p.id == "track.pan";
                assert_eq!(p.rate == Rate::Smooth, smooth, "{kind:?} {}", p.id);
            }
            // Every hardware control of the channel is there.
            for &pid in ParamId::for_lane(kind.lane()) {
                assert!(studio.iter().any(|p| p.name == chip_param(pid, kind.lane()).name), "{kind:?} {pid:?}");
            }
        }
        let main = registry(Owner::Main);
        assert_eq!(main.len(), 2);
        assert_eq!((main[0].id, main[0].rate), ("main.gain", Rate::Smooth));
        assert_eq!((main[1].id, main[1].rate), ("song.tempo", Rate::Smooth));
    }

    #[test]
    fn the_triangle_has_a_gate_not_a_volume() {
        let t = registry(Owner::Track { kind: VoiceKind::Triangle, channel: true });
        assert!(t.iter().any(|p| p.id == "macro.gate") && !t.iter().any(|p| p.id == "macro.volume" || p.id == "chip.volume"));
    }

    /// T73 (the owner, 2026-12-05: Drift is pitch wander): automation offers
    /// Drift wherever the device shows it (pulses, VRC6 pulses, triangle,
    /// saw) and never on the noise or the DPCM, where it does nothing.
    #[test]
    fn drift_is_not_automatable_on_the_noise_and_the_dpcm() {
        use VoiceKind as K;
        for kind in VoiceKind::ALL {
            let want = !matches!(kind, K::Noise | K::Dpcm);
            for channel in [false, true] {
                let r = registry(Owner::Track { kind, channel });
                assert_eq!(r.iter().any(|p| p.id == "voice.drift"), want, "{kind:?} channel {channel}");
                assert_eq!(crate::automation::valid_for("voice.drift", kind, channel), want, "{kind:?} channel {channel}: valid_for");
            }
        }
        for kind in [K::Pulse, K::Vrc6Pulse, K::Triangle, K::Saw] {
            assert!(registry(Owner::Track { kind, channel: false }).iter().any(|p| p.id == "voice.drift"), "{kind:?}");
        }
    }

    /// B4B: Unison, Detune and Drift (frame-tick) on every track (Drift not
    /// on the noise or the DPCM: T73); on a channel track too (T58b: they work there and the checker marks them,
    /// K-06), as its pan does (K-08).
    #[test]
    fn studio_voices_and_pan_are_registered_for_every_track() {
        for kind in VoiceKind::ALL {
            for channel in [false, true] {
                let r = registry(Owner::Track { kind, channel });
                let ids: &[&str] = if has_drift(kind) { &["voice.unison", "voice.detune", "voice.drift"] } else { &["voice.unison", "voice.detune"] };
                for &id in ids {
                    let p = r.iter().find(|p| p.id == id).unwrap_or_else(|| panic!("{kind:?} {id}"));
                    assert_eq!(p.rate, Rate::FrameTick);
                }
                assert!(r.iter().any(|p| p.id == "track.pan"), "{kind:?} channel {channel}");
            }
        }
    }
}

/// The registry as Markdown tables (docs/batch4a/parameters.md is this,
/// written by `cargo test -p ui write_parameters_md -- --ignored`).
pub fn markdown() -> String {
    let mut out = String::new();
    let fmt = |v: f32| if v == f32::NEG_INFINITY { "−inf".to_string() } else if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v}") };
    let mut owners = vec![("Main track".to_string(), Owner::Main)];
    for kind in VoiceKind::ALL {
        owners.push((format!("{} track, studio", crate::tracks::kind_name(kind)), Owner::Track { kind, channel: false }));
        owners.push((format!("{} track, on a channel", crate::tracks::kind_name(kind)), Owner::Track { kind, channel: true }));
    }
    for (title, o) in owners {
        out += &format!("\n### {title}\n\n| Id | Name | Unit | Range | Default | Rate |\n|---|---|---|---|---|---|\n");
        for p in registry(o) {
            out += &format!("| `{}` | {} | {} | {} … {} | {} | {} |\n", p.id, p.name, p.unit, fmt(p.min), fmt(p.max), fmt(p.default), rate_name(p.rate));
        }
    }
    // Devices: each kind's parameters, as a device with id 1 has them.
    out += "\n## Devices\n\nA device's parameters follow its track's (or Main's) in the lane chooser, one group per device in signal order. The ids carry the device's id in its chain: `<id>` below.\n";
    for kind in Kind::ALL {
        let prefix = if kind.is_midi() { "midi" } else { "fx" };
        out += &format!("\n### {} (`{prefix}.{}.<id>.*`)\n\n| Id | Name | Unit | Range | Default | Rate |\n|---|---|---|---|---|---|\n", kind.name(), kind.key());
        for p in device_params(&Device::new(1, kind)) {
            let id = p.id.replacen(".1.", ".<id>.", 1);
            out += &format!("| `{id}` | {} | {} | {} … {} | {} | {} |\n", p.name, p.unit, fmt(p.min), fmt(p.max), fmt(p.default), rate_name(p.rate));
        }
    }
    out
}

fn rate_name(r: Rate) -> &'static str {
    match r {
        Rate::FrameTick => "frame-tick",
        Rate::Smooth => "smooth",
        Rate::Note => "note",
    }
}

#[cfg(test)]
#[path = "params_device_tests.rs"]
mod device_tests;

#[cfg(test)]
mod doc {
    #[test]
    #[ignore]
    fn write_parameters_md() {
        let head = "# Automatable parameters (Batch 4a §6)\n\nThe registry automation is built on (`crates/ui/src/params.rs`, unit-tested): Batch 5's lanes, chooser and engine targets all read it (Batch 5 added `track.active`).\n\n**Rate classes.** *frame-tick*: stepped at the driver's frame tick (60.0988 Hz), as game sound drivers did: on tracks on a console channel the chip registers and the instrument macros (values quantised to the register's real steps, VISION.md \"Automation\"). A studio track's channel controls and macros are frame-tick too (RUNLOG B4A-D11): a studio voice runs the same driver code, which reads them once per frame tick, so automation there sounds like the chip's own macros. *smooth*: per audio block with de-zippering (a ramp over the block, as the engine does for track gains and the Main gain today): a studio track's volume and pan, and the Main gain; an audio effect's parameters (its switches and choices step at the block boundary). *note*: a MIDI effect's parameters, read at each note's start (each arp step's) and held (device-chain spec §3, §6).\n\nA track on a channel has no Volume or Track On parameters (the console channel has no gain or switch to automate: phase A spec K-08; its level comes from the chip's Volume register, `chip.volume`, and the volume macro). Its pan, Unison, Detune and Drift come last: an envelope that takes the pan off centre, Unison above 1 or Drift above 0 plays the track as a studio track (K-08, K-06), and the checker marks it.\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/batch4a/parameters.md");
        std::fs::write(path, format!("{head}{}", super::markdown())).unwrap();
    }
}
