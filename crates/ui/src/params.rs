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
//!   studio track's gain and pan, and the Main gain.
//!
//! Documented in `docs/batch4a/parameters.md`.

use chip::driver::ParamId;
use chip::voice::VoiceKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rate {
    FrameTick,
    Smooth,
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
            let rate = match p.rate {
                Rate::FrameTick => "frame-tick",
                Rate::Smooth => "smooth",
            };
            out += &format!("| `{}` | {} | {} | {} … {} | {} | {rate} |\n", p.id, p.name, p.unit, fmt(p.min), fmt(p.max), fmt(p.default));
        }
    }
    out
}

#[cfg(test)]
mod doc {
    #[test]
    #[ignore]
    fn write_parameters_md() {
        let head = "# Automatable parameters (Batch 4a §6)\n\nThe registry automation is built on (`crates/ui/src/params.rs`, unit-tested): Batch 5's lanes, chooser and engine targets all read it (Batch 5 added `track.active`).\n\n**Rate classes.** *frame-tick*: stepped at the driver's frame tick (60.0988 Hz), as game sound drivers did: on tracks on a console channel the chip registers and the instrument macros (values quantised to the register's real steps, VISION.md \"Automation\"). A studio track's channel controls and macros are frame-tick too (RUNLOG B4A-D11): a studio voice runs the same driver code, which reads them once per frame tick, so automation there sounds like the chip's own macros. *smooth*: per audio block with de-zippering (a ramp over the block, as the engine does for track gains and the Main gain today): a studio track's volume and pan, and the Main gain.\n\nA track on a channel has no Volume or Track On parameters (the console channel has no gain or switch to automate: phase A spec K-08; its level comes from the chip's Volume register, `chip.volume`, and the volume macro). Its pan, Unison, Detune and Drift come last: an envelope that takes the pan off centre, Unison above 1 or Drift above 0 plays the track as a studio track (K-08, K-06), and the checker marks it.\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/batch4a/parameters.md");
        std::fs::write(path, format!("{head}{}", super::markdown())).unwrap();
    }
}
