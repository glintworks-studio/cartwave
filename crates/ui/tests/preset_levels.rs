//! The delicate presets' loudness targets (`presets/levels.json`; decided
//! 2026-11-30): exactly the three named, each preset measured at its own
//! target, and the level report compares every preset with the right target.

use std::sync::Arc;

use serde_json::Value;
use ui::bank;
use ui::file::Project;
use ui::state::{Clip, TICKS_PER_BAR};
use ui::theme::tokens::Rgba;

fn read(path: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).expect(path)
}

fn levels() -> Value {
    serde_json::from_str(&read("presets/levels.json")).unwrap()
}

/// The delicate presets and their targets, in name order.
fn delicate() -> Vec<(String, f64)> {
    let l = levels();
    let d = l["delicate"]["targets"].as_object().expect("the delicate targets are recorded");
    d.iter().map(|(k, v)| (k.clone(), v.as_f64().unwrap())).collect()
}

#[test]
fn the_delicate_presets_are_the_three_decided_with_the_reason_and_date() {
    let want = [("Menu Blip", -33.9), ("Music Box", -30.3), ("Pizzicato", -31.6)];
    assert_eq!(delicate(), want.map(|(n, t)| (n.to_string(), t)));
    let l = levels();
    assert_eq!(l["delicate"]["date"], "2026-11-30");
    assert!(!l["delicate"]["reason"].as_str().unwrap().is_empty());
    // The other presets' targets are as they were.
    assert_eq!(l["targets"]["Sounds / Bells & Keys"], -26.3);
    assert_eq!(l["targets"]["Sounds / Game Sounds"], -30.1);
}

#[test]
fn the_delicate_presets_meet_their_targets() {
    for (name, target) in delicate() {
        let p = bank::all().iter().find(|p| p.name == name).unwrap();
        // The listening pack's render: the whole phrase on a studio track.
        let mut pr = Project::new_empty();
        pr.arrangement.lanes.clear();
        pr.arrangement.instruments.lanes.clear();
        let lane = pr.arrangement.insert_track(0, p.voice, Rgba::hex(0x4FA8E0));
        bank::apply(&mut pr.arrangement, lane, p);
        let ph = bank::phrase_for(&p.phrase);
        let len = ph.bars * TICKS_PER_BAR;
        let notes = bank::phrase_notes(ph, p.octave);
        pr.arrangement.clips.push(Arc::new(Clip::new(1, lane, 0, len, ph.name.into(), notes)));
        pr.loop_end_ticks = len;
        let (x, ch) = ui::export::render_channels(&pr);
        let lufs = ui::game_export::measure_ch(&x, 48_000, ch).unwrap().0;
        assert!((lufs - target).abs() <= 0.1, "{name}: {lufs:.2} LUFS, target {target}");
    }
}

#[test]
fn the_level_report_compares_every_preset_with_its_own_target() {
    let (l, own) = (levels(), delicate());
    let md = read("docs/audio/presets/levels.md");
    let mut n = 0;
    for p in bank::all() {
        let row = md.lines().find(|r| r.starts_with(&format!("| {} | {} /", p.name, p.path[0]))).unwrap_or_else(|| panic!("{} isn't in levels.md", p.name));
        let c: Vec<&str> = row.split('|').map(str::trim).collect();
        let target = match own.iter().find(|(k, _)| *k == p.name) {
            Some((_, t)) => *t,
            // A category with no new presets has no target: compared with itself.
            None => l["targets"][c[2]].as_f64().unwrap_or_else(|| c[4].parse().unwrap()),
        };
        let (lufs, dev): (f64, f64) = (c[4].parse().unwrap(), c[5].parse().unwrap());
        // Both columns are rounded to 0.1.
        assert!((lufs - target - dev).abs() < 0.11, "{row}: target {target}");
        n += 1;
    }
    assert_eq!(n, bank::all().len());
}
