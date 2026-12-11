//! DC3: the device chain wired through. A track's MIDI effects rewrite its
//! notes once, and the editor's snapshot, the checker and the NSF, NSFe and
//! ROM exports read that one list; a project with no devices, or with MIDI
//! effects that change nothing (every device is the identity until DC5-DC7),
//! plays, checks and exports exactly as before. A track's or Main's audio
//! effects in the UI become the engine's chain (DC2's interface).

use std::sync::Arc;
use ui::automation::AutoOwner;
use ui::checker::adapter::{self, ChainNote};
use ui::checker::Note;
use ui::devices::engine_map::{self, FxSync};
use ui::devices::events::{apply, DeviceEvent};
use ui::devices::{midi, AudioEffect, Kind, MidiKind};
use ui::file::{self, Project};
use ui::state::{Arrangement, Target};
use ui::{export, hw_export, render};

fn songs() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs")
}

/// The format-13 songs (locked and studio tracks, automation, tempo, VRC6)
/// and their recorded hashes: (name, project, render hash, export hash,
/// channels), from docs/songs/v13/HASHES.txt.
fn v13() -> Vec<(String, Project, u64, u64, u16)> {
    let text = std::fs::read_to_string(songs().join("v13/HASHES.txt")).unwrap();
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("(\"")?.strip_suffix("),").map(str::to_string))
        .map(|row| {
            let mut it = row.split(", ");
            let name = it.next().unwrap().trim_end_matches('"').to_string();
            let hex = |s: &str| u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap();
            let (r, x, c) = (hex(it.next().unwrap()), hex(it.next().unwrap()), it.next().unwrap().parse().unwrap());
            let p = file::from_str(&std::fs::read_to_string(songs().join("v13").join(format!("{name}.{}", file::EXTENSION))).unwrap()).unwrap();
            (name, p, r, x, c)
        })
        .collect()
}

/// `p` with every MIDI effect on every track (Chip Arp, Chord, Scale, and a
/// Chord switched off), each at its defaults, except Scale on Chromatic (its
/// settings that move no note; DC7).
fn with_midi_effects(p: &Project) -> Project {
    let mut q = p.clone();
    let a = &mut q.arrangement;
    for id in a.lanes.iter().map(|l| l.id).collect::<Vec<_>>() {
        let t = AutoOwner::Track(id);
        for k in [MidiKind::ChipArp, MidiKind::Chord, MidiKind::Scale, MidiKind::Chord] {
            assert!(apply(a, &DeviceEvent::Add { owner: t, kind: Kind::Midi(k), at: None }));
        }
        let off = a.lanes.iter().find(|l| l.id == id).unwrap().devices.midi[3].id;
        assert!(apply(a, &DeviceEvent::SetOn { owner: t, id: off, on: false }));
        // DC7: Scale's do-nothing setting is Chromatic (every note is in it).
        let scale = a.lanes.iter().find(|l| l.id == id).unwrap().devices.midi[2].id;
        let (param, value) = (Kind::Midi(MidiKind::Scale).param_index("scale").unwrap(), ui::scales::CHROMATIC as f32);
        assert!(apply(a, &DeviceEvent::SetParam { owner: t, id: scale, param, value }));
    }
    q
}

fn render_secs(p: &Project) -> f64 {
    p.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / p.bpm as f64 + 1.0
}

/// A track takes the rewrite's path only with a MIDI effect on: a device
/// switched off, or an audio effect, leaves its notes on today's path.
#[test]
fn a_device_that_is_off_leaves_the_written_path() {
    let (_, mut p, ..) = v13().remove(0);
    let a = &mut p.arrangement;
    let t = AutoOwner::Track(a.lanes[0].id);
    let id = a.add_device(t, Kind::Midi(MidiKind::Chord), None).unwrap();
    let clips = a.resolved_clips().to_vec();
    assert!(midi::played(a, &clips, 0, adapter::MIDI_CHAIN).is_some(), "a MIDI effect on: the rewrite's path");
    assert!(a.set_device_on(t, id, false));
    assert!(!midi::active(&a.lanes[0]));
    assert_eq!(midi::played(a, &clips, 0, adapter::MIDI_CHAIN), None, "all off: today's path");
    // Audio effects alone don't rewrite notes.
    a.add_device(t, Kind::Audio(AudioEffect::Delay), None).unwrap();
    assert_eq!(midi::played(a, &a.resolved_clips(), 0, adapter::MIDI_CHAIN), None);
}

/// The exit: MIDI effects that change nothing change nothing anywhere. On
/// every format-13 song, with every MIDI effect on every track: the same
/// engine snapshot, the same checker song, the recorded render and export
/// hashes, and the same NSF, NSFe and ROM bytes (or the same refusal).
#[test]
fn identity_midi_effects_change_nothing_editor_checker_or_export() {
    let rows = v13();
    assert_eq!(rows.len(), 8);
    let mut bad = Vec::new();
    for (name, p, render_hash, export_hash, ch) in &rows {
        let q = with_midi_effects(p);
        assert!(q.arrangement.lanes.iter().all(midi::active), "{name}: setup");
        let target = p.target;
        // The rewrite's path with a chain that changes nothing (the checker's
        // `written`): exactly today's snapshot, whatever the devices become.
        if q.arrangement.song_snapshot_with(target, 7, adapter::written) != p.arrangement.song_snapshot(target, 7) {
            bad.push(format!("{name}: the engine's snapshot through an identity chain differs"));
        }
        // The app's devices, each the identity until DC5-DC7: from here on
        // this checks the app's own chain (those tickets set their device's
        // do-nothing settings in `with_midi_effects`).
        if q.arrangement.song_snapshot(target, 7) != p.arrangement.song_snapshot(target, 7) {
            bad.push(format!("{name}: the engine's snapshot differs"));
        }
        for t in Target::ALL {
            if adapter::song_of(&q.arrangement, t, p.master_db, true) != adapter::song_of(&p.arrangement, t, p.master_db, true) {
                bad.push(format!("{name}: the checker's song differs under {t:?}"));
            }
        }
        let (x, c) = export::render_channels(&q);
        let got = (render::hash(&render::render(&q, render_secs(&q))), render::hash(&x), c);
        if got != (*render_hash, *export_hash, *ch) {
            bad.push(format!("{name}: renders {got:x?}, recorded {:x?}", (render_hash, export_hash, ch)));
        }
        for t in [hw_export::Target::Nsf, hw_export::Target::Nsfe, hw_export::Target::Rom] {
            let meta = hw_export::meta_for("Song");
            let (a, b) = (hw_export::export(&q, t, false, &meta).map(|x| x.bytes), hw_export::export(p, t, false, &meta).map(|x| x.bytes));
            if a != b {
                bad.push(format!("{name}: the {t:?} export differs ({:?} vs {:?})", a.as_ref().map(Vec::len), b.as_ref().map(Vec::len)));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A chain that moves and makes notes (what DC5-DC7's devices will do):
/// one octave up, a beat later, and on a studio track a fifth added, made by
/// the track's first MIDI effect. Pure, as a `MidiChain` must be.
fn toy_chain(a: &Arrangement, ix: usize, notes: &[Note]) -> Vec<ChainNote> {
    let studio = a.lanes[ix].channel.is_none();
    let by = a.lanes[ix].devices.midi.first().map(|d| d.id);
    let mut out = Vec::new();
    for (source, n) in notes.iter().enumerate() {
        let moved = Note { start: n.start + ui::state::PPQ as u64, pitch: n.pitch.saturating_add(12).min(120), ..*n };
        out.push(ChainNote { note: moved, source, made_by: None });
        if studio {
            out.push(ChainNote { note: Note { pitch: moved.pitch.saturating_add(7).min(127), ..moved }, source, made_by: by });
        }
    }
    out
}

/// (start, end, pitch, volume), sorted: what a track plays.
fn plays(v: impl Iterator<Item = (u64, u64, u8, Option<u8>)>) -> Vec<(u64, u64, u8, Option<u8>)> {
    let mut v: Vec<_> = v.collect();
    v.sort();
    v
}

/// Editor = checker through the seam, with a chain that does change the
/// notes: on locked and studio tracks the engine's snapshot plays exactly
/// the notes the checker judges, a moved note keeps its clip's instrument,
/// and a track with no MIDI effect on is untouched.
#[test]
fn the_editor_plays_the_notes_the_checker_reads() {
    for (name, p, ..) in v13() {
        let mut a = p.arrangement.clone();
        let target = p.target;
        // MIDI effects on every other track; the rest stay as written.
        let ids: Vec<u32> = a.lanes.iter().map(|l| l.id).step_by(2).collect();
        for &id in &ids {
            a.add_device(AutoOwner::Track(id), Kind::Midi(MidiKind::Scale), None).unwrap();
        }
        let snap = a.song_snapshot_with(target, 1, toy_chain);
        let plain = p.arrangement.song_snapshot(target, 1);
        // The checker's input to a chain: its song through the identity
        // (the app's chain today) is its written notes.
        let (song, _) = adapter::song_of(&p.arrangement, target, p.master_db, true);
        for (ix, l) in a.lanes.iter().enumerate() {
            let chain = ids.contains(&l.id);
            let editor = match a.console(l, target) {
                Some(c) => plays(snap.lanes[c].iter().map(|n| (n.start as u64, n.end as u64, n.pitch, n.volume))),
                None => plays(snap.studio.iter().find(|s| s.id == l.id).unwrap().notes.iter().map(|n| (n.start as u64, n.end as u64, n.pitch, n.volume))),
            };
            let before = match a.console(l, target) {
                Some(c) => plays(plain.lanes[c].iter().map(|n| (n.start as u64, n.end as u64, n.pitch, n.volume))),
                None => plays(plain.studio.iter().find(|s| s.id == l.id).unwrap().notes.iter().map(|n| (n.start as u64, n.end as u64, n.pitch, n.volume))),
            };
            if !chain {
                assert_eq!(editor, before, "{name} track {ix}: no MIDI effect, as written");
                continue;
            }
            // The checker's notes through the same chain.
            let written = midi::written(&a.resolved_clips(), ix);
            let checker = plays(toy_chain(&a, ix, &written.notes).into_iter().map(|c| (c.note.start, c.note.start + c.note.len, c.note.pitch, c.note.volume)).filter(|n| n.1 > n.0));
            assert_eq!(editor, checker, "{name} track {ix}: the editor plays what the checker reads");
            let given: Vec<(u64, u64, u8, Option<u8>)> = song.tracks[ix].notes.iter().map(|n| (n.start, n.len, n.pitch, n.volume)).collect();
            let mine: Vec<(u64, u64, u8, Option<u8>)> = written.notes.iter().map(|n| (n.start, n.len, n.pitch, n.volume)).collect();
            assert_eq!(given, mine, "{name} track {ix}: the checker gives a chain the same notes, in the same order");
            if !before.is_empty() {
                assert_ne!(editor, before, "{name} track {ix}: the chain moved its notes");
            }
            // A locked track's moved notes keep their clips' instruments.
            if let Some(c) = a.console(l, target) {
                let insts = |v: &[engine::chip::driver::Note]| {
                    let mut i: Vec<u8> = v.iter().map(|n| n.inst).collect();
                    i.sort();
                    i
                };
                assert_eq!(insts(&snap.lanes[c]), insts(&plain.lanes[c]), "{name} track {ix}: instruments");
            }
        }
    }
}

/// The UI's audio effects become the engine's chain: adding one through the
/// UI's own edit (`DeviceEvent`) makes the command that attaches it (DC2's
/// swap), which puts it on the track's engine chain; live edits write the
/// same controls; only structure changes send a new chain.
#[test]
fn an_audio_effect_added_in_the_ui_reaches_the_engines_chain() {
    let (name, mut p, ..) = v13().into_iter().find(|(n, ..)| n == "v7_studio_demo").unwrap();
    let rate = render::SAMPLE_RATE as f64;
    let target = p.target;
    let ix = p.arrangement.lanes.iter().position(|l| p.arrangement.console(l, target).is_none()).expect("a studio track");
    let id = p.arrangement.lanes[ix].id;
    let t = AutoOwner::Track(id);
    let mut sync = FxSync::new();
    let first = sync.sync(&p.arrangement, target, rate);
    assert!(first.iter().all(|c| matches!(c, engine::Command::TrackFx { fx: None, .. } | engine::Command::MainFx(None))), "{name}: a fresh engine is told no track has effects");
    assert!(sync.sync(&p.arrangement, target, rate).is_empty(), "nothing changed, nothing sent");

    assert!(apply(&mut p.arrangement, &DeviceEvent::Add { owner: t, kind: Kind::Audio(AudioEffect::Compressor), at: None }));
    assert!(apply(&mut p.arrangement, &DeviceEvent::Add { owner: t, kind: Kind::Audio(AudioEffect::Reverb), at: None }));
    let cmds = sync.sync(&p.arrangement, target, rate);
    assert_eq!(cmds.len(), 1, "one chain for the track");

    // The engine's side: the offline mixdown runs the same swap as the audio
    // thread (`Mixdown::set_track_fx`).
    let heard = ui::tracks::audible(&p.arrangement, &p.mute, &p.solo);
    let (mut m, snap) = ui::offline::mixdown(&p, render::SAMPLE_RATE, &heard, true);
    let mut dry = vec![0.0f32; 4096];
    let (mut m0, _) = ui::offline::mixdown(&p, render::SAMPLE_RATE, &heard, true);
    m0.render(&snap, &mut dry);
    for c in cmds {
        match c {
            engine::Command::TrackFx { id: got, fx } => {
                assert_eq!(got, id);
                assert!(m.set_track_fx(got, fx).is_none());
            }
            _ => panic!("only the track's chain"),
        }
    }
    let ui_ids: Vec<u32> = p.arrangement.lanes[ix].devices.audio.iter().map(|d| d.id).collect();
    let fx = m.rack.track_mut(id).unwrap().fx().expect("the track has its chain in the engine");
    let got: Vec<(u32, engine::FxKind)> = fx.chain.devices.iter().map(|d| (d.id, d.kind())).collect();
    assert_eq!(got, vec![(ui_ids[0], engine::FxKind::Compressor), (ui_ids[1], engine::FxKind::Reverb)]);
    // It plays: the stubs pass the sound through (DC2's null bound).
    let mut wet = vec![0.0f32; 4096];
    m.render(&snap, &mut wet);
    let diff = dry.iter().zip(&wet).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
    assert!(diff < 1e-6, "pass-through chain: max diff {diff}");

    // Live edits: no command, the controls change.
    let ctl = Arc::clone(&sync.track(id).unwrap()[1].ctl);
    let mix = Kind::Audio(AudioEffect::Reverb).param_index("mix").unwrap();
    assert!(apply(&mut p.arrangement, &DeviceEvent::SetParam { owner: t, id: ui_ids[1], param: mix, value: 25.0 }));
    assert!(apply(&mut p.arrangement, &DeviceEvent::SetOn { owner: t, id: ui_ids[1], on: false }));
    assert!(sync.sync(&p.arrangement, target, rate).is_empty(), "a switch or a parameter sends no chain");
    assert_eq!((ctl.param(mix), ctl.on()), (25.0, false));

    // A move is a new chain; the devices keep their controls.
    assert!(apply(&mut p.arrangement, &DeviceEvent::Move { from: t, id: ui_ids[1], to: t, at: 0 }));
    let cmds = sync.sync(&p.arrangement, target, rate);
    assert_eq!(cmds.len(), 1);
    assert!(Arc::ptr_eq(&sync.track(id).unwrap()[0].ctl, &ctl), "the Reverb keeps its controls (and its state in the engine)");
    // A new sample rate rebuilds.
    assert_eq!(sync.sync(&p.arrangement, target, 44_100.0).len(), 1);

    // Main.
    assert!(apply(&mut p.arrangement, &DeviceEvent::Add { owner: AutoOwner::Main, kind: Kind::Audio(AudioEffect::Limiter), at: None }));
    let cmds = sync.sync(&p.arrangement, target, 44_100.0);
    assert!(matches!(cmds.as_slice(), [engine::Command::MainFx(Some(c))] if c.devices.len() == 1 && c.devices[0].kind() == engine::FxKind::Limiter));
    let lim = p.arrangement.main_devices.audio[0].id;
    assert!(apply(&mut p.arrangement, &DeviceEvent::Remove { owner: AutoOwner::Main, id: lim }));
    assert!(matches!(sync.sync(&p.arrangement, target, 44_100.0).as_slice(), [engine::Command::MainFx(None)]));

    // The track's last effects removed: an empty chain, then nothing.
    for d in ui_ids {
        assert!(apply(&mut p.arrangement, &DeviceEvent::Remove { owner: t, id: d }));
    }
    let cmds = sync.sync(&p.arrangement, target, 44_100.0);
    assert!(matches!(cmds.as_slice(), [engine::Command::TrackFx { fx: Some(f), .. }] if f.chain.is_empty()));
    assert!(sync.sync(&p.arrangement, target, 44_100.0).is_empty());

    // A new project: the engine is told again.
    sync.forget();
    assert!(!sync.sync(&p.arrangement, target, 44_100.0).is_empty());
}

/// K-07 (device-chain spec §5; owner, d-2026-12-10-39 (2)): a console track
/// with an audio effect stays on its channel and plays dry: no engine chain,
/// the effect on or off; the same part with no channel (a studio part) gets
/// its chain. A project's
/// offline render gets the chains of its studio tracks and Main, and none for
/// devices all off.
#[test]
fn a_console_track_plays_dry_a_studio_part_gets_its_chain_and_offline_follows_the_switches() {
    let rows = v13();
    let (_, mut p, ..) = rows.into_iter().find(|(n, ..)| n == "v10_locked_automation").unwrap();
    let target = p.target;
    let ix = p.arrangement.lanes.iter().position(|l| p.arrangement.console(l, target).is_some()).expect("a console track");
    let id = p.arrangement.lanes[ix].id;
    let t = AutoOwner::Track(id);
    let delay = p.arrangement.add_device(t, Kind::Audio(AudioEffect::Delay), None).unwrap();

    // On: still on its channel (K-07: the effect is left out), no chain.
    assert!(p.arrangement.console(&p.arrangement.lanes[ix], target).is_some(), "an effect that is on: on its channel, dry");
    let mut sync = FxSync::new();
    let cmds = sync.sync(&p.arrangement, target, 48_000.0);
    assert!(!cmds.iter().any(|c| matches!(c, engine::Command::TrackFx { id: i, fx: Some(_) } if *i == id)), "no chain for a console track");
    // The same part as a studio part (no channel): its chain is sent.
    let mut studio = p.clone();
    studio.arrangement.lanes[ix].channel = None;
    let mut sync = FxSync::new();
    let cmds = sync.sync(&studio.arrangement, target, 48_000.0);
    assert!(cmds.iter().any(|c| matches!(c, engine::Command::TrackFx { id: i, fx: Some(_) } if *i == id)), "the studio part's chain is sent");
    assert_eq!(sync.track(id).map(|d| d.iter().map(|x| x.id).collect::<Vec<_>>()), Some(vec![delay]));

    // Off: on its channel (a temporary delete, manual 23.2.1), no chain.
    assert!(p.arrangement.set_device_on(t, delay, false));
    assert!(p.arrangement.console(&p.arrangement.lanes[ix], target).is_some(), "off: on its channel");
    let mut fresh = FxSync::new();
    let cmds = fresh.sync(&p.arrangement, target, 48_000.0);
    assert!(cmds.iter().all(|c| matches!(c, engine::Command::TrackFx { fx: None, .. } | engine::Command::MainFx(None))), "no chain for a console track");
    assert!(fresh.track(id).is_none());
    let mut m = engine::Mixdown::new(48_000.0);
    engine_map::attach(&mut m, &p.arrangement, target, 48_000.0);
    assert!(m.main_fx().is_none());

    // Offline: Main's devices all off → no chain (as deleting them).
    let lim = p.arrangement.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    let mut m = engine::Mixdown::new(48_000.0);
    engine_map::attach(&mut m, &p.arrangement, target, 48_000.0);
    assert!(m.main_fx().is_some_and(|c| c.devices.len() == 1));
    assert!(p.arrangement.set_device_on(AutoOwner::Main, lim, false));
    let mut m = engine::Mixdown::new(48_000.0);
    engine_map::attach(&mut m, &p.arrangement, target, 48_000.0);
    assert!(m.main_fx().is_none(), "every device off: no chain, as if deleted");
}

/// The engine's parameter tables follow the UI's index for index (DC10-DC13
/// fill them in): a stub's is empty, a filled one has the UI's ranges and
/// defaults, so a value goes over in the device's own units.
#[test]
fn the_engines_parameters_follow_the_uis_tables() {
    for e in [AudioEffect::Compressor, AudioEffect::Limiter, AudioEffect::Delay, AudioEffect::Reverb] {
        let engine_side = engine_map::fx_kind(e).params();
        let ui_side = Kind::Audio(e).params();
        if engine_side.is_empty() {
            continue;
        }
        assert_eq!(engine_side.len(), ui_side.len(), "{e:?}");
        for (i, (x, u)) in engine_side.iter().zip(ui_side).enumerate() {
            assert_eq!((x.min, x.max, x.default), (u.min, u.max, u.default), "{e:?} parameter {i} ({})", u.key);
        }
    }
}
