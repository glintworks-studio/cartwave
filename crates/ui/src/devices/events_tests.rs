//! DCF1: a device's automation goes with the device (device-chain spec §6).
//! Removing a device through its event takes its envelopes, overrides and
//! shown lanes too, in the same undo step; moving it takes them along; a
//! new device that later gets a removed device's id starts with none.

use super::{apply, DeviceEvent};
use crate::automation::AutoOwner;
use crate::automation::{AutoKey, Envelope, Pt};
use crate::devices::{AudioEffect, Kind, MidiKind};
use crate::history::{Doc, History, SongState};
use crate::params::DeviceParamId;
use crate::state::Arrangement;

const DELAY: Kind = Kind::Audio(AudioEffect::Delay);
const REVERB: Kind = Kind::Audio(AudioEffect::Reverb);
const CHORD: Kind = Kind::Midi(MidiKind::Chord);

fn doc(a: &Arrangement) -> Doc {
    Doc::of(a, 120.0, engine::Params::default()).with_song(SongState::default())
}

fn t(a: &Arrangement, i: usize) -> AutoOwner {
    AutoOwner::Track(a.lanes[i].id)
}

/// `kind`'s parameter `name` (`None`: Device On) of device `id` on `owner`.
fn key(owner: AutoOwner, kind: Kind, id: u32, name: Option<&str>) -> AutoKey {
    let param = name.map(|n| kind.param_index(n).unwrap());
    (
        owner,
        DeviceParamId {
            kind,
            device: id,
            param,
        }
        .id()
        .to_string(),
    )
}

fn ramp() -> Envelope {
    Envelope::new(vec![
        Pt::new(0, 0.0),
        Pt::new(crate::state::TICKS_PER_BAR, 100.0),
    ])
}

/// A device of `kind` on `owner` with its Mix (or first parameter) and its
/// Device On automated, its lane shown, its Device On overridden.
fn automated(a: &mut Arrangement, owner: AutoOwner, kind: Kind) -> (u32, Vec<AutoKey>) {
    let id = a.add_device(owner, kind, None).unwrap();
    let p = kind.params()[0].key;
    let keys = vec![key(owner, kind, id, Some(p)), key(owner, kind, id, None)];
    for k in &keys {
        *a.automation.edit(k) = ramp();
    }
    a.automation
        .shown
        .entry(owner)
        .or_default()
        .push(keys[0].1.clone());
    a.automation.overridden.insert(keys[1].clone());
    (id, keys)
}

fn device_keys(a: &Arrangement) -> Vec<AutoKey> {
    a.automation
        .envs
        .keys()
        .filter(|(_, k)| DeviceParamId::parse(k).is_some())
        .cloned()
        .collect()
}

#[test]
fn a_removed_devices_automation_goes_with_it_in_one_undo_step() {
    for owner_of in [|a: &Arrangement| t(a, 0), |_: &Arrangement| AutoOwner::Main] {
        let mut a = Arrangement::new_project();
        let o = owner_of(&a);
        let kind = if o == AutoOwner::Main { REVERB } else { DELAY };
        let (id, keys) = automated(&mut a, o, kind);
        // Another device's and the track's own automation stay.
        let (other, other_keys) = automated(&mut a, o, kind);
        let mut h = History::new(doc(&a));
        let before = a.clone();

        assert!(apply(&mut a, &DeviceEvent::Remove { owner: o, id }));
        for k in &keys {
            assert!(a.automation.get(k).is_none(), "{k:?} went with the device");
            assert!(
                !a.automation.overridden.contains(k),
                "{k:?}'s override went"
            );
        }
        assert!(
            !a.automation
                .shown
                .get(&o)
                .is_some_and(|s| s.contains(&keys[0].1)),
            "its lane went"
        );
        assert_eq!(
            device_keys(&a),
            {
                let mut k = other_keys.clone();
                k.sort();
                k
            },
            "the other {kind:?} ({other}) keeps its own"
        );
        assert!(h.commit(doc(&a)), "one step");
        let after = a.clone();

        // Undo: the device and its envelopes are back together.
        h.undo(doc(&a)).unwrap().apply_to(&mut a);
        assert_eq!(a.chain(o), before.chain(o));
        assert_eq!(
            a.automation.envs, before.automation.envs,
            "undo brings the envelopes back"
        );
        // Redo: both gone again.
        h.redo(doc(&a)).unwrap().apply_to(&mut a);
        assert_eq!(a.chain(o), after.chain(o));
        assert_eq!(a.automation.envs, after.automation.envs);
        assert_eq!(h.steps(), (1, 0));
    }
}

/// The removed device was the chain's last, so a new one of its kind gets
/// its id (`fresh_id` is max + 1): it starts with no automation.
#[test]
fn a_new_device_of_the_same_kind_starts_with_no_automation() {
    let mut a = Arrangement::new_project();
    let o = t(&a, 0);
    let (id, _) = automated(&mut a, o, DELAY);
    assert!(apply(&mut a, &DeviceEvent::Remove { owner: o, id }));
    assert!(apply(
        &mut a,
        &DeviceEvent::Add {
            owner: o,
            kind: DELAY,
            at: None
        }
    ));
    let new = a.chain(o).unwrap().audio[0].id;
    assert_eq!(new, id, "setup: the new Delay has the removed one's id");
    assert!(device_keys(&a).is_empty(), "{:?}", device_keys(&a));
    assert!(a.automation.automated(o).is_empty());
    assert!(!a
        .automation
        .shown
        .get(&o)
        .is_some_and(|s| s.iter().any(|k| DeviceParamId::parse(k).is_some())));
    // MIDI effects alike.
    let (cid, _) = automated(&mut a, o, CHORD);
    assert!(apply(&mut a, &DeviceEvent::Remove { owner: o, id: cid }));
    assert!(apply(
        &mut a,
        &DeviceEvent::Add {
            owner: o,
            kind: CHORD,
            at: None
        }
    ));
    assert!(device_keys(&a).is_empty());
}

#[test]
fn a_moved_devices_automation_follows_it_and_undo_brings_it_back() {
    let mut a = Arrangement::new_project();
    let (o0, o1) = (t(&a, 0), t(&a, 1));
    let (id, keys) = automated(&mut a, o0, DELAY);
    // Track 1 already has a device with that id: the Delay gets a new one.
    let (theirs, their_keys) = automated(&mut a, o1, REVERB);
    assert_eq!(theirs, id);
    let mut h = History::new(doc(&a));
    let before = a.clone();

    assert!(apply(
        &mut a,
        &DeviceEvent::Move {
            from: o0,
            id,
            to: o1,
            at: 0
        }
    ));
    let new = a
        .chain(o1)
        .unwrap()
        .audio
        .iter()
        .find(|d| d.kind == DELAY)
        .unwrap()
        .id;
    assert_ne!(new, id);
    let moved = [
        key(o1, DELAY, new, Some(DELAY.params()[0].key)),
        key(o1, DELAY, new, None),
    ];
    for (old, k) in keys.iter().zip(&moved) {
        assert!(a.automation.get(old).is_none(), "{old:?} left track 0");
        assert_eq!(
            a.automation.get(k),
            before.automation.get(old),
            "{k:?} follows the Delay"
        );
    }
    assert!(
        a.automation.overridden.contains(&moved[1]),
        "its override follows"
    );
    assert!(
        a.automation.shown[&o1].contains(&moved[0].1),
        "its lane follows"
    );
    for k in &their_keys {
        assert_eq!(
            a.automation.get(k),
            before.automation.get(k),
            "the Reverb's stay its own"
        );
    }
    assert!(h.commit(doc(&a)));
    h.undo(doc(&a)).unwrap().apply_to(&mut a);
    assert_eq!(
        (a.chain(o0), a.chain(o1)),
        (before.chain(o0), before.chain(o1))
    );
    assert_eq!(
        a.automation.envs, before.automation.envs,
        "undo puts the envelopes back on track 0"
    );

    // A reorder in one chain keeps the id and the envelopes.
    let (second, _) = automated(&mut a, o0, REVERB);
    let envs = a.automation.envs.clone();
    assert!(apply(
        &mut a,
        &DeviceEvent::Move {
            from: o0,
            id: second,
            to: o0,
            at: 0
        }
    ));
    assert_eq!(a.automation.envs, envs);

    // To Main: Main's Delay plays the envelopes.
    assert!(apply(
        &mut a,
        &DeviceEvent::Move {
            from: o0,
            id,
            to: AutoOwner::Main,
            at: 0
        }
    ));
    let on_main = a.main_devices.audio[0].id;
    assert_eq!(
        a.automation
            .get(&key(AutoOwner::Main, DELAY, on_main, None)),
        before.automation.get(&keys[1])
    );
    assert!(
        !a.automation.engine_main_fx(&a.main_devices).0.is_empty(),
        "Main gives the moved Delay's envelope to the engine"
    );
}

/// An edit that doesn't apply changes no automation.
#[test]
fn an_edit_that_does_not_apply_leaves_the_automation() {
    let mut a = Arrangement::new_project();
    let o = t(&a, 0);
    let (id, _) = automated(&mut a, o, CHORD);
    let envs = a.automation.envs.clone();
    assert!(!apply(
        &mut a,
        &DeviceEvent::Remove {
            owner: o,
            id: id + 7
        }
    ));
    assert!(
        !apply(
            &mut a,
            &DeviceEvent::Move {
                from: o,
                id,
                to: AutoOwner::Main,
                at: 0
            }
        ),
        "a MIDI effect can't go to Main"
    );
    assert_eq!(a.automation.envs, envs);
}
