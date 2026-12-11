//! DC9: automating devices' parameters (device-chain spec §5, §6; Live 12
//! manual 26.5.2) and K-07's routing: a console track with an audio effect
//! stays on its channel and plays dry (owner, d-2026-12-10-39 (2)).

use super::*;
use crate::devices::{AudioEffect, Device, Kind, MidiKind};
use crate::state::{Arrangement, Target};
use chip::voice::VoiceKind;

const DELAY: Kind = Kind::Audio(AudioEffect::Delay);
const ARP: Kind = Kind::Midi(MidiKind::ChipArp);

fn env(p: &[(u32, f32)]) -> Envelope {
    Envelope::new(p.iter().map(|&(t, v)| Pt::new(t, v)).collect())
}

/// A Pulse track with id 4 on Pulse 1, with a Chip Arp (id 1) and a Delay
/// (id 2, `on`).
fn lane(on: bool) -> Lane {
    let mut l = Lane::studio(4, VoiceKind::Pulse, "P".into(), crate::theme::tokens::Rgba::hex(0x4FA8E0));
    l.channel = Some(chip::driver::LANE_P1);
    l.devices.insert(Device::new(1, ARP), None);
    let mut d = Device::new(2, DELAY);
    d.on = on;
    l.devices.insert(d, None);
    l
}

fn mix() -> String {
    params::DeviceParamId { kind: DELAY, device: 2, param: DELAY.param_index("mix") }.id().to_string()
}

/// K-07 (owner, d-2026-12-10-39 (2)): an audio effect, on or off, leaves a
/// console track on its channel, where it plays dry (the effect is left out
/// on the NES side); a studio target has no channel.
#[test]
fn k07_an_audio_effect_leaves_the_track_on_its_channel() {
    let a = Automation::default();
    let t = Target::FamicomVrc6;
    let mut l = lane(false);
    assert_eq!(a.console(&l, t), Some(chip::driver::LANE_P1), "a Delay that is off: still on its channel");
    l.devices.audio.clear();
    assert_eq!(a.console(&l, t), Some(chip::driver::LANE_P1), "a MIDI effect only: on its channel");
    let l = lane(true);
    assert!(has_audio_effect(&l));
    assert_eq!(a.console(&l, t), Some(chip::driver::LANE_P1), "a Delay that is on: still on its channel, dry");
    assert_eq!(a.console(&l, Target::Nes2A03), Some(chip::driver::LANE_P1));
    assert_eq!(a.console(&l, Target::None), None);
    // The arrangement asks the same question (exports, marks, the rack).
    let mut arr = Arrangement::empty();
    arr.lanes[0].devices.insert(Device::new(1, DELAY), None);
    assert_eq!(arr.console(&arr.lanes[0], Target::Nes2A03), Some(0));
    assert_eq!(arr.console(&arr.lanes[1], Target::Nes2A03), Some(1), "the other tracks stay");
    arr.set_device_on(AutoOwner::Track(arr.lanes[0].id), 1, false);
    assert_eq!(arr.console(&arr.lanes[0], Target::Nes2A03), Some(0), "off: on its channel too");
}

/// An audio effect's envelopes reach the engine as its device's targets
/// (index into the kind's table, `FxActive` for Device On); a MIDI effect's,
/// a device the chain doesn't have and a device of another kind don't; on
/// the console (the Delay on or off: d-2026-12-10-39 (2)) none do; an
/// overridden one doesn't. The studio track is the Studio side's.
#[test]
fn an_audio_effects_envelopes_reach_the_engine_as_its_targets() {
    let t = Target::None;
    let mut a = Automation::default();
    let o = AutoOwner::Track(4);
    *a.edit(&(o, mix())) = env(&[(0, 0.0), (960, 100.0)]);
    *a.edit(&(o, "fx.delay.2.on".into())) = env(&[(0, 1.0), (1920, 0.0)]);
    *a.edit(&(o, "midi.chip_arp.1.rate".into())) = env(&[(0, 4.0)]);
    *a.edit(&(o, "fx.delay.7.mix".into())) = env(&[(0, 10.0)]);
    *a.edit(&(o, "fx.reverb.2.mix".into())) = env(&[(0, 20.0)]);
    *a.edit(&(o, "chip.duty".into())) = env(&[(0, 2.0)]);
    let (envs, pts) = a.engine_track(&lane(true), t);
    let mut got: Vec<(AutoTarget, Vec<(u32, f32)>)> = envs.iter().map(|e| (e.target, e.points(&pts).iter().map(|p| (p.tick, p.value)).collect())).collect();
    got.sort_by_key(|(t, _)| format!("{t:?}"));
    let mix_ix = DELAY.param_index("mix").unwrap() as u8;
    let mut want = vec![
        (AutoTarget::Chip(ParamId::Duty), vec![(0, 2.0)]),
        (AutoTarget::FxActive { device: 2 }, vec![(0, 1.0), (1920, 0.0)]),
        (AutoTarget::FxParam { device: 2, param: mix_ix }, vec![(0, 0.0), (960, 100.0)]),
    ];
    want.sort_by_key(|(t, _)| format!("{t:?}"));
    assert_eq!(got, want);
    // On the console, the Delay off or on: the track is on its channel,
    // which has no audio path.
    for on in [false, true] {
        let (envs, _) = a.engine_track(&lane(on), Target::FamicomVrc6);
        assert_eq!(envs.iter().map(|e| e.target).collect::<Vec<_>>(), [AutoTarget::Chip(ParamId::Duty)], "on: {on}");
    }
    // Overridden (the control moved by hand): the manual value plays.
    assert!(a.override_key(&(o, mix())));
    assert!(!a.engine_track(&lane(true), t).0.iter().any(|e| e.target == AutoTarget::FxParam { device: 2, param: mix_ix }));
}

/// Main's audio effects: their envelopes for the snapshot's Main chain.
#[test]
fn mains_effects_envelopes_reach_the_engine() {
    let mut chain = crate::devices::Chain::default();
    chain.insert(Device::new(3, Kind::Audio(AudioEffect::Limiter)), None);
    let mut a = Automation::default();
    *a.edit(&(AutoOwner::Main, "fx.limiter.3.ceiling".into())) = env(&[(0, -6.0), (960, 0.0)]);
    *a.edit(&(AutoOwner::Main, "fx.limiter.3.on".into())) = env(&[(0, 1.0)]);
    *a.edit(&(AutoOwner::Main, "fx.delay.3.mix".into())) = env(&[(0, 1.0)]);
    *a.edit(&(AutoOwner::Main, "main.gain".into())) = env(&[(0, -3.0)]);
    *a.edit(&(AutoOwner::Track(3), "fx.limiter.3.ceiling".into())) = env(&[(0, -1.0)]);
    let (envs, pts) = a.engine_main_fx(&chain);
    let targets: Vec<AutoTarget> = envs.iter().map(|e| e.target).collect();
    assert_eq!(targets, [AutoTarget::FxParam { device: 3, param: 0 }, AutoTarget::FxActive { device: 3 }]);
    assert_eq!(envs[0].points(&pts).iter().map(|p| p.value).collect::<Vec<_>>(), [-6.0, 0.0]);
    assert_eq!(a.engine_main(), [AutoPoint { tick: 0, value: -3.0, curve: 0.0 }], "Main's gain as before");
}

/// A MIDI effect's parameter is read at a tick (a note's start) from its
/// envelope, made a value it can hold; with no envelope, or overridden, the
/// device's own value; Device On reads 1 or 0.
#[test]
fn a_midi_effects_parameter_reads_its_envelope_at_the_note() {
    let l = lane(true);
    let arp = l.devices.get(1).copied().unwrap();
    let rate = ARP.param_index("rate");
    let o = AutoOwner::Track(4);
    let mut a = Automation::default();
    assert_eq!(a.midi_value(o, &arp, rate, 0.0), 1.0, "no automation: the device's");
    assert_eq!(a.midi_value(o, &arp, None, 0.0), 1.0, "on");
    *a.edit(&(o, "midi.chip_arp.1.rate".into())) = env(&[(0, 2.0), (960, 2.0), (960, 8.0), (1920, 40.0)]);
    *a.edit(&(o, "midi.chip_arp.1.on".into())) = env(&[(0, 1.0), (480, 0.2)]);
    assert_eq!(a.midi_value(o, &arp, rate, 100.0), 2.0);
    assert_eq!(a.midi_value(o, &arp, rate, 960.0), 8.0, "a jump: the later point");
    assert_eq!(a.midi_value(o, &arp, rate, 1919.0), 16.0, "clamped to its range");
    assert_eq!(a.midi_value(o, &arp, rate, 1000.0), 9.0, "on its whole steps (9.33 → 9)");
    assert_eq!(a.midi_value(o, &arp, None, 0.0), 1.0);
    assert_eq!(a.midi_value(o, &arp, None, 600.0), 0.0, "Device On automated off");
    assert!(a.override_key(&(o, "midi.chip_arp.1.rate".into())));
    assert_eq!(a.midi_value(o, &arp, rate, 960.0), 1.0, "overridden: the device's");
}

/// The registry: a track's devices after its own parameters, Main's after
/// Main's; their lanes show while the device is there.
#[test]
fn the_registry_and_the_lanes_have_the_devices() {
    let mut arr = Arrangement::new_project();
    let id = arr.lanes[0].id;
    let o = AutoOwner::Track(id);
    let own = registry_for(&arr.lanes, o).unwrap().len();
    let delay = arr.add_device(o, DELAY, None).unwrap();
    arr.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Reverb), None).unwrap();
    let reg = registry_for(&arr.lanes, o).unwrap();
    assert_eq!(reg.len(), own + 1 + DELAY.params().len());
    assert_eq!(reg[own].id, format!("fx.delay.{delay}.on"));
    assert!(Automation::param_of(&arr.lanes, o, &format!("fx.delay.{delay}.mix")).is_some());
    let main = registry_in(&arr, AutoOwner::Main).unwrap();
    assert_eq!(main.len(), 2 + 1 + Kind::Audio(AudioEffect::Reverb).params().len());
    assert_eq!(registry_for(&arr.lanes, AutoOwner::Main).unwrap().len(), 2, "Main's devices live outside `lanes`");
    // Show the Delay's Mix, and Main's Reverb's Mix.
    arr.set_auto_mode(true);
    let mix_at = reg.iter().position(|p| p.id == format!("fx.delay.{delay}.mix")).unwrap();
    arr.auto_lane_choose(0, 0, mix_at);
    assert_eq!(arr.auto_lanes(0), [format!("fx.delay.{delay}.mix")]);
    let rmix = main.iter().position(|p| p.id.ends_with(".mix")).unwrap();
    arr.auto_lane_choose(usize::MAX, 0, rmix);
    assert_eq!(arr.auto_lanes(usize::MAX), ["fx.reverb.1.mix"]);
    // The device goes: its lane isn't shown (nor counted).
    arr.remove_device(o, delay);
    assert!(arr.auto_lanes(0).is_empty());
}

/// The lane chooser lists the parameters by device (the reference's Device
/// and Control choosers: manual 26.5.2): the track's, then each device in
/// signal order after a separator, labeled "Device › Control"; picking one
/// shows its lane, which draws the device's value and reads in its unit.
#[test]
fn the_chooser_lists_parameters_by_device() {
    use crate::state::MenuAction;
    use crate::views::autolanes;
    let mut arr = Arrangement::new_project();
    let o = AutoOwner::Track(arr.lanes[0].id);
    let delay = arr.add_device(o, DELAY, None).unwrap();
    let arp = arr.add_device(o, ARP, None).unwrap();
    arr.set_device_param(o, delay, DELAY.param_index("mix").unwrap(), 35.0);
    arr.set_auto_mode(true);
    let menu = autolanes::chooser_menu(&arr, 0, 0);
    let labels: Vec<&str> = menu.iter().map(|m| m.label.as_str()).collect();
    let at = |l: &str| labels.iter().position(|x| *x == l).unwrap_or_else(|| panic!("{l} in {labels:?}"));
    // MIDI effects before the instrument's audio effects: signal order.
    let (arp_on, delay_on) = (at("Chip Arp \u{203A} Device On"), at("Delay \u{203A} Device On"));
    assert!(at("Mixer \u{203A} Volume") < arp_on && arp_on < at("Chip Arp \u{203A} Rate") && at("Chip Arp \u{203A} Hold") < delay_on);
    assert_eq!(menu[arp_on - 1].action, MenuAction::Separator);
    assert_eq!(menu[delay_on - 1].action, MenuAction::Separator);
    assert_eq!(menu.iter().filter(|m| m.action == MenuAction::Separator).count(), 3, "two devices and the last item's");
    assert_eq!(labels.last(), Some(&"Show Automated Parameters Only"));
    // The action carries the registry's index: choosing it shows the lane.
    let MenuAction::AutoParam(row, k, n) = menu[at("Delay \u{203A} Mix")].action else { panic!() };
    arr.auto_lane_choose(row, k, n);
    let g = autolanes::lanes(&arr).into_iter().find(|g| g.track == 0).unwrap();
    assert_eq!(g.param.id, format!("fx.delay.{delay}.mix"));
    assert_eq!(autolanes::lane_label(&g.param), "Delay \u{203A} Mix");
    assert!(!g.stepped, "continuous: a line");
    assert_eq!(autolanes::static_value(&arr, (0.0, 120.0), &g), 35.0, "the device's own value: the dashed line");
    assert_eq!(autolanes::value_text(&g.param, 35.0), "35 %");
    // An automated parameter says so in the chooser.
    *arr.automation.edit(&(o, g.param.id.to_string())) = env(&[(0, 10.0)]);
    assert!(autolanes::chooser_menu(&arr, 0, 0).iter().any(|m| m.label == "Delay \u{203A} Mix (automated)" && m.checked));
    // A switch and a choice read as words; a switch's lane draws steps.
    let arp_param = |key: &str| params::device_params(arr.chain(o).unwrap().get(arp).unwrap()).into_iter().find(|p| p.id.ends_with(key)).unwrap();
    assert_eq!(autolanes::value_text(&arp_param(".style"), 2.0), "Up-Down");
    assert_eq!(autolanes::value_text(&arp_param(".hold"), 1.0), "On");
    assert_eq!(autolanes::value_text(&arp_param(".on"), 0.0), "Off");
    assert_eq!(autolanes::value_text(&arp_param(".rate"), 3.0), "3 fr");
    let n = registry_in(&arr, o).unwrap().iter().position(|p| p.id == arp_param(".hold").id).unwrap();
    arr.auto_lane_choose(0, 0, n);
    assert!(autolanes::lanes(&arr).into_iter().find(|g| g.track == 0).unwrap().stepped, "a switch: steps");
}

/// A removed device's envelopes and lanes go (in the caller's same edit);
/// a moved one's follow it to its new chain and id.
#[test]
fn a_devices_automation_goes_and_moves_with_it() {
    let mut a = Automation::default();
    let (t4, t5) = (AutoOwner::Track(4), AutoOwner::Track(5));
    *a.edit(&(t4, "fx.delay.2.mix".into())) = env(&[(0, 10.0)]);
    *a.edit(&(t4, "fx.delay.2.on".into())) = env(&[(0, 1.0)]);
    *a.edit(&(t4, "fx.delay.3.mix".into())) = env(&[(0, 30.0)]);
    *a.edit(&(t4, "track.gain".into())) = env(&[(0, -6.0)]);
    a.shown.insert(t4, vec!["fx.delay.2.mix".into(), "track.gain".into()]);
    a.override_key(&(t4, "fx.delay.2.mix".into()));
    // Moved to track 5, where it is device 1.
    a.device_moved(t4, 2, t5, 1);
    assert_eq!(a.automated(t4), ["fx.delay.3.mix", "track.gain"]);
    assert_eq!(a.automated(t5), ["fx.delay.1.mix", "fx.delay.1.on"]);
    assert_eq!(a.get(&(t5, "fx.delay.1.mix".into())).unwrap().points, [Pt::new(0, 10.0)]);
    assert!(a.overridden.contains(&(t5, "fx.delay.1.mix".into())), "still overridden");
    assert_eq!(a.shown[&t4], ["track.gain"]);
    assert_eq!(a.shown[&t5], ["fx.delay.1.mix"]);
    // A reorder keeps its id: nothing moves.
    let before = a.clone();
    a.device_moved(t5, 1, t5, 1);
    assert_eq!(a, before);
    // Removed: only that device's go.
    assert!(a.device_gone(t5, 1));
    assert!(a.automated(t5).is_empty() && a.shown[&t5].is_empty() && a.overridden.is_empty());
    assert!(!a.device_gone(t5, 1), "nothing left to go");
    assert_eq!(a.automated(t4), ["fx.delay.3.mix", "track.gain"]);
}

/// A device's automation never reaches the checker's automation list (its
/// mark is K-07 on the device, DC8), nor counts as a studio feature.
#[test]
fn device_automation_is_not_a_track_parameter() {
    for id in ["fx.delay.2.mix", "fx.delay.2.on", "midi.chip_arp.1.rate"] {
        for kind in VoiceKind::ALL {
            assert!(!valid_for(id, kind, true) && !valid_for(id, kind, false), "{id}");
        }
        assert!(!studio_only(id));
    }
    let mut a = Automation::default();
    *a.edit(&(AutoOwner::Track(4), mix())) = env(&[(0, 0.0), (960, 100.0)]);
    assert_eq!(a.studio_feature(4, VoiceKind::Pulse), None);
    assert_eq!(a.console(&lane(false), Target::FamicomVrc6), Some(chip::driver::LANE_P1));
}

/// The song snapshot (what the editor and every render play): a K-07
/// track stays on its channel, dry (d-2026-12-10-39 (2)); the same part
/// with no channel (a studio part) is among the studio tracks with its
/// effect's envelope, and the rack has a voice slot for it.
#[test]
fn the_snapshot_plays_a_k07_track_dry_and_a_studio_part_with_its_envelopes() {
    let mut arr = Arrangement::empty();
    let o = AutoOwner::Track(arr.lanes[0].id);
    let before = arr.song_snapshot(Target::FamicomVrc6, 0);
    assert!(before.studio.is_empty());
    let id = arr.add_device(o, DELAY, None).unwrap();
    *arr.automation.edit(&(o, format!("fx.delay.{id}.mix"))) = env(&[(0, 0.0), (960, 100.0)]);
    assert!(arr.song_snapshot(Target::FamicomVrc6, 0).studio.is_empty(), "K-07: on its channel, dry");
    arr.lanes[0].channel = None;
    let snap = arr.song_snapshot(Target::FamicomVrc6, 0);
    assert_eq!(snap.studio.len(), 1);
    let s = &snap.studio[0];
    assert_eq!(s.id, arr.lanes[0].id);
    let targets: Vec<AutoTarget> = s.auto.iter().map(|e| e.target).collect();
    assert_eq!(targets, [AutoTarget::FxParam { device: id, param: DELAY.param_index("mix").unwrap() as u8 }]);
    assert_eq!(arr.rack_shape(Target::FamicomVrc6).iter().map(|r| r.id).collect::<Vec<_>>(), [arr.lanes[0].id]);
}
