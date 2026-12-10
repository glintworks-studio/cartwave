//! PB2 (owner, d-2026-12-10-3 and -4): two presets re-leveled, and the
//! sample presets and the bands renamed.
//!
//! - Saw Brass and Scoop Lead sat under their category's loudness target
//!   after PB1 (their phrase notes no longer run sharp). Each is back within
//!   half a LU of it.
//! - "DPCM Low Tom" is now "Sample Low Tom"; DPCM Kick and DPCM Snare merged
//!   into the classic Sample Kick and Sample Snare, and DPCM Drum Map (briefly
//!   "Sample Drum Map") into the classic Sample Kit; "Classic 2A03 Band" and "2A03 + VRC6 Band" are now "NES Band"
//!   and "NES + Extra Chip Band". Each still answers to its old name (a
//!   project or a collection saved before names it so).

use std::sync::Arc;

use ui::bank::{self, Item};
use ui::file::Project;
use ui::state::{Clip, TICKS_PER_BAR};
use ui::theme::tokens::Rgba;

/// The renamed presets: (old name, new name). DPCM Kick and DPCM Snare merged
/// with the classic Sample Kick and Sample Snare (the same sample and rate;
/// owner, d-2026-12-10-14): one preset each, the authentic one.
const RENAMED: [(&str, &str); 5] = [
    ("DPCM Kick", "Sample Kick"),
    ("DPCM Snare", "Sample Snare"),
    ("DPCM Low Tom", "Sample Low Tom"),
    ("DPCM Drum Map", "Sample Kit"),
    ("Sample Drum Map", "Sample Kit"),
];

#[test]
fn the_drum_map_merged_into_the_classic_sample_kit() {
    // Owner, d-2026-12-10-16: one preset, the classic one, named Sample Kit.
    let all: Vec<_> = bank::all().iter().filter(|p| p.name == "Sample Kit").collect();
    assert_eq!(all.len(), 1, "one Sample Kit");
    assert!(all[0].classic, "the classic one");
    assert!(chip::presets::find("Sample Kit").is_some(), "the bands and new projects still load it");
    let i = bank::index_of("Sample Kit").unwrap();
    for old in ["DPCM Drum Map", "Sample Drum Map"] {
        assert!(bank::all().iter().all(|p| p.name != old), "{old} is still a preset's name");
        assert_eq!(bank::index_of(old), Some(i), "{old}");
        assert_eq!(ui::collections::item(&format!("preset:{old}"), &[]), Some(Item::Preset(i)), "{old}");
    }
}

#[test]
fn the_merged_sample_presets_are_one_preset_each() {
    for (old, new) in &RENAMED[..2] {
        let all: Vec<_> = bank::all().iter().filter(|p| p.name == *new).collect();
        assert_eq!(all.len(), 1, "{new}: one preset");
        let p = all[0];
        assert!(p.authentic() && !p.classic, "{new}: the bank's authentic preset");
        assert_eq!(p.voice, ui::bank::find("Sample Low Tom").unwrap().voice, "{new}: the sample voice");
        // A project or collection that named either one finds it: the
        // classic preset by its own name, the authentic one by its old name.
        let i = bank::index_of(new).unwrap();
        assert_eq!(bank::index_of(old), Some(i), "{old}");
        assert_eq!(ui::collections::item(&format!("preset:{new}"), &[]), Some(Item::Preset(i)), "{new}");
    }
    assert!(chip::presets::PRESETS.iter().all(|p| p.name != "Sample Kick" && p.name != "Sample Snare"), "the classic pair is gone");
}

#[test]
fn no_two_presets_share_a_name_or_an_old_name() {
    let mut seen = std::collections::BTreeMap::new();
    for p in bank::all() {
        for n in std::iter::once(&p.name).chain(p.formerly.iter()) {
            let k = n.to_lowercase();
            assert!(seen.insert(k, p.name.clone()).is_none(), "\"{n}\" names two presets");
        }
    }
}

#[test]
fn an_old_sample_preset_name_still_finds_its_preset() {
    for (old, new) in RENAMED {
        let i = bank::index_of(new).unwrap_or_else(|| panic!("{new}: missing"));
        assert!(bank::all()[i].formerly.iter().any(|o| o == old), "{new}: formerly {old}");
        assert_eq!(bank::index_of(old), Some(i), "{old}");
        assert_eq!(bank::index_of(&format!("{}*", old.to_lowercase())), Some(i), "{old}*");
        assert_eq!(ui::collections::item(&format!("preset:{old}"), &[]), Some(Item::Preset(i)), "{old}");
        assert_eq!(ui::collections::key(Item::Preset(i), &[]), Some(format!("preset:{new}")));
    }
}

/// The renamed bands: (old name, new name).
const BANDS: [(&str, &str); 2] = [("Classic 2A03 Band", "NES Band"), ("2A03 + VRC6 Band", "NES + Extra Chip Band")];

#[test]
fn the_bands_have_their_new_names_and_answer_to_the_old_ones() {
    let layouts = chip::presets::LAYOUTS;
    for (old, new) in BANDS {
        let i = layouts.iter().position(|l| l.name == new).unwrap_or_else(|| panic!("{new}: missing"));
        assert!(layouts.iter().all(|l| l.name != old), "{old} is still a band's name");
        // A collection saved with the old name finds the band; a new entry
        // is saved with the new name.
        assert_eq!(ui::collections::item(&format!("band:{old}"), &[]), Some(Item::Band(i)), "{old}");
        assert_eq!(ui::collections::key(Item::Band(i), &[]), Some(format!("band:{new}")));
    }
    // The band with the extra chip is still the one with the extra chip.
    assert!(!layouts[0].vrc6 && layouts[1].vrc6);
    // No band names a chip part (the owner chose "NES" for the console).
    for l in layouts {
        let words: Vec<String> = l.name.split(|c: char| !c.is_ascii_alphanumeric()).map(str::to_ascii_lowercase).collect();
        for w in ["2a03", "2a07", "vrc6", "vrc7", "fds", "n163", "mmc5", "5b"] {
            assert!(!words.iter().any(|x| x == w), "\"{}\" names a chip ({w})", l.name);
        }
    }
}

/// Preset `name`'s phrase loudness (EBU R128 integrated, LUFS), rendered as
/// the level report renders it (`examples/bank_pack.rs`): an authentic preset
/// on a track locked to the first channel of its voice, under its profile.
fn phrase_lufs(name: &str) -> f64 {
    let p = bank::find(name).unwrap();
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
    let notes = bank::phrase_notes(ph, p.octave);
    let len = ph.bars * TICKS_PER_BAR;
    pr.arrangement.clips.push(Arc::new(Clip::new(1, lane, 0, len, ph.name.into(), notes)));
    pr.loop_end_ticks = len;
    let (x, ch) = ui::export::render_channels(&pr);
    ui::game_export::measure_ch(&x, 48_000, ch).unwrap().0
}

#[test]
fn saw_brass_and_scoop_lead_meet_their_category_target() {
    let levels: serde_json::Value = serde_json::from_str(include_str!("../../../presets/levels.json")).unwrap();
    for (name, category) in [("Saw Brass", "Hardware / Famicom + VRC6 / VRC6 Saw"), ("Scoop Lead", "Sounds / Leads")] {
        let target = levels["targets"][category].as_f64().unwrap();
        let lufs = phrase_lufs(name);
        assert!((lufs - target).abs() <= 0.5, "{name}: {lufs:.2} LUFS, target {target:.1}");
    }
}
