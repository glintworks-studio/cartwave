//! DC1: format 14, the device chains. A version 13 file opens with no
//! devices, renders and exports with its recorded hashes and saves byte for
//! byte as before (still version 13); a project with devices saves as
//! version 14 and opens as itself; a damaged device list is refused with a
//! message that says what is wrong.

use ui::automation::AutoOwner;
use ui::devices::{AudioEffect, Kind, MidiKind};
use ui::{export, file, render};

fn songs() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs")
}

/// (name, render hash, export hash, channels) from docs/songs/v13/HASHES.txt.
fn recorded() -> Vec<(String, u64, u64, u16)> {
    let text = std::fs::read_to_string(songs().join("v13/HASHES.txt")).unwrap();
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("(\"")?.strip_suffix("),").map(str::to_string))
        .map(|row| {
            let mut it = row.split(", ");
            let name = it.next().unwrap().trim_end_matches('"').to_string();
            let hex = |s: &str| u64::from_str_radix(s.trim_start_matches("0x"), 16).unwrap();
            (name, hex(it.next().unwrap()), hex(it.next().unwrap()), it.next().unwrap().parse().unwrap())
        })
        .collect()
}

fn v13_text(name: &str) -> String {
    std::fs::read_to_string(songs().join("v13").join(format!("{name}.{}", file::EXTENSION))).unwrap()
}

fn demo() -> file::Project {
    file::from_str(&v13_text("demo_band")).unwrap()
}

#[test]
fn version_13_files_open_unchanged_and_save_as_version_13_byte_for_byte() {
    let rows = recorded();
    assert_eq!(rows.len(), 8, "{rows:?}");
    let mut bad = Vec::new();
    for (name, render_hash, export_hash, ch) in &rows {
        let text = v13_text(name);
        let p = file::from_str(&text).unwrap();
        assert!(p.load_report.is_empty(), "{name}: {:?}", p.load_report);
        assert!(!p.arrangement.has_devices(), "{name}: a version 13 file has no devices");
        assert_eq!(file::version_for(&p), file::VERSION_ORIGINALS, "{name}");
        if file::to_string(&p) != text {
            bad.push(format!("{name}: saves differently"));
        }
        let secs = p.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / p.bpm as f64 + 1.0;
        let (x, c) = export::render_channels(&p);
        let got = (render::hash(&render::render(&p, secs)), render::hash(&x), c);
        if got != (*render_hash, *export_hash, *ch) {
            bad.push(format!("{name}: renders {got:x?}, recorded {:x?}", (render_hash, export_hash, ch)));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn a_project_with_devices_saves_as_version_14_and_opens_as_itself() {
    let mut p = demo();
    let (t1, t2) = (p.arrangement.lanes[0].id, p.arrangement.lanes[1].id);
    let a = &mut p.arrangement;
    let arp = a.add_device(AutoOwner::Track(t1), Kind::Midi(MidiKind::ChipArp), None).unwrap();
    a.add_device(AutoOwner::Track(t1), Kind::Midi(MidiKind::Chord), None).unwrap();
    let delay = a.add_device(AutoOwner::Track(t1), Kind::Audio(AudioEffect::Delay), None).unwrap();
    a.add_device(AutoOwner::Track(t2), Kind::Midi(MidiKind::Scale), None).unwrap();
    a.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Compressor), None).unwrap();
    a.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    a.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Reverb), Some(0)).unwrap();
    // Every kind of value: a number off its default, a choice, a switch, off.
    let style = Kind::Midi(MidiKind::ChipArp).param_index("style").unwrap();
    assert!(a.set_device_param(AutoOwner::Track(t1), arp, style, 2.0));
    let ping = Kind::Audio(AudioEffect::Delay).param_index("ping_pong").unwrap();
    assert!(a.set_device_param(AutoOwner::Track(t1), delay, ping, 1.0));
    let fb = Kind::Audio(AudioEffect::Delay).param_index("feedback").unwrap();
    assert!(a.set_device_param(AutoOwner::Track(t1), delay, fb, 33.3));
    assert!(a.set_device_on(AutoOwner::Track(t1), arp, false));

    assert_eq!(file::version_for(&p), file::VERSION_DEVICES);
    let text = file::to_string(&p);
    assert!(text.contains("\"version\": 14,"), "{}", &text[..200]);
    assert!(text.contains("\"devices\": [") && text.contains("\"main_devices\": ["));
    assert_eq!(text.matches("\"version\": 1,").count(), 7, "every device saves its own version");
    // Track 1's devices in signal order: MIDI effects, then audio effects.
    let order: Vec<usize> = ["\"chip_arp\"", "\"chord\"", "\"delay\""].iter().map(|k| text.find(k).unwrap()).collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    assert!(text.contains("\"device\": \"chip_arp\"") && text.contains("\"style\": \"up_down\"") && text.contains("\"ping_pong\": true"));
    assert!(text.contains("\"feedback\": 33.3") && text.contains("\"on\": false"));
    assert_eq!(text.matches("\"on\":").count(), 1, "only a switched-off device writes `on`");

    let q = file::from_str(&text).unwrap();
    assert!(q.load_report.is_empty(), "{:?}", q.load_report);
    assert_eq!(q.arrangement.lanes[0].devices, p.arrangement.lanes[0].devices);
    assert_eq!(q.arrangement.lanes[1].devices, p.arrangement.lanes[1].devices);
    assert_eq!(q.arrangement.main_devices, p.arrangement.main_devices);
    let main: Vec<&str> = q.arrangement.main_devices.audio.iter().map(|d| d.kind.name()).collect();
    assert_eq!(main, ["Reverb", "Compressor", "Limiter"], "Main's chain keeps its order");
    assert_eq!(file::to_string(&q), text, "saves as the same bytes again");
    assert!(!file::asks_save_as(file::VERSION_DEVICES));
}

#[test]
fn a_project_whose_devices_are_all_removed_saves_as_version_13_again() {
    let mut p = demo();
    let text13 = file::to_string(&p);
    let t = AutoOwner::Track(p.arrangement.lanes[2].id);
    let id = p.arrangement.add_device(t, Kind::Audio(AudioEffect::Delay), None).unwrap();
    assert!(file::to_string(&p).contains("\"version\": 14,"));
    p.arrangement.remove_device(t, id).unwrap();
    assert_eq!(file::to_string(&p), text13);
}

#[test]
fn adding_a_device_to_a_version_13_song_is_an_upgrade_and_a_device_free_save_is_not() {
    let mut p = demo();
    assert!(!file::save_upgrades(file::VERSION_ORIGINALS, &p));
    assert!(file::save_upgrades(file::VERSION_TARGET, &p), "an older format still asks, as before");
    p.arrangement.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Limiter), None).unwrap();
    assert!(file::save_upgrades(file::VERSION_ORIGINALS, &p), "this save makes a format 13 file format 14");
    assert!(!file::save_upgrades(file::VERSION_DEVICES, &p));
}

#[test]
fn a_file_leaving_parameters_out_gets_their_defaults_and_values_are_clamped() {
    let mut p = demo();
    let t = AutoOwner::Track(p.arrangement.lanes[0].id);
    p.arrangement.add_device(t, Kind::Audio(AudioEffect::Compressor), None).unwrap();
    let text = file::to_string(&p);
    let fx = text.find("\"device\": \"compressor\"").unwrap();
    let start = fx + text[fx..].find("\"params\": {").unwrap();
    let end = start + text[start..].find('}').unwrap() + 1;
    // Only the ratio, far past its top; the rest left out.
    let edited = format!("{}\"params\": {{ \"ratio\": 1000 }}{}", &text[..start], &text[end..]);
    let q = file::from_str(&edited).unwrap();
    let d = q.arrangement.lanes[0].devices.audio[0];
    let k = Kind::Audio(AudioEffect::Compressor);
    assert_eq!(d.value("ratio"), Some(20.0), "clamped to its top");
    for (i, prm) in k.params().iter().enumerate().filter(|(_, prm)| prm.key != "ratio") {
        assert_eq!(d.values[i], prm.default, "{}", prm.key);
    }
}

/// The demo song saved with a Chord and a Reverb on track 1 and a Delay on Main,
/// then `edit` applied to its text.
fn damaged(edit: impl Fn(&str) -> String) -> String {
    let mut p = demo();
    let t = AutoOwner::Track(p.arrangement.lanes[0].id);
    p.arrangement.add_device(t, Kind::Midi(MidiKind::Chord), None).unwrap();
    p.arrangement.add_device(t, Kind::Audio(AudioEffect::Reverb), None).unwrap();
    p.arrangement.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Delay), None).unwrap();
    let text = file::to_string(&p);
    let out = edit(&text);
    assert_ne!(out, text, "the edit applied");
    file::from_str(&out).err().unwrap_or_default()
}

#[test]
fn damaged_device_lists_are_refused_with_what_is_wrong() {
    let e = damaged(|t| t.replacen("\"version\": 14", "\"version\": 13", 1));
    assert!(e.contains("track 1 has a version 14 field (`devices`)"), "{e}");
    let mut p = demo();
    p.arrangement.add_device(AutoOwner::Main, Kind::Audio(AudioEffect::Delay), None).unwrap();
    let e = file::from_str(&file::to_string(&p).replacen("\"version\": 14", "\"version\": 13", 1)).err().unwrap();
    assert!(e.contains("`main_devices` is a version 14 field"), "{e}");
    let e = damaged(|t| t.replacen("\"device\": \"chord\"", "\"device\": \"flanger\"", 1));
    assert!(e.contains("Track 1 has an unknown device \"flanger\""), "{e}");
    let e = damaged(|t| {
        let mut v: serde_json::Value = serde_json::from_str(t).unwrap();
        v["tracks"][0]["devices"].as_array_mut().unwrap().swap(0, 1);
        serde_json::to_string_pretty(&v).unwrap()
    });
    assert!(e.contains("Track 1 lists the Chord after the Reverb: MIDI effects come before the instrument"), "{e}");
    let e = damaged(|t| {
        let at = t.find("\"main_devices\"").unwrap();
        format!("{}{}", &t[..at], t[at..].replacen("\"device\": \"delay\"", "\"device\": \"scale\"", 1))
    });
    assert!(e.contains("Main has a Scale, a MIDI effect; Main takes audio effects only"), "{e}");
    let e = damaged(|t| t.replacen("\"version\": 1,", "\"version\": 2,", 1));
    assert!(e.contains("Track 1's Chord is version 2 of the device; this Cartwave has version 1. Update Cartwave"), "{e}");
    let e = damaged(|t| t.replacen("\"shift_1\": 0.0", "\"shift_9\": 0.0", 1));
    assert!(e.contains("Track 1's Chord has no parameter \"shift_9\""), "{e}");
    let e = damaged(|t| t.replacen("\"shift_1\": 0.0", "\"shift_1\": \"up\"", 1));
    assert!(e.contains("bad value for \"shift_1\""), "{e}");
    let e = damaged(|t| t.replacen("\"sync\": true", "\"sync\": 1.0", 1));
    assert!(e.contains("Delay has a bad value for \"sync\""), "{e}");
    let e = damaged(|t| t.replacen("\"id\": 1,\n          \"device\": \"chord\"", "\"id\": 0,\n          \"device\": \"chord\"", 1));
    assert!(e.contains("bad or repeated id 0"), "{e}");
}

#[test]
fn a_newer_format_than_15_is_refused_with_the_update_message() {
    // MT1 (d-2026-12-10-22): format 15 is read now, so the first newer one is 16.
    let text = file::to_string(&demo()).replacen("\"version\": 13", "\"version\": 16", 1);
    let e = file::from_str(&text).err().unwrap();
    assert!(e.contains("newer Cartwave (file format version 16)") && e.contains("reads format 15"), "{e}");
}
