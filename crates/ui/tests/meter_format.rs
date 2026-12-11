//! MT1: format 15, time signatures and scales (batch 5 spec §1, §3.1; signed
//! d-2026-12-10-22). Files before 15 open in 4/4 with no scale and save as
//! before, byte for byte; only a project that uses a time signature other
//! than plain 4/4 or a scale saves as 15, and opens as itself; the map and
//! the scales are one undo step each; Snap to Bar follows the map.

use std::sync::Arc;

use ui::automation::AutoOwner;
use ui::devices::{AudioEffect, Kind};
use ui::file;
use ui::history::{Doc, History, SongState};
use ui::scales::{self, Key};
use ui::state::meter::Change;
use ui::state::{Arrangement, MeterMap, Sig, Snap, PPQ, TICKS_PER_BAR};

fn songs() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs")
}

fn demo() -> file::Project {
    let text = std::fs::read_to_string(songs().join("v13/demo_band.cartwave")).unwrap();
    file::from_str(&text).unwrap()
}

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

fn a_minor() -> Key {
    Key::new(9, &scales::ALL[scales::MINOR])
}

fn e_minor() -> Key {
    Key::new(4, &scales::ALL[scales::MINOR])
}

/// 3/4 song, 7/8 from bar 5, a 4/4 change mid-bar 7 (a short bar).
fn odd_meter() -> MeterMap {
    let b5 = 4 * 2880;
    let b7 = b5 + 2 * 3360;
    MeterMap::new(sig(3, 4), vec![Change { tick: b5, sig: sig(7, 8) }, Change { tick: b7 + 960, sig: sig(4, 4) }])
}

/// Every project file in docs/songs (every format from 2), each with its
/// text.
fn every_song() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for dir in std::fs::read_dir(songs()).unwrap() {
        let dir = dir.unwrap().path();
        let files: Vec<_> = if dir.is_dir() { std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect() } else { vec![dir] };
        for f in files {
            if f.extension().is_some_and(|e| file::is_project_extension(&e.to_string_lossy())) {
                out.push((f.display().to_string(), std::fs::read_to_string(&f).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn every_older_song_opens_in_four_four_with_no_scale_and_keeps_its_version() {
    let songs = every_song();
    assert!(songs.len() >= 30, "{}", songs.len());
    for (name, text) in &songs {
        let p = file::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"));
        let a = &p.arrangement;
        assert!(a.meter.is_four_four(), "{name}");
        assert_eq!(a.meter, MeterMap::default(), "{name}");
        assert_eq!(a.scale, None, "{name}");
        assert!(a.clips.iter().all(|c| c.scale.is_none()), "{name}");
        assert!(file::version_for(&p) <= file::VERSION_DEVICES, "{name}");
        let saved = file::to_string(&p);
        assert!(!saved.contains("time_signature") && !saved.contains("meter_changes") && !saved.contains("\"scale\""), "{name}");
        if file::version_of(text) == Some(file::VERSION_ORIGINALS) {
            assert_eq!(&saved, text, "{name}: a format 13 file saves byte for byte as before");
        }
    }
}

#[test]
fn a_version_14_project_opens_in_four_four_and_saves_as_14() {
    let mut p = demo();
    p.arrangement.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    let text = file::to_string(&p);
    assert!(text.contains("\"version\": 14,"));
    let q = file::from_str(&text).unwrap();
    assert!(q.arrangement.meter.is_four_four() && q.arrangement.scale.is_none());
    assert_eq!(file::version_for(&q), file::VERSION_DEVICES);
    assert_eq!(file::to_string(&q), text);
}

#[test]
fn a_meter_and_scales_save_as_15_and_open_as_themselves() {
    let mut p = demo();
    p.arrangement.meter = odd_meter();
    p.arrangement.scale = Some(a_minor());
    let id = p.arrangement.clips[0].id;
    p.arrangement.clip_mut(id).unwrap().scale = Some(e_minor());
    assert_eq!(file::version_for(&p), file::VERSION_METER);
    let text = file::to_string(&p);
    assert!(text.contains("\"version\": 15,"), "{}", &text[..120]);
    assert!(text.contains("\"time_signature\": \"3/4\""));
    assert!(text.contains("\"sig\": \"7/8\"") && text.contains("\"tick\": 11520"));
    assert!(text.contains("\"root\": \"a\"") && text.contains("\"root\": \"e\"") && text.contains("\"scale\": \"minor\""));

    let q = file::from_str(&text).unwrap();
    assert!(q.load_report.is_empty(), "{:?}", q.load_report);
    assert_eq!(q.arrangement.meter, p.arrangement.meter);
    assert_eq!(q.arrangement.meter.short_bars().len(), 1, "the short bar comes back as it was");
    assert_eq!(q.arrangement.scale, Some(a_minor()));
    let qc = q.arrangement.clip(id).unwrap();
    assert_eq!(qc.scale, Some(e_minor()));
    assert_eq!(q.arrangement.scale_of(qc), Some(e_minor()), "a clip's own scale wins");
    let other = q.arrangement.clips.iter().find(|c| c.id != id).unwrap();
    assert_eq!(q.arrangement.scale_of(other), Some(a_minor()), "the rest follow the song's");
    assert_eq!(file::to_string(&q), text, "saves as the same bytes again");
    assert!(!file::asks_save_as(file::VERSION_METER));
}

/// Each of the three on its own is enough for 15; with devices too, still 15.
#[test]
fn any_one_use_makes_15_and_devices_dont_change_that() {
    let base = demo();
    let mut only_song_sig = demo();
    only_song_sig.arrangement.meter.set_song(sig(6, 8));
    let mut only_change = demo();
    only_change.arrangement.meter.insert(Change { tick: 8 * TICKS_PER_BAR, sig: sig(4, 4) });
    let mut only_scale = demo();
    only_scale.arrangement.scale = Some(a_minor());
    let mut only_clip = demo();
    let id = only_clip.arrangement.clips[0].id;
    only_clip.arrangement.clip_mut(id).unwrap().scale = Some(e_minor());
    for (what, p) in [("song signature", &only_song_sig), ("change", &only_change), ("song scale", &only_scale), ("clip scale", &only_clip)] {
        assert_eq!(file::version_for(p), file::VERSION_METER, "{what}");
        assert!(file::save_upgrades(file::VERSION_ORIGINALS, p), "{what}");
        assert!(file::save_upgrades(file::VERSION_DEVICES, p), "{what}");
        let q = file::from_str(&file::to_string(p)).unwrap();
        assert_eq!(file::to_string(&q), file::to_string(p), "{what}");
    }
    assert!(!file::save_upgrades(file::VERSION_ORIGINALS, &base));
    let mut both = demo();
    both.arrangement.scale = Some(a_minor());
    both.arrangement.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    let text = file::to_string(&both);
    assert!(text.contains("\"version\": 15,") && text.contains("\"main_devices\": ["));
    assert_eq!(file::from_str(&text).unwrap().arrangement.main_devices, both.arrangement.main_devices);
}

/// A change that adds a marker and takes it away again, or a scale set and
/// removed, leaves a song that saves exactly as it did.
#[test]
fn taking_every_use_away_saves_as_before_byte_for_byte() {
    let mut p = demo();
    let text13 = file::to_string(&p);
    p.arrangement.meter.insert(Change { tick: 3 * TICKS_PER_BAR, sig: sig(3, 4) });
    p.arrangement.scale = Some(a_minor());
    assert!(file::to_string(&p).contains("\"version\": 15,"));
    p.arrangement.meter.remove(3 * TICKS_PER_BAR);
    p.arrangement.scale = None;
    assert_eq!(file::to_string(&p), text13);
}

fn damaged(edit: impl Fn(&str) -> String) -> String {
    let mut p = demo();
    p.arrangement.meter = odd_meter();
    p.arrangement.scale = Some(a_minor());
    let id = p.arrangement.clips[0].id;
    p.arrangement.clip_mut(id).unwrap().scale = Some(e_minor());
    let text = file::to_string(&p);
    let bad = edit(&text);
    assert_ne!(bad, text, "the edit applies");
    file::from_str(&bad).err().unwrap_or_else(|| panic!("opened: {bad:.300}"))
}

#[test]
fn damaged_meters_and_scales_are_refused_with_what_is_wrong() {
    let older = |t: &str| t.replacen("\"version\": 15", "\"version\": 14", 1);
    let e = damaged(older);
    assert!(e.contains("`time_signature`, `meter_changes` and `scale` are version 15 fields"), "{e}");
    // A format 14 file with only a clip's scale.
    let mut p = demo();
    let id = p.arrangement.clips[0].id;
    p.arrangement.clip_mut(id).unwrap().scale = Some(e_minor());
    let e = file::from_str(&older(&file::to_string(&p))).err().unwrap();
    assert!(e.contains(&format!("clip {id} has a version 15 field (`scale`)")), "{e}");

    for (from, to, says) in [
        ("\"time_signature\": \"3/4\"", "\"time_signature\": \"3/5\"", "\"3/5\": Cartwave reads 1-99 over 1, 2, 4, 8 or 16"),
        ("\"time_signature\": \"3/4\"", "\"time_signature\": \"3 4\"", "written like \"3/4\""),
        ("\"time_signature\": \"3/4\"", "\"time_signature\": \"03/4\"", "\"03/4\""),
        ("\"sig\": \"7/8\"", "\"sig\": \"7/32\"", "at tick 11520 has the time signature \"7/32\""),
        ("\"tick\": 11520", "\"tick\": 0", "change at tick 0 is out of order"),
        ("\"tick\": 11520", "\"tick\": 99999999", "out of the song"),
        ("\"root\": \"a\"", "\"root\": \"h\"", "The song has an unknown root \"h\""),
        ("\"scale\": \"minor\"", "\"scale\": \"hirajoshi\"", "unknown scale \"hirajoshi\""),
    ] {
        let e = damaged(|t| t.replacen(from, to, 1));
        assert!(e.contains(says), "{from} → {to}: {e}");
    }
    // Two changes out of order.
    let e = damaged(|t| t.replacen("\"tick\": 11520", "\"tick\": 99999", 1));
    assert!(e.contains("out of order"), "{e}");
}

#[test]
fn a_newer_format_than_15_is_refused_with_the_update_message() {
    let text = file::to_string(&demo()).replacen("\"version\": 13", "\"version\": 16", 1);
    let e = file::from_str(&text).err().unwrap();
    assert!(e.contains("newer Cartwave (file format version 16)") && e.contains("reads format 15"), "{e}");
}

fn doc(a: &Arrangement) -> Doc {
    Doc::of(a, 150.0, a.console_params(ui::state::Target::FamicomVrc6)).with_song(SongState::default())
}

/// Each map or scale edit is one undo step (and so an unsaved change: the
/// unsaved mark compares the same document); undo and redo walk them back.
#[test]
fn each_meter_and_scale_edit_is_one_undo_step() {
    let mut a = demo().arrangement;
    let mut h = History::new(doc(&a));
    let id = a.clips[0].id;
    let start = doc(&a);
    let edits: [&dyn Fn(&mut Arrangement); 5] = [
        &|a| a.meter.insert(Change { tick: 4 * TICKS_PER_BAR, sig: sig(3, 4) }),
        &|a| a.meter.set_song(sig(6, 8)),
        &|a| a.scale = Some(a_minor()),
        &|a| a.clip_mut(a.clips[0].id).unwrap().scale = Some(e_minor()),
        &|a| {
            a.meter.remove(4 * TICKS_PER_BAR);
        },
    ];
    let mut docs = vec![start.clone()];
    for e in edits {
        e(&mut a);
        assert!(!doc(&a).same_as(docs.last().unwrap()), "an edit is a change");
        assert!(!docs.last().unwrap().matches(&a, 150.0, a.console_params(ui::state::Target::FamicomVrc6), SongState::default()));
        assert!(h.commit(doc(&a)));
        docs.push(doc(&a));
    }
    assert!(!h.commit(doc(&a)), "nothing more to commit");
    assert_eq!(h.steps().0, 5);
    for want in docs.iter().rev().skip(1) {
        let d = h.undo(doc(&a)).unwrap();
        d.apply_to(&mut a);
        assert!(doc(&a).same_as(want));
    }
    assert!(a.meter.is_four_four() && a.scale.is_none() && a.clip(id).unwrap().scale.is_none());
    let d = h.redo(doc(&a)).unwrap();
    d.apply_to(&mut a);
    assert_eq!(a.meter.changes(), [Change { tick: 4 * TICKS_PER_BAR, sig: sig(3, 4) }]);
}

/// Snap to Bar comes from the map (spec §2.3); every other grid, and every
/// grid of a plain 4/4 song, is as before.
#[test]
fn snap_to_bar_follows_the_map_and_four_four_is_unchanged() {
    let mut a = demo().arrangement;
    a.snap = Snap::Bar;
    a.grid_opts.snap = true;
    a.grid_opts.adaptive = false;
    a.grid_opts.triplet = false;
    let plain = a.grid();
    assert_eq!((plain.ticks, plain.on, plain.bar), (TICKS_PER_BAR, true, true));
    for t in (-5000i64..60_000).step_by(131) {
        assert_eq!(a.snap_round(plain, t), plain.round(t), "{t}");
        assert_eq!(plain.floor_in(t, &a.meter), plain.floor(t), "{t}");
        assert_eq!(Snap::Bar.round_in(t, &a.meter), Snap::Bar.round(t), "{t}");
    }
    a.meter = MeterMap::new(sig(3, 4), vec![Change { tick: 4 * 2880, sig: sig(7, 8) }]);
    let g = a.grid();
    assert_eq!((g.ticks, g.bar), (2880, true), "a bar is the bar in force at the insert marker");
    assert_eq!(a.snap_round(g, 2880 + 1439), 2880);
    assert_eq!(a.snap_round(g, 2880 + 1440), 5760);
    assert_eq!(a.snap_round(g, 4 * 2880 + 1700), 4 * 2880 + 3360, "7/8 bars are 3360 ticks");
    assert_eq!(g.floor_in(4 * 2880 + 3359, &a.meter), 4 * 2880);
    a.insert.0 = 4 * 2880;
    assert_eq!(a.grid().ticks, 3360);
    assert_eq!(a.grid_label(), "Bar");
    // Snap off: no rounding; a triplet bar is a tick grid, as before.
    a.grid_opts.snap = false;
    assert_eq!(a.snap_round(a.grid(), 1234), 1234);
    a.grid_opts.snap = true;
    a.grid_opts.triplet = true;
    let t = a.grid();
    assert!(!t.bar && t.ticks == 3360 * 2 / 3);
    assert_eq!(a.grid_label(), "BarT");
    // The note values are the same ticks in every meter.
    a.grid_opts.triplet = false;
    a.snap = Snap::Quarter;
    assert_eq!(a.grid().ticks, PPQ);
    assert!(!a.grid().bar);
    assert_eq!(a.snap_round(a.grid(), 4 * 2880 + 500), Snap::Quarter.round(4 * 2880 + 500));
}

/// A split or a consolidate keeps the clip's own scale, as its instrument
/// and colour; a copy shares it.
#[test]
fn a_clips_scale_goes_with_its_parts() {
    let mut a = demo().arrangement;
    let c = a.clips.iter().find(|c| c.len_ticks >= 2 * PPQ).unwrap().clone();
    a.clip_mut(c.id).unwrap().scale = Some(e_minor());
    let c = a.clip(c.id).unwrap().clone();
    let part = c.trimmed(c.start_ticks + PPQ, c.end_ticks());
    assert_eq!(part.scale, Some(e_minor()));
    let copy: Arc<ui::state::Clip> = Arc::new((*a.clip(c.id).unwrap()).clone());
    assert_eq!(copy.scale, Some(e_minor()));
}
