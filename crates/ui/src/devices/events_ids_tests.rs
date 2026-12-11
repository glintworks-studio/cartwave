//! DCF1, owner decision d-2026-12-10-30 (j): a device's automation id names
//! the device by its own id in its chain (DC1), never by its place, so a
//! reorder keeps every envelope on its device, in the app, through undo and
//! through a save and a load.

use super::{apply, DeviceEvent};
use crate::automation::{AutoKey, AutoOwner, Envelope, Pt};
use crate::devices::{AudioEffect, Chain, Kind, MidiKind};
use crate::file;
use crate::history::{Doc, History, SongState};
use crate::params::DeviceParamId;
use crate::state::Arrangement;

const KINDS: [Kind; 4] = [Kind::Midi(MidiKind::Chord), Kind::Audio(AudioEffect::Delay), Kind::Audio(AudioEffect::Reverb), Kind::Audio(AudioEffect::Compressor)];

fn doc(a: &Arrangement) -> Doc {
    Doc::of(a, 120.0, engine::Params::default()).with_song(SongState::default())
}

/// Track 0 with a Chord, a Delay, a Reverb and a Compressor, each with its
/// first parameter automated at a level of its own (10, 20, 30, 40) and its
/// Device On automated. The envelopes by device id.
fn song(a: &mut Arrangement) -> (AutoOwner, Vec<(u32, Kind, AutoKey, f32)>) {
    let o = AutoOwner::Track(a.lanes[0].id);
    let mut out = Vec::new();
    for (i, kind) in KINDS.into_iter().enumerate() {
        let id = a.add_device(o, kind, None).unwrap();
        let p = kind.params()[0];
        let level = p.clamp(10.0 * (i + 1) as f32);
        let key = (o, DeviceParamId { kind, device: id, param: Some(0) }.id().to_string());
        *a.automation.edit(&key) = Envelope::new(vec![Pt::new(0, level)]);
        *a.automation.edit(&(o, DeviceParamId { kind, device: id, param: None }.id().to_string())) = Envelope::new(vec![Pt::new(0, 1.0)]);
        out.push((id, kind, key, level));
    }
    (o, out)
}

/// Each envelope names the device it was made for, wherever that device is
/// in the chain, with its own level.
fn each_envelope_on_its_device(a: &Arrangement, o: AutoOwner, devs: &[(u32, Kind, AutoKey, f32)], why: &str) {
    let chain: &Chain = a.chain(o).unwrap();
    for (id, kind, key, level) in devs {
        let named = DeviceParamId::parse(&key.1).unwrap().device_in(chain).map(|d| (d.id, d.kind));
        assert_eq!(named, Some((*id, *kind)), "{why}: {} names its {kind:?}", key.1);
        assert_eq!(a.automation.get(key).and_then(|e| e.value_at(0.0)), Some(*level), "{why}: {} keeps its level", key.1);
    }
    assert_eq!(a.automation.envs.len(), 2 * devs.len(), "{why}: no envelope added or lost");
}

fn order(a: &Arrangement, o: AutoOwner) -> Vec<u32> {
    a.chain(o).unwrap().iter().map(|d| d.id).collect()
}

#[test]
fn a_reorder_keeps_each_envelope_on_its_device() {
    let mut a = Arrangement::new_project();
    let (o, devs) = song(&mut a);
    let ids: Vec<u32> = devs.iter().map(|d| d.0).collect();
    let envs = a.automation.envs.clone();
    // The Compressor to the front of the audio effects, the Delay to the end.
    assert!(apply(&mut a, &DeviceEvent::Move { from: o, id: ids[3], to: o, at: 0 }));
    assert!(apply(&mut a, &DeviceEvent::Move { from: o, id: ids[1], to: o, at: 2 }));
    assert_eq!(order(&a, o), vec![ids[0], ids[3], ids[2], ids[1]], "setup: the audio effects reordered");
    assert_eq!(a.automation.envs, envs, "a reorder changes no id");
    each_envelope_on_its_device(&a, o, &devs, "after the reorder");
    // The engine is told by the same ids: each audio effect's envelope
    // targets its device's id.
    a.make_studio(0);
    let (envs, _) = a.automation.engine_track(&a.lanes[0], crate::state::Target::None);
    for (id, kind, ..) in devs.iter().filter(|d| !d.1.is_midi()) {
        assert!(envs.iter().any(|e| e.target == chip::auto::AutoTarget::FxParam { device: *id, param: 0 }), "{kind:?} {id}: {envs:?}");
    }
}

#[test]
fn undo_of_a_move_puts_the_device_back_with_its_envelopes() {
    let mut a = Arrangement::new_project();
    let (o, devs) = song(&mut a);
    let ids: Vec<u32> = devs.iter().map(|d| d.0).collect();
    let mut h = History::new(doc(&a));
    let before = order(&a, o);
    assert!(apply(&mut a, &DeviceEvent::Move { from: o, id: ids[1], to: o, at: 2 }));
    assert!(h.commit(doc(&a)));
    let after = order(&a, o);
    h.undo(doc(&a)).unwrap().apply_to(&mut a);
    assert_eq!(order(&a, o), before);
    each_envelope_on_its_device(&a, o, &devs, "after undo");
    h.redo(doc(&a)).unwrap().apply_to(&mut a);
    assert_eq!(order(&a, o), after);
    each_envelope_on_its_device(&a, o, &devs, "after redo");
}

#[test]
fn a_reordered_chain_saves_and_opens_with_its_ids_and_envelopes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut p = file::load(&root.join("docs/songs/v13/demo_band.cartwave")).unwrap();
    let (o, devs) = song(&mut p.arrangement);
    let ids: Vec<u32> = devs.iter().map(|d| d.0).collect();
    assert!(apply(&mut p.arrangement, &DeviceEvent::Move { from: o, id: ids[3], to: o, at: 0 }));
    // A gap in the ids, too: the Reverb removed (its envelopes with it).
    assert!(apply(&mut p.arrangement, &DeviceEvent::Remove { owner: o, id: ids[2] }));
    let kept: Vec<_> = devs.iter().filter(|d| d.0 != ids[2]).cloned().collect();
    let dir = std::env::temp_dir().join(format!("cartwave-dcf1-ids-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("reordered.cartwave");
    file::save(&p, &path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let back = file::load(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    for (id, kind, key, _) in &kept {
        assert!(text.contains(&key.1), "the file names {kind:?} by its id {id}: {}", key.1);
    }
    let lane = back.arrangement.lanes.iter().position(|l| AutoOwner::Track(l.id) == o).unwrap();
    assert_eq!(back.arrangement.lanes[lane].devices, p.arrangement.lanes[lane].devices, "the same devices, ids and order");
    assert_eq!(order(&back.arrangement, o), vec![ids[0], ids[3], ids[1]]);
    each_envelope_on_its_device(&back.arrangement, o, &kept, "after save and load");
}
