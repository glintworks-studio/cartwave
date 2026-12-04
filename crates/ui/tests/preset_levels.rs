//! The delicate presets' loudness targets (`presets/levels.json` "delicate").
//! Decided 2026-11-30 for Music Box, Pizzicato and Menu Blip; extended by the
//! owner on 2026-12-02 to every preset the level report shows at its voice's
//! maximum and still short of its category's target. Each one's target is
//! where it measures; the level report compares every preset with the right
//! target.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;
use ui::bank::{self, Preset};
use ui::file::Project;
use ui::state::{Clip, TICKS_PER_BAR};
use ui::theme::tokens::Rgba;

/// The report's band: a preset within ±1.5 LU of its target meets it.
const BAND: f64 = 1.5;

fn read(path: &str) -> String {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).expect(path)
}

fn levels() -> Value {
    serde_json::from_str(&read("presets/levels.json")).unwrap()
}

/// A `name -> T` map under "delicate".
fn delicate_map<T: serde::de::DeserializeOwned>(key: &str) -> BTreeMap<String, T> {
    serde_json::from_value(levels()["delicate"][key].clone()).unwrap_or_else(|e| panic!("delicate.{key}: {e}"))
}

/// The delicate presets and their targets, in name order.
fn delicate() -> Vec<(String, f64)> {
    delicate_map::<f64>("targets").into_iter().collect()
}

/// The level-matching category (`bank_pack`'s).
fn category(p: &Preset) -> String {
    let n = if p.path[0] == "Hardware" { 3 } else { 2 };
    p.path[..n.min(p.path.len())].join(" / ")
}

/// The level report's row for a preset (its per-preset table, not the
/// delicate presets' one), split into its cells.
fn row<'a>(md: &'a str, p: &Preset) -> Vec<&'a str> {
    md.lines()
        .filter(|r| r.starts_with(&format!("| {} | {} /", p.name, p.path[0])))
        .map(|r| r.split('|').map(str::trim).collect::<Vec<_>>())
        .find(|c| c.len() > 3 && (c[3] == "new" || c[3] == "classic"))
        .unwrap_or_else(|| panic!("{} isn't in levels.md", p.name))
}

#[test]
fn the_delicate_presets_are_every_one_at_its_voices_maximum_below_its_category() {
    let (l, md) = (levels(), read("docs/audio/presets/levels.md"));
    let mut want = Vec::new();
    for p in bank::all() {
        let lufs: f64 = row(&md, p)[4].parse().unwrap();
        let Some(t) = l["targets"][category(p)].as_f64() else { continue };
        if lufs - t < -BAND {
            if let Some(max) = p.voice_maximum() {
                want.push((p.name.clone(), lufs, t, max));
            }
        }
    }
    want.sort_by(|a, b| a.0.cmp(&b.0));
    let list: Vec<String> = want.iter().map(|(n, lufs, t, max)| format!("{n}: {lufs} LUFS (category {t}), {max}")).collect();
    // Each one's target is where the report measures it.
    let have = delicate();
    let expect: Vec<(String, f64)> = want.iter().map(|(n, lufs, ..)| (n.clone(), *lufs)).collect();
    assert_eq!(have, expect, "the delicate presets:\n{}", list.join("\n"));
}

#[test]
fn every_delicate_target_has_its_reason_date_and_voice_maximum() {
    let l = levels();
    assert!(!l["delicate"]["reason"].as_str().unwrap_or("").is_empty());
    let dates = delicate_map::<String>("dates");
    let maxima = delicate_map::<String>("voice_maximum");
    for (name, _) in delicate() {
        let first = ["Menu Blip", "Music Box", "Pizzicato"].contains(&name.as_str());
        assert_eq!(dates.get(&name).map(String::as_str), Some(if first { "2026-11-30" } else { "2026-12-02" }), "{name}'s date");
        let p = bank::find(&name).unwrap();
        assert_eq!(maxima.get(&name), p.voice_maximum().as_ref(), "{name}'s voice maximum");
    }
    assert_eq!(dates.len(), delicate().len());
    assert_eq!(maxima.len(), delicate().len());
    // The categories' own targets are as they were.
    assert_eq!(l["targets"]["Sounds / Bells & Keys"], -26.3);
    assert_eq!(l["targets"]["Sounds / Game Sounds"], -30.1);
}

/// The level report's render of a preset (`bank_pack`'s `project_for`): its
/// phrase on a studio track, or, authentic, on a track locked to its voice's
/// first channel under its profile.
fn render_lufs(p: &Preset) -> f64 {
    let mut pr = Project::new_empty();
    pr.arrangement.lanes.clear();
    pr.arrangement.instruments.lanes.clear();
    let lane = pr.arrangement.insert_track(0, p.voice, Rgba::hex(0x4FA8E0));
    if let Some(prof) = p.profile {
        pr.target = prof;
        pr.filter = ui::tracks::default_filter(prof);
        pr.arrangement.set_channel(lane, ui::tracks::channels_of(p.voice)[0]);
    }
    bank::apply(&mut pr.arrangement, lane, p);
    let ph = bank::phrase_for(&p.phrase);
    let len = ph.bars * TICKS_PER_BAR;
    let notes = bank::phrase_notes(ph, p.octave);
    pr.arrangement.clips.push(Arc::new(Clip::new(1, lane, 0, len, ph.name.into(), notes)));
    pr.loop_end_ticks = len;
    let (x, ch) = ui::export::render_channels(&pr);
    ui::game_export::measure_ch(&x, 48_000, ch).unwrap().0
}

#[test]
fn the_delicate_presets_meet_their_targets() {
    for (name, target) in delicate() {
        let lufs = render_lufs(bank::find(&name).unwrap());
        assert!((lufs - target).abs() <= 0.1, "{name}: {lufs:.2} LUFS, target {target}");
    }
}

#[test]
fn the_level_report_compares_every_preset_with_its_own_target() {
    let (l, own) = (levels(), delicate());
    let md = read("docs/audio/presets/levels.md");
    let mut n = 0;
    for p in bank::all() {
        let c = row(&md, p);
        let target = match own.iter().find(|(k, _)| *k == p.name) {
            Some((_, t)) => *t,
            // A category with no new presets has no target: compared with itself.
            None => l["targets"][c[2]].as_f64().unwrap_or_else(|| c[4].parse().unwrap()),
        };
        let (lufs, dev): (f64, f64) = (c[4].parse().unwrap(), c[5].parse().unwrap());
        // Both columns are rounded to 0.1.
        assert!((lufs - target - dev).abs() < 0.11, "{c:?}: target {target}");
        n += 1;
    }
    assert_eq!(n, bank::all().len());
}
