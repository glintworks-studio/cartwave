//! MT15: the loop sidecar (`cartwave-loop` JSON) counts bars from the meter
//! map (batch 5 spec §2.8), as the ruler numbers them. A 4/4 song's sidecar
//! is unchanged: the same three values, bit for bit.

use ui::file;
use ui::game_export::{self as gx, Options};
use ui::state::meter::{Change, MeterMap, Sig};
use ui::state::TICKS_PER_BAR;

fn sig(n: u8, d: u8) -> Sig {
    Sig::new(n, d).unwrap()
}

/// The spec's exit map: 4/4 → 3/4 (bar 5) → 7/8 (bar 9) → 4/4 (bar 12).
fn exit_map() -> MeterMap {
    let three_four = 4 * TICKS_PER_BAR;
    let seven_eight = three_four + 4 * sig(3, 4).bar_ticks();
    let back = seven_eight + 3 * sig(7, 8).bar_ticks();
    MeterMap::new(Sig::FOUR_FOUR, vec![
        Change { tick: three_four, sig: sig(3, 4) },
        Change { tick: seven_eight, sig: sig(7, 8) },
        Change { tick: back, sig: Sig::FOUR_FOUR },
    ])
}

/// What the sidecar wrote before MT15: every bar a 4/4 bar.
fn four_four_formula(ls: u32, le: u32) -> (f64, f64, f64) {
    (ls as f64 / TICKS_PER_BAR as f64 + 1.0, le as f64 / TICKS_PER_BAR as f64 + 1.0, (le - ls) as f64 / TICKS_PER_BAR as f64)
}

fn bits(v: (f64, f64, f64)) -> (u64, u64, u64) {
    (v.0.to_bits(), v.1.to_bits(), v.2.to_bits())
}

#[test]
fn a_four_four_song_writes_the_same_bar_values_bit_for_bit() {
    let m = MeterMap::default();
    assert!(m.is_four_four());
    let ticks = [0u32, 1, 7, 479, 960, 1920, 3839, 3840, 3841, 12_345, 15_360, 61_439, 99_991, 3_840_000];
    for &ls in &ticks {
        for &le in ticks.iter().filter(|&&le| le > ls) {
            assert_eq!(bits(gx::loop_bars(&m, ls, le)), bits(four_four_formula(ls, le)), "loop {ls}..{le}");
        }
    }
}

#[test]
fn a_metered_song_counts_the_bars_the_ruler_shows() {
    let m = exit_map();
    // Each ruler bar, 1 to 14, as a loop: it starts at bar n, ends at n + 1
    // and is one bar long, whatever its length in ticks.
    for n in 1..=14i64 {
        let (a, b) = (m.bar_start(n) as u32, m.bar_start(n + 1) as u32);
        assert_eq!(gx::loop_bars(&m, a, b), (n as f64, (n + 1) as f64, 1.0), "bar {n}");
    }
    // Bars 5-8 (the 3/4 span): 4 bars, not 3 (4/4 would say 3).
    let (a, b) = (m.bar_start(5) as u32, m.bar_start(9) as u32);
    assert_eq!(gx::loop_bars(&m, a, b), (5.0, 9.0, 4.0));
    // Across two changes: halfway into bar 6 (3/4) to bar 10 (7/8).
    let a = (m.bar_start(6) + sig(3, 4).bar_ticks() as i64 / 2) as u32;
    let b = m.bar_start(10) as u32;
    assert_eq!(gx::loop_bars(&m, a, b), (6.5, 10.0, 3.5));
    // A 3/4 song with no changes: 4 bars of 2880 ticks.
    let m = MeterMap::new(sig(3, 4), vec![]);
    assert_eq!(gx::loop_bars(&m, 0, 4 * 2880), (1.0, 5.0, 4.0));
}

#[test]
fn a_short_bar_counts_as_a_whole_bar() {
    // A change to 3/4 at tick 5000 cuts bar 2 (from 3840) to 1160 ticks.
    let m = MeterMap::new(Sig::FOUR_FOUR, vec![Change { tick: 5000, sig: sig(3, 4) }]);
    assert_eq!(gx::loop_bars(&m, 3840 + 580, 5000), (2.5, 3.0, 0.5));
    assert_eq!(gx::loop_bars(&m, 3840, 5000 + 2880), (2.0, 4.0, 2.0));
}

fn exported_json(p: &file::Project, name: &str) -> serde_json::Value {
    let dir = std::env::temp_dir().join(format!("cartwave-mt15-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let o = Options { single: false, split: false, json: true, ..Options::default() };
    gx::export(p, &o, &dir, name, &gx::Control::default()).unwrap();
    let j = serde_json::from_slice(&std::fs::read(dir.join(format!("{name}.json"))).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    j
}

#[test]
fn the_exported_sidecar_uses_the_map_and_keeps_its_fields() {
    let mut p = file::Project::new_legacy();
    let m = exit_map();
    p.loop_start_ticks = m.bar_start(5) as u32;
    p.loop_end_ticks = m.bar_start(9) as u32;
    // 4/4: the old values.
    let j = exported_json(&p, "four");
    let (s, e, n) = four_four_formula(p.loop_start_ticks, p.loop_end_ticks);
    assert_eq!((j["loop_start_bar"].as_f64(), j["loop_end_bar"].as_f64(), j["bars_in_loop"].as_f64()), (Some(s), Some(e), Some(n)));
    let four_keys: Vec<String> = j.as_object().unwrap().keys().cloned().collect();
    // The exit map: bars 5 to 9, 4 bars, as the ruler shows them.
    p.arrangement.meter = m;
    let j = exported_json(&p, "metered");
    assert_eq!((j["loop_start_bar"].as_f64(), j["loop_end_bar"].as_f64(), j["bars_in_loop"].as_f64()), (Some(5.0), Some(9.0), Some(4.0)));
    // Same fields, same version: no name or format change.
    assert_eq!(j.as_object().unwrap().keys().cloned().collect::<Vec<_>>(), four_keys);
    assert_eq!((j["format"].as_str(), j["version"].as_u64()), (Some("cartwave-loop"), Some(1)));
}
