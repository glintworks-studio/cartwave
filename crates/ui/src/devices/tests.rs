//! DC1: the device model, its edits, and undo (each add, remove, move and
//! switch is one step of the history).

use super::events::{apply, DeviceEvent};
use super::*;
use crate::history::{Doc, History, SongState};

const ARP: Kind = Kind::Midi(MidiKind::ChipArp);
const CHORD: Kind = Kind::Midi(MidiKind::Chord);
const SCALE: Kind = Kind::Midi(MidiKind::Scale);
const COMP: Kind = Kind::Audio(AudioEffect::Compressor);
const DELAY: Kind = Kind::Audio(AudioEffect::Delay);
const REVERB: Kind = Kind::Audio(AudioEffect::Reverb);

fn song() -> Arrangement {
    Arrangement::new_project()
}

fn t(a: &Arrangement, i: usize) -> AutoOwner {
    AutoOwner::Track(a.lanes[i].id)
}

fn names(c: &Chain) -> Vec<&'static str> {
    c.iter().map(|d| d.kind.name()).collect()
}

fn doc(a: &Arrangement) -> Doc {
    Doc::of(a, 120.0, engine::Params::default()).with_song(SongState::default())
}

#[test]
fn every_kind_has_a_key_a_name_and_a_table_that_fits() {
    for k in Kind::ALL {
        assert_eq!(Kind::of_key(k.key()), Some(k));
        assert!(!k.params().is_empty() && k.params().len() <= MAX_PARAMS, "{}", k.name());
        for (i, p) in k.params().iter().enumerate() {
            assert!(p.min < p.max && (p.min..=p.max).contains(&p.default), "{} {}", k.name(), p.key);
            assert_eq!(p.clamp(p.default), p.default, "{} {}: the default is a value it can hold", k.name(), p.key);
            assert_eq!(k.param_index(p.key), Some(i), "{} {}: keys are unique", k.name(), p.key);
            if let Unit::Choice(o) = p.unit {
                assert_eq!(p.max as usize + 1, o.len());
            }
        }
    }
    // The audio effects are the checker's own.
    let audio: Vec<_> = Kind::ALL.iter().filter_map(|k| Device::new(1, *k).audio_effect()).collect();
    assert_eq!(audio, [AudioEffect::Compressor, AudioEffect::Limiter, AudioEffect::Delay, AudioEffect::Reverb]);
}

#[test]
fn a_track_runs_midi_effects_then_its_instrument_then_audio_effects() {
    let mut a = song();
    let o = t(&a, 0);
    // Added in a mixed order; each lands in its own list, appended.
    a.add_device(o, DELAY, None).unwrap();
    a.add_device(o, ARP, None).unwrap();
    a.add_device(o, COMP, None).unwrap();
    a.add_device(o, CHORD, None).unwrap();
    let c = a.chain(o).unwrap();
    assert_eq!(names(c), ["Chip Arp", "Chord", "Delay", "Compressor"]);
    assert_eq!((c.midi.len(), c.audio.len()), (2, 2));
    // `at` places a device within its own list.
    a.add_device(o, SCALE, Some(0)).unwrap();
    a.add_device(o, REVERB, Some(1)).unwrap();
    assert_eq!(names(a.chain(o).unwrap()), ["Scale", "Chip Arp", "Chord", "Delay", "Reverb", "Compressor"]);
    let ids: Vec<u32> = a.chain(o).unwrap().iter().map(|d| d.id).collect();
    let mut unique = ids.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "ids are unique in a chain: {ids:?}");
}

#[test]
fn main_takes_audio_effects_only() {
    let mut a = song();
    assert_eq!(a.add_device(AutoOwner::Main, CHORD, None), None);
    assert!(a.main_devices.is_empty());
    let id = a.add_device(AutoOwner::Main, COMP, None).unwrap();
    // A MIDI effect can't be moved there either; nothing changes.
    let arp = a.add_device(t(&a, 0), ARP, None).unwrap();
    let before = a.clone();
    assert_eq!(a.move_device(t(&a, 0), arp, AutoOwner::Main, 0), None);
    assert_eq!(a, before);
    assert_eq!(a.main_devices.audio[0].id, id);
    assert!(a.add_device(AutoOwner::Track(9999), COMP, None).is_none(), "no such track");
}

#[test]
fn a_new_device_is_on_with_its_defaults_and_values_are_clamped_to_their_steps() {
    let d = Device::new(1, DELAY);
    assert!(d.on);
    assert_eq!(d.value("feedback"), Some(50.0));
    assert_eq!(d.value("sync"), Some(1.0));
    let mut d = Device::new(1, ARP);
    let rate = ARP.param_index("rate").unwrap();
    assert!(d.set(rate, 3.4));
    assert_eq!(d.values[rate], 3.0, "frames are whole");
    assert!(d.set(rate, 99.0));
    assert_eq!(d.values[rate], 16.0);
    assert!(!d.set(rate, 16.0), "no change");
    assert!(d.set(rate, f32::NAN));
    assert_eq!(d.values[rate], 1.0, "not a number: the default");
    assert!(!d.set(MAX_PARAMS, 1.0), "no such parameter");
}

#[test]
fn the_checker_sees_the_devices_that_are_on() {
    let mut a = song();
    let o = t(&a, 0);
    let chord = a.add_device(o, CHORD, None).unwrap();
    a.add_device(o, ARP, None).unwrap();
    let delay = a.add_device(o, DELAY, None).unwrap();
    // Shifts on at +4, +7, +4 again (sounds once) and 0 (none), and +9
    // switched off: two notes added.
    for (n, v, on) in [(1, 4.0, 1.0), (2, 7.0, 1.0), (3, 4.0, 1.0), (4, 0.0, 1.0), (5, 9.0, 0.0)] {
        a.set_device_param(o, chord, CHORD.param_index(&format!("shift_{n}")).unwrap(), v);
        a.set_device_param(o, chord, CHORD.param_index(&format!("shift_{n}_on")).unwrap(), on);
    }
    let c = a.chain(o).unwrap();
    assert_eq!(c.checker_midi(), [MidiEffect::Chord { extra: 2 }, MidiEffect::ChipArp]);
    assert_eq!(c.checker_audio(), [AudioEffect::Delay]);
    a.set_device_on(o, delay, false);
    a.set_device_on(o, chord, false);
    let c = a.chain(o).unwrap();
    assert_eq!(c.checker_midi(), [MidiEffect::ChipArp], "off is like a temporary delete");
    assert!(c.checker_audio().is_empty());
}

#[test]
fn moving_reorders_within_a_list_and_carries_a_device_to_another_track() {
    let mut a = song();
    let (o0, o1) = (t(&a, 0), t(&a, 1));
    let comp = a.add_device(o0, COMP, None).unwrap();
    let delay = a.add_device(o0, DELAY, None).unwrap();
    let reverb = a.add_device(o0, REVERB, None).unwrap();
    assert!(apply(&mut a, &DeviceEvent::Move { from: o0, id: reverb, to: o0, at: 0 }));
    assert_eq!(names(a.chain(o0).unwrap()), ["Reverb", "Compressor", "Delay"]);
    assert!(!apply(&mut a, &DeviceEvent::Move { from: o0, id: reverb, to: o0, at: 0 }), "already there");
    assert!(apply(&mut a, &DeviceEvent::Move { from: o0, id: reverb, to: o0, at: 99 }));
    assert_eq!(names(a.chain(o0).unwrap()), ["Compressor", "Delay", "Reverb"], "past the end: last");
    // To track 2, which already has a device with the compressor's id.
    let other = a.add_device(o1, DELAY, None).unwrap();
    assert_eq!(other, comp);
    a.set_device_param(o0, comp, 0, -30.0);
    let moved = a.move_device(o0, comp, o1, 0).unwrap();
    assert_ne!(moved, other, "a fresh id in its new chain");
    assert_eq!(names(a.chain(o0).unwrap()), ["Delay", "Reverb"]);
    assert_eq!(names(a.chain(o1).unwrap()), ["Compressor", "Delay"]);
    assert_eq!(a.chain(o1).unwrap().get(moved).unwrap().value("threshold"), Some(-30.0), "its settings go with it");
    assert!(a.chain(o0).unwrap().get(delay).is_some());
}

#[test]
fn edits_that_cant_apply_change_nothing() {
    let mut a = song();
    let o = t(&a, 0);
    let before = a.clone();
    for e in [
        DeviceEvent::Remove { owner: o, id: 7 },
        DeviceEvent::SetOn { owner: o, id: 7, on: false },
        DeviceEvent::SetParam { owner: o, id: 7, param: 0, value: 1.0 },
        DeviceEvent::Move { from: o, id: 7, to: AutoOwner::Main, at: 0 },
        DeviceEvent::Add { owner: AutoOwner::Main, kind: SCALE, at: None },
        DeviceEvent::Add { owner: AutoOwner::Track(4242), kind: COMP, at: None },
    ] {
        assert!(!apply(&mut a, &e), "{e:?}");
    }
    assert_eq!(a, before);
}

#[test]
fn a_device_changes_the_songs_content_key() {
    let mut a = song();
    let target = crate::state::Target::FamicomVrc6;
    let k0 = a.content_key(target);
    let o = t(&a, 0);
    let id = a.add_device(o, DELAY, None).unwrap();
    let k1 = a.content_key(target);
    assert_ne!(k1, k0);
    a.set_device_on(o, id, false);
    assert_ne!(a.content_key(target), k1);
    a.remove_device(o, id);
    assert_eq!(a.content_key(target), k0, "back to the song without it");
    a.add_device(AutoOwner::Main, COMP, None);
    assert_ne!(a.content_key(target), k0, "Main's chain counts too");
}

/// Each edit through the event, committed: one undo step, and undo / redo
/// give exactly the chain before / after.
#[test]
fn add_remove_move_and_switch_are_each_one_undo_step() {
    let mut a = song();
    let (o0, o1) = (t(&a, 0), t(&a, 1));
    let mut h = History::new(doc(&a));
    let mut steps = Vec::new();
    let mut edit = |a: &mut Arrangement, h: &mut History, e: DeviceEvent| {
        let before = a.clone();
        assert!(apply(a, &e), "{e:?}");
        assert!(h.commit(doc(a)), "{e:?} is a step");
        steps.push((before, a.clone()));
    };
    edit(&mut a, &mut h, DeviceEvent::Add { owner: o0, kind: COMP, at: None });
    edit(&mut a, &mut h, DeviceEvent::Add { owner: o0, kind: DELAY, at: None });
    edit(&mut a, &mut h, DeviceEvent::Add { owner: AutoOwner::Main, kind: REVERB, at: None });
    let ids: Vec<u32> = a.chain(o0).unwrap().iter().map(|d| d.id).collect();
    edit(&mut a, &mut h, DeviceEvent::Move { from: o0, id: ids[1], to: o0, at: 0 });
    edit(&mut a, &mut h, DeviceEvent::Move { from: o0, id: ids[0], to: o1, at: 0 });
    edit(&mut a, &mut h, DeviceEvent::SetOn { owner: AutoOwner::Main, id: 1, on: false });
    edit(&mut a, &mut h, DeviceEvent::SetParam { owner: o1, id: 1, param: 0, value: -12.0 });
    edit(&mut a, &mut h, DeviceEvent::Remove { owner: o0, id: ids[1] });
    assert_eq!(h.steps(), (steps.len(), 0));
    // Undo walks back one edit at a time.
    for (before, after) in steps.iter().rev() {
        assert_eq!(&a, after);
        let d = h.undo(doc(&a)).expect("a step to undo");
        d.apply_to(&mut a);
        assert_eq!(a.lanes, before.lanes);
        assert_eq!(a.main_devices, before.main_devices);
    }
    assert!(!a.has_devices());
    // Redo walks forward again.
    for (_, after) in &steps {
        let d = h.redo(doc(&a)).expect("a step to redo");
        d.apply_to(&mut a);
        assert_eq!(a.lanes, after.lanes);
        assert_eq!(a.main_devices, after.main_devices);
    }
}
