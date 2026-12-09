//! Version 1 and 2 files, migrated to version 3 on load, must render
//! bit-identically to how the build that saved them rendered them
//! (STABILIZE_PROMPT.md §B4, the golden-hash method).
//!
//! `docs/songs/v2/*.chipdaw` were written by the product/v1 build (281ee66)
//! with `docs/songs/v2/v2corpus.rs.txt`, which also printed the hashes below
//! from that build: `render::render` (the golden test's render: song + 1 s)
//! and `export::render` (song + release tail, with the DPCM samples). The
//! version 1 file is the golden test song (`golden.rs`, same hash as v1).
//!
//! **Re-based once, by T49** ("editor = export", phase A spec §4 and the
//! CEO's answer 1): console projects now play through our 6502 engine, whose
//! register writes land at the cycle the 6502 makes them, a few hundred
//! cycles into the frame, so every hash of a project with console notes
//! moved (the old and new values: the factory's T49 run record). The model
//! (what each version migrates to) is unchanged: the engine's writes equal
//! the driver's per frame (`tests/engine6502.rs`), and these tests still
//! prove each version renders as the current one does.

use ui::{export, file, render};

/// Each distinct song is rendered once (T38). Neighbouring versions' corpus
/// files are mostly the same song, so most rows would render what an older row
/// already rendered; what differs per version is the migration. A row skips its
/// renders when an older version's row with the same pinned hashes and the same
/// `kind` of renders loads to an equal project (load notes aside) that saves
/// to exactly the same text: the two render identically, and the older row's
/// own test renders it (or, by the same rule, the oldest such row's test). The
/// comparison loads a few files and renders nothing, so each test still stands
/// alone (as under `cargo nextest`, one process per test).
/// A project without its load notes: two equal ones render identically. A
/// round trip that reloads an equal project needs no second render.
fn bare(p: &file::Project) -> file::Project {
    file::Project { load_report: Vec::new(), ..p.clone() }
}

/// `rendered_before(ALL, ..)` looks at every table.
const ALL: &str = "all";

fn rendered_before(dir: &str, kind: &str, pinned: (u64, u64, u16), p: &file::Project) -> bool {
    let q = bare(p);
    let text = file::to_string(&q);
    for (d, k, rows) in tables() {
        if d == dir {
            return false;
        }
        if k != kind {
            continue;
        }
        for (name, r, e, ch) in rows {
            if (r, e, ch) == pinned {
                let o = bare(&load_row(d, name));
                if o == q && file::to_string(&o) == text {
                    return true;
                }
            }
        }
    }
    false
}

/// Every version table, oldest first: (folder, kind of renders, rows as (file,
/// render hash, export hash, channels)). Versions 2–7 check `export::render`,
/// versions 8–11 `render_channels`.
fn tables() -> Vec<(&'static str, &'static str, Vec<Row>)> {
    let mono = |t: &[(&'static str, u64, u64)]| t.iter().map(|&(n, r, e)| (n, r, e, 1)).collect::<Vec<Row>>();
    vec![
        ("v2", "export", mono(V2)),
        ("v3", "export", mono(V3)),
        ("v4", "export", mono(V4)),
        ("v5", "export", mono(V5)),
        ("v6", "export", mono(V6)),
        ("v7", "export", mono(V7)),
        ("v8", "channels", V8.to_vec()),
        ("v9", "channels", V9.to_vec()),
        ("v10", "channels", V10.to_vec()),
        ("v11", "channels", V11.to_vec()),
    ]
}

/// A table row: (file, render hash, export hash, channels).
type Row = (&'static str, u64, u64, u16);

/// A row's file, loaded as its version's test loads it.
fn load_row(dir: &str, name: &str) -> file::Project {
    match dir {
        "v10" | "v11" => file::from_str(&text_of(dir, name)).unwrap(),
        _ => {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs").join(dir).join(format!("{name}.chipdaw"));
            file::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
        }
    }
}

/// (file, render::render hash, export::render hash), from the old build.
const V2: &[(&str, u64, u64)] = &[
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392),
    ("volumes_mixed", 0xa3e670e8714b17e5, 0xa053d9b59200df6f),
    ("raw_volumes", 0x136e23eea68f8974, 0x581df81971a9a724),
    ("layout_0", 0xcfb1b2f2944ffdd1, 0xf47f1cc8692ea02b),
    ("layout_1", 0xb80dc509df994208, 0x9ec3945fa7fad0c9),
    ("layout_2", 0x0ed6ecc43f6f774f, 0x2cf4414e02ee6487),
    ("layout_3", 0xbc25476e6dfa8234, 0xfe70d2abdfd92e7c),
    ("layout_4", 0x3af409d50e41d55f, 0x52524ce70fd784ae),
    ("showcase", 0x4d7becc20e3b20c0, 0x7f5b9e8af55e3b25),
];

/// Saved on purpose with a saw Rate (50) no note volume can express next to
/// per-note volumes: the migration approximates it and must say so.
const INEXACT: (&str, u64, u64) = ("saw_rate_50_inexact", 0x9f52229416ccc523, 0xae933e3dcb12e1a1);


/// Nothing audible changes in the load report: its only lines (if any) are
/// tracks the old profile silenced, opened muted (`file::mute_silenced`).
fn only_muted(p: &file::Project) -> bool {
    p.load_report.iter().all(|l| l.contains("opens muted and the song sounds the same"))
}
fn dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v2")
}

fn secs(p: &file::Project) -> f64 {
    p.loop_end_ticks as f64 / ui::state::PPQ as f64 * 60.0 / p.bpm as f64 + 1.0
}

#[test]
fn version_2_files_render_bit_identically_after_migration() {
    let mut bad = Vec::new();
    for &(name, want_r, want_e) in V2 {
        let p = file::load(&dir().join(format!("{name}.chipdaw"))).unwrap();
        // Saved again in the current version and reloaded: still the same sound.
        let again = file::from_str(&file::to_string(&p)).unwrap();
        assert!(file::to_string(&p).contains(&format!("\"version\": {}", file::VERSION)));
        if !rendered_before("v2", "export", (want_r, want_e, 1), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let e = render::hash(&export::render(&p));
            if (r, e) != (want_r, want_e) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x})"));
            }
            if bare(&again) != bare(&p) {
                assert_eq!(render::hash(&export::render(&again)), e, "{name}: v3 round trip");
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn the_inexact_case_is_reported_not_hidden() {
    let (name, want_r, _) = INEXACT;
    let p = file::load(&dir().join(format!("{name}.chipdaw"))).unwrap();
    assert!(p.load_report.iter().any(|l| l.starts_with("Saw: the Rate control") && l.contains("can't be kept exactly")), "{:?}", p.load_report);
    // It does differ (otherwise the report would be wrong).
    assert_ne!(render::hash(&render::render(&p, secs(&p))), want_r);
}

#[test]
fn migration_reports_what_it_changed_and_current_files_report_nothing() {
    let p = file::load(&dir().join("volumes_mixed.chipdaw")).unwrap();
    assert!(p.load_report.iter().any(|l| l.contains("Upgraded")), "{:?}", p.load_report);
    let again = file::from_str(&file::to_string(&p)).unwrap();
    assert!(again.load_report.is_empty(), "a version 3 file needs no migration");
}

/// Format v3 files written by the build before Batch 3 (main @ fb2d632, with
/// docs/songs/v3/v3corpus.rs.txt), and their hashes from that build
/// (docs/songs/v3/HASHES.txt). Version 4 adds track names and colours and
/// clip colours; a v3 file must open and sound exactly as before, with the
/// default names (v3 names were informational) and no colours.
const V3: &[(&str, u64, u64)] = &[
    ("scale_test", 0xc9b79314c1c34227, 0xcb219ee8ea5b1210),
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392),
    ("layout_0", 0xcfb1b2f2944ffdd1, 0xf47f1cc8692ea02b),
    ("layout_1", 0xb80dc509df994208, 0x9ec3945fa7fad0c9),
    ("layout_2", 0x0ed6ecc43f6f774f, 0x2cf4414e02ee6487),
    ("layout_3", 0xbc25476e6dfa8234, 0xfe70d2abdfd92e7c),
    ("layout_4", 0x3af409d50e41d55f, 0x52524ce70fd784ae),
    ("raw_volumes", 0x136e23eea68f8974, 0x581df81971a9a724),
    ("saw_rate_50_inexact", 0xc9bbad44bc884ac6, 0x63cdd89507cba43f),
    ("showcase", 0x4d7becc20e3b20c0, 0x7f5b9e8af55e3b25),
    ("volumes_mixed", 0xa3e670e8714b17e5, 0xa053d9b59200df6f),
];

#[test]
fn version_3_files_render_bit_identically_in_version_4() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v3");
    let mut bad = Vec::new();
    for &(name, want_r, want_e) in V3 {
        let text = std::fs::read_to_string(dir.join(format!("{name}.chipdaw"))).unwrap();
        assert!(text.contains("\"version\": 3"), "{name} is a version 3 file");
        let p = file::from_str(&text).unwrap();
        assert!(only_muted(&p), "{name}: v3 -> v4 changes nothing audible: {:?}", p.load_report);
        let names = |l: &[ui::state::Lane]| l.iter().map(|x| (x.name.clone(), ui::state::rgb_hex(x.color))).collect::<Vec<_>>();
        assert_eq!(names(&p.arrangement.lanes), names(&ui::state::default_lanes()), "{name}: default names and colours");
        assert!(p.arrangement.clips.iter().all(|c| c.color.is_none()));
        // Saved as the current version and reloaded (format 7 writes every
        // track's colour; clips have none).
        let v4 = file::to_string(&p);
        assert!(v4.contains(&format!("\"version\": {}", file::VERSION)), "{name}");
        assert!(!v4.contains("\"color\": null"), "{name}");
        let again = file::from_str(&v4).unwrap();
        assert_eq!(again.arrangement.lanes, p.arrangement.lanes);
        if !rendered_before("v3", "export", (want_r, want_e, 1), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let e = render::hash(&export::render(&p));
            if (r, e) != (want_r, want_e) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x})"));
            }
            if bare(&again) != bare(&p) {
                assert_eq!(render::hash(&export::render(&again)), e, "{name}: v4 round trip");
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("
"));
}

/// A v3 file's lane names were informational: a hand-edited one is ignored
/// (exact migration), while a v4 file's names and colours are kept.
#[test]
fn track_names_and_colours_are_saved_from_version_4() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v3");
    let text = std::fs::read_to_string(dir.join("demo_band.chipdaw")).unwrap();
    let edited = text.replacen("\"name\": \"Pulse 1\"", "\"name\": \"Lead\"", 1);
    assert_ne!(edited, text);
    let p = file::from_str(&edited).unwrap();
    assert_eq!(p.arrangement.lanes[0].name, "Melody", "v3: ignored (the legacy layout's name, by role since PO1)");
    let mut p = p;
    p.arrangement.lanes[0].name = "Lead".into();
    p.arrangement.lanes[3].color = ui::theme::tokens::Rgba::hex(0x4FA8E0);
    let id = p.arrangement.clips[0].id;
    p.arrangement.clip_mut(id).unwrap().color = Some(ui::theme::tokens::Rgba::hex(0xE0705A));
    let again = file::from_str(&file::to_string(&p)).unwrap();
    assert_eq!(again.arrangement.lanes[0].name, "Lead");
    assert_eq!(ui::state::rgb_hex(again.arrangement.lanes[3].color), 0x4FA8E0);
    assert_eq!(again.arrangement.clip(id).unwrap().color.map(ui::state::rgb_hex), Some(0xE0705A));
}

/// Version 4 files (written by main 23b5da9, the last version 4 build; see
/// docs/songs/v4/HASHES.txt) open in version 5 unchanged: same render and
/// export hashes, no migration notes, and the format they had (48 kHz,
/// 16-bit: the export default then). Saved as version 5 they keep it.
const V4: &[(&str, u64, u64)] = &[
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392),
    ("layout_0", 0xcfb1b2f2944ffdd1, 0xf47f1cc8692ea02b),
    ("layout_1", 0xb80dc509df994208, 0x9ec3945fa7fad0c9),
    ("layout_2", 0x0ed6ecc43f6f774f, 0x2cf4414e02ee6487),
    ("layout_3", 0xbc25476e6dfa8234, 0xfe70d2abdfd92e7c),
    ("layout_4", 0x3af409d50e41d55f, 0x52524ce70fd784ae),
    ("raw_volumes", 0x136e23eea68f8974, 0x581df81971a9a724),
    ("saw_rate_50_inexact", 0xc9bbad44bc884ac6, 0x63cdd89507cba43f),
    ("scale_test", 0xc9b79314c1c34227, 0xcb219ee8ea5b1210),
    ("showcase", 0x4d7becc20e3b20c0, 0x7f5b9e8af55e3b25),
    ("volumes_mixed", 0xa3e670e8714b17e5, 0xa053d9b59200df6f),
];

#[test]
fn version_4_files_render_bit_identically_in_version_5() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v4");
    let mut bad = Vec::new();
    for &(name, want_r, want_e) in V4 {
        let text = std::fs::read_to_string(dir.join(format!("{name}.chipdaw"))).unwrap();
        assert!(text.contains("\"version\": 4"), "{name} is a version 4 file");
        let p = file::from_str(&text).unwrap();
        assert!(only_muted(&p), "{name}: v4 -> v5 changes nothing audible: {:?}", p.load_report);
        assert_eq!((p.rate, p.bits), (48_000, 16), "{name}: the export default it had");
        let v5 = file::to_string(&p);
        assert!(v5.contains(&format!("\"version\": {}", file::VERSION)) && v5.contains("\"rate\": 48000") && v5.contains("\"bits\": 16"), "{name}");
        let again = file::from_str(&v5).unwrap();
        assert_eq!((again.rate, again.bits), (48_000, 16));
        assert_eq!(again.arrangement.lanes, p.arrangement.lanes, "{name}: names and colours kept");
        if !rendered_before("v4", "export", (want_r, want_e, 1), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let e = render::hash(&export::render(&p));
            if (r, e) != (want_r, want_e) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x})"));
            }
            if bare(&again) != bare(&p) {
                assert_eq!(render::hash(&export::render(&again)), e, "{name}: v5 round trip");
            }
        }
    }
    // The renamed, recoloured track of demo_band survives.
    let demo = file::from_str(&std::fs::read_to_string(dir.join("demo_band.chipdaw")).unwrap()).unwrap();
    assert_eq!(demo.arrangement.lanes[0].name, "Lead");
    assert_eq!(ui::state::rgb_hex(demo.arrangement.lanes[3].color), 0x4FA8E0);
    assert!(bad.is_empty(), "{}", bad.join("
"));
}

#[test]
fn project_format_is_saved_and_checked() {
    let mut p = file::Project::new_legacy();
    assert_eq!((p.rate, p.bits), (file::DEFAULT_PROJECT_RATE, file::DEFAULT_BIT_DEPTH));
    p.rate = 44_100;
    p.bits = 16;
    let text = file::to_string(&p);
    let again = file::from_str(&text).unwrap();
    assert_eq!((again.rate, again.bits), (44_100, 16));
    let odd = text.replacen("\"bits\": 16", "\"bits\": 20", 1);
    assert!(file::from_str(&odd).unwrap_err().contains("bit depth 20"));
}

/// Version 5 files (written by main 8644ff3, the last version 5 build; see
/// docs/songs/v5/HASHES.txt) open in version 6 unchanged: 72 px rows, pan
/// centred, 0 dB (unity: the plain mix runs), the same hashes. Saved as
/// version 6 they write none of the new fields.
const V5: &[(&str, u64, u64)] = V4;

#[test]
fn version_5_files_render_bit_identically_in_version_6() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v5");
    let mut bad = Vec::new();
    for &(name, want_r, want_e) in V5 {
        let text = std::fs::read_to_string(dir.join(format!("{name}.chipdaw"))).unwrap();
        assert!(text.contains("\"version\": 5"), "{name} is a version 5 file");
        let p = file::from_str(&text).unwrap();
        assert!(only_muted(&p), "{name}: {:?}", p.load_report);
        for l in &p.arrangement.lanes {
            assert_eq!((l.height, l.pan, l.vol_db), (72.0, 0, 0.0), "{name}");
        }
        assert_eq!(p.arrangement.gains(p.target), [1.0; 8]);
        let v6 = file::to_string(&p);
        assert!(v6.contains(&format!("\"version\": {}", file::VERSION)) && !v6.contains("\"height\"") && !v6.contains("\"pan\"") && !v6.contains("\"volume_db\""), "{name}");
        let again = file::from_str(&v6).unwrap();
        assert_eq!(again.arrangement.lanes, p.arrangement.lanes);
        if !rendered_before("v5", "export", (want_r, want_e, 1), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let e = render::hash(&export::render(&p));
            if (r, e) != (want_r, want_e) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x})"));
            }
            if bare(&again) != bare(&p) {
                assert_eq!(render::hash(&export::render(&again)), e, "{name}: v6 round trip");
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Polish 2 §3/§4: heights, pan and volume are saved per track; a track at
/// +6 dB renders louder, at −inf silent, and the others are untouched.
#[test]
fn heights_pan_and_volume_are_saved_from_version_6() {
    let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v5/showcase.chipdaw")).unwrap();
    let mut p = file::from_str(&text).unwrap();
    let base = export::render(&p);
    p.arrangement.lanes[0].height = 144.0;
    p.arrangement.lanes[1].pan = -25;
    p.arrangement.lanes[2].vol_db = f32::NEG_INFINITY;
    p.arrangement.lanes[3].vol_db = -3.5;
    let saved = file::to_string(&p);
    assert!(saved.contains("\"volume_db\": \"-inf\"") && saved.contains("\"pan\": -25") && saved.contains("\"height\": 144.0"), "{saved}");
    let again = file::from_str(&saved).unwrap();
    assert_eq!(again.arrangement.lanes, p.arrangement.lanes);
    // The height isn't heard; the volumes are. Pan off centre on a track
    // with a channel is a studio feature (phase A spec §2, K-08; T45 replaces
    // "pan is pinned on a locked track"): it plays as a studio track, panned.
    let mut height_only = file::from_str(&text).unwrap();
    height_only.arrangement.lanes[0].height = 144.0;
    assert_eq!(render::hash(&export::render(&height_only)), render::hash(&base));
    assert_ne!(render::hash(&export::render(&again)), render::hash(&base));
    let mut pan_only = file::from_str(&text).unwrap();
    pan_only.arrangement.lanes[1].pan = -25;
    assert_eq!((pan_only.arrangement.lanes[1].channel.is_some(), pan_only.arrangement.console(&pan_only.arrangement.lanes[1], pan_only.target)), (true, None));
    assert_eq!(ui::tracks::channels(&pan_only.arrangement, pan_only.target), 2, "heard panned: a stereo project");
    // Out-of-range heights are clamped to the 4 px steps.
    let odd = saved.replacen("\"height\": 144.0", "\"height\": 1000.0", 1);
    assert_eq!(file::from_str(&odd).unwrap().arrangement.lanes[0].height, 300.0);
}

/// BA16: a compact row (under the old 72 px floor) saves its height and
/// opens at it; a row at the default height is still left out, so a file
/// without compact rows saves byte for byte as before.
#[test]
fn compact_heights_round_trip_and_the_default_is_left_out() {
    let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v5/showcase.chipdaw")).unwrap();
    let mut p = file::from_str(&text).unwrap();
    let plain = file::to_string(&p);
    assert!(!plain.contains("\"height\""), "the default height is left out");
    p.arrangement.lanes[0].height = 24.0;
    p.arrangement.lanes[1].height = 40.0;
    let saved = file::to_string(&p);
    assert!(saved.contains("\"height\": 24.0") && saved.contains("\"height\": 40.0"), "{saved}");
    assert_eq!(file::from_str(&saved).unwrap().arrangement.lanes, p.arrangement.lanes);
    let low = saved.replacen("\"height\": 24.0", "\"height\": 3.0", 1);
    assert_eq!(file::from_str(&low).unwrap().arrangement.lanes[0].height, 24.0, "clamped to the smallest row");
}

/// Format v6 files written by the last version 6 build (main 0e669ac, with
/// docs/songs/v6/v6corpus.rs.txt), and their hashes from that build
/// (docs/songs/v6/HASHES.txt). Version 7 (Batch 4a §4.2): tracks are
/// instruments; a v6 file opens with every track locked to its channel and
/// must sound exactly as before.
const V6: &[(&str, u64, u64)] = &[
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392),
    ("layout_0", 0xcfb1b2f2944ffdd1, 0xf47f1cc8692ea02b),
    ("layout_1", 0xb80dc509df994208, 0x9ec3945fa7fad0c9),
    ("layout_2", 0x0ed6ecc43f6f774f, 0x2cf4414e02ee6487),
    ("layout_3", 0xbc25476e6dfa8234, 0xfe70d2abdfd92e7c),
    ("layout_4", 0x3af409d50e41d55f, 0x52524ce70fd784ae),
    ("raw_volumes", 0x136e23eea68f8974, 0x581df81971a9a724),
    ("saw_rate_50_inexact", 0xc9bbad44bc884ac6, 0x63cdd89507cba43f),
    ("scale_test", 0xc9b79314c1c34227, 0xcb219ee8ea5b1210),
    ("showcase", 0x4d7becc20e3b20c0, 0x7f5b9e8af55e3b25),
    ("volumes_mixed", 0xa3e670e8714b17e5, 0xa053d9b59200df6f),
    ("v6_rows_pan_mute", 0xc4e26331902c2509, 0x28e2d8d34ff17549),
    ("v6_vrc6_unused", 0x944458958f7c7cfa, 0x095c1eeda0062d26),
    ("v6_2a03_vrc6_clips", 0xcfb1b2f2944ffdd1, 0xf47f1cc8692ea02b),
];

fn v6_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v6")
}

#[test]
fn version_6_files_render_bit_identically_in_version_7() {
    use ui::state::Target;
    let mut bad = Vec::new();
    for &(name, want_r, want_e) in V6 {
        let text = std::fs::read_to_string(v6_dir().join(format!("{name}.chipdaw"))).unwrap();
        assert!(text.contains("\"version\": 6"), "{name} is a version 6 file");
        let p = file::from_str(&text).unwrap();
        assert!(only_muted(&p), "{name}: v6 -> v7 changes nothing audible: {:?}", p.load_report);
        // Every track with clips (or in the profile) is locked to its own channel.
        let vrc6_clips = p.arrangement.clips.iter().any(|c| c.lane >= 5);
        for (i, l) in p.arrangement.lanes.iter().enumerate() {
            let has_clips = p.arrangement.clips.iter().any(|c| c.lane == i);
            if p.target.has_channel(i) || has_clips {
                assert_eq!(l.channel, Some(i), "{name}: track {i} locked to its channel");
            } else {
                assert_eq!(l.channel, None, "{name}: an empty VRC6 track under NES is a studio track");
            }
        }
        if text.contains("\"chip\": \"2A03+VRC6\"") {
            assert_eq!(p.target, if vrc6_clips { Target::FamicomVrc6 } else { Target::Nes2A03 }, "{name}: the profile");
        } else {
            assert_eq!(p.target, Target::Nes2A03, "{name}");
        }
        // Saved as version 7 and reloaded: still the same sound and tracks.
        let v7 = file::to_string(&p);
        assert!(v7.contains(&format!("\"version\": {}", file::VERSION)) && v7.contains("\"tracks\""), "{name}");
        let again = file::from_str(&v7).unwrap();
        assert_eq!(again.arrangement.lanes, p.arrangement.lanes, "{name}");
        assert_eq!((again.target, again.filter, again.filter_auto), (p.target, p.filter, p.filter_auto), "{name}");
        assert_eq!((&again.mute, &again.solo), (&p.mute, &p.solo), "{name}");
        if !rendered_before("v6", "export", (want_r, want_e, 1), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let e = render::hash(&export::render(&p));
            if (r, e) != (want_r, want_e) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x})"));
            }
            if bare(&again) != bare(&p) {
                assert_eq!(render::hash(&export::render(&again)), e, "{name}: v7 round trip");
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A 2A03 + VRC6 song with empty VRC6 lanes opens as NES; its automatic
/// filter (the Famicom stage) is kept as an explicit choice so it sounds the
/// same.
#[test]
fn an_unused_vrc6_opens_as_nes_with_its_filter_kept() {
    let p = file::load(&v6_dir().join("v6_vrc6_unused.chipdaw")).unwrap();
    assert_eq!(p.target, ui::state::Target::Nes2A03);
    assert_eq!((p.filter, p.filter_auto), (engine::FilterMode::Famicom, false));
    assert!(p.arrangement.lanes[5..].iter().all(|l| l.channel.is_none()));
    assert!(!ui::tracks::budget(&p.arrangement, p.target).over());
    // 2A03 with VRC6 clips: locked to channels the profile lacks (over budget).
    let q = file::load(&v6_dir().join("v6_2a03_vrc6_clips.chipdaw")).unwrap();
    assert!(ui::tracks::budget(&q.arrangement, q.target).over());
}

/// A track on a channel the old profile lacked was silent; format 12 plays
/// it as a studio track (C-01), so an old file opens with it muted and the
/// song sounds the same (its hashes above). The load report says so; the
/// track keeps its channel, and unmuting it is all it takes to hear it.
#[test]
fn an_old_track_the_profile_silenced_opens_muted() {
    let q = file::load(&v6_dir().join("v6_2a03_vrc6_clips.chipdaw")).unwrap();
    assert_eq!(q.target, ui::state::Target::Nes2A03);
    let a = &q.arrangement;
    let stray: Vec<usize> = (0..a.lanes.len()).filter(|&i| a.lanes[i].channel.is_some_and(|c| !q.target.has_channel(c))).collect();
    let with_clips: Vec<usize> = stray.iter().copied().filter(|&i| a.clips.iter().any(|c| c.lane == i)).collect();
    assert!(!with_clips.is_empty(), "the scenario: a VRC6 track with clips under NES");
    for (i, l) in a.lanes.iter().enumerate() {
        assert_eq!(q.mute.contains(l.id), with_clips.contains(&i), "track {i}");
    }
    for &i in &with_clips {
        let name = &a.lanes[i].name;
        assert!(q.load_report.iter().any(|l| l.contains(name.as_str()) && l.contains("muted")), "{name}: {:?}", q.load_report);
    }
    // Unmuted, it is heard (as a studio track).
    let mut heard = q.clone();
    heard.mute = Default::default();
    assert_ne!(render::hash(&render::render(&heard, 4.0)), render::hash(&render::render(&q, 4.0)));
    // A format 12 file keeps its mute state as saved: nothing is muted on open.
    let again = file::from_str(&file::to_string(&heard)).unwrap();
    assert!(again.mute.0.is_empty() && again.load_report.is_empty(), "{:?}", again.load_report);
}

/// A v6 track at -3 dB is put on its channel like every other, so it plays
/// at the chip's level now: the load report says so, and lists the -3 dB as
/// dropped (format 12 keeps no "before lock" values; phase A spec §4).
#[test]
fn a_v6_fader_is_reported_and_dropped() {
    let p = file::load(&v6_dir().join("v6_fader_minus3.chipdaw")).unwrap();
    assert!(p.load_report.iter().any(|l| l.contains("Lead") && l.contains("−3.0 dB") && l.contains("plays at the chip's level") && l.contains("not kept")), "{:?}", p.load_report);
    assert_eq!((p.arrangement.lanes[0].vol_db, p.arrangement.lanes[0].channel), (0.0, Some(0)));
    // It renders as the 0 dB song (the demo) now.
    assert_eq!(render::hash(&export::render(&p)), 0x718e7038e7ea2392);
    // Saved as version 12 there is nothing to restore: the fader stays.
    let text = file::to_string(&p);
    assert!(!text.contains("before_lock") && text.contains("\"channel\": \"2a03_p1\""));
    let mut q = file::from_str(&text).unwrap();
    assert!(q.load_report.is_empty(), "{:?}", q.load_report);
    q.arrangement.make_studio(0);
    assert_eq!(q.arrangement.lanes[0].vol_db, 0.0);
}

/// Version 7 files (docs/songs/v7, written by the build before Batch 4b,
/// hashes from it): (file, render::render hash, export::render hash).
const V7: &[(&str, u64, u64)] = &[
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392),
    ("showcase", 0x4d7becc20e3b20c0, 0x7f5b9e8af55e3b25),
    ("layout_2", 0x0ed6ecc43f6f774f, 0x2cf4414e02ee6487),
    ("v6_rows_pan_mute", 0xc4e26331902c2509, 0x28e2d8d34ff17549),
    ("v6_vrc6_unused", 0x944458958f7c7cfa, 0x095c1eeda0062d26),
    ("scale_test", 0xc9b79314c1c34227, 0xcb219ee8ea5b1210),
    // Studio tracks: re-baselined in Batch 5 A3 (studio voices made bipolar;
    // the old hashes are in docs/batch5/a3-rebaseline.md).
    ("v7_studio_demo", 0x7a4d382d59dfa361, 0x80a4ffe0a991ff94),
    ("v7_studio_fader_voices", 0x6ae602084a46e794, 0x8e5e13f184db0e85),
    ("v7_studio_showcase", 0x318838208dce4393, 0xef263a8fd22fd984),
];

fn v7_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v7")
}

/// B4B (format v8): version 7 files open with one unison voice, no detune
/// or drift, and every file with no panned studio track renders exactly as
/// the build before Batch 4b did, through the mono path (studio tracks
/// included); saved as version 8 and reloaded, still the same.
#[test]
fn version_7_files_render_bit_identically_in_version_8() {
    let mut bad = Vec::new();
    for &(name, want_r, want_e) in V7 {
        let text = std::fs::read_to_string(v7_dir().join(format!("{name}.chipdaw"))).unwrap();
        assert!(text.contains("\"version\": 7"), "{name} is a version 7 file");
        let p = file::from_str(&text).unwrap();
        assert!(p.arrangement.lanes.iter().all(|l| l.unison == ui::state::Unison::default()), "{name}");
        assert_eq!(ui::tracks::channels(&p.arrangement, p.target), 1, "{name}: mono");
        let v8 = file::to_string(&p);
        assert!(v8.contains(&format!("\"version\": {}", file::VERSION)) && !v8.contains("\"unison\""), "{name}: defaults aren't written");
        let again = file::from_str(&v8).unwrap();
        assert_eq!(again.arrangement.lanes, p.arrangement.lanes, "{name}");
        if !rendered_before("v7", "export", (want_r, want_e, 1), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let e = render::hash(&export::render(&p));
            if (r, e) != (want_r, want_e) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x})"));
            }
            if bare(&again) != bare(&p) {
                assert_eq!(render::hash(&export::render(&again)), e, "{name}: v8 round trip");
            }
        }
        // The two-channel render of a mono project is the mono render: here
        // unless a version 8-11 row pins this song's two-channel render.
        if !rendered_before(ALL, "channels", (want_r, want_e, 1), &p) {
            let (x, ch) = export::render_channels(&p);
            assert_eq!((ch, render::hash(&x)), (1, want_e), "{name}: render_channels");
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// A version 7 studio track at 20L: the pan was saved, not heard; from
/// version 8 it is heard. Centred again it is the version 7 sound exactly.
#[test]
fn a_v7_panned_studio_track_is_heard_now() {
    let p = file::load(&v7_dir().join("v7_studio_panned.chipdaw")).unwrap();
    assert_eq!((p.arrangement.lanes[0].pan, ui::tracks::channels(&p.arrangement, p.target)), (-20, 2));
    let (x, ch) = export::render_channels(&p);
    assert_eq!(ch, 2);
    let (l, r): (Vec<f32>, Vec<f32>) = x.as_chunks::<2>().0.iter().map(|f| (f[0], f[1])).unzip();
    assert_ne!(render::hash(&l), render::hash(&r), "panned: the channels differ");
    // Version 7 rendered the panned file as if centred: centred again, it
    // is that sound exactly (the hash from the old build).
    let mut q = p.clone();
    q.arrangement.lanes[0].pan = 0;
    // Batch 5 A3 re-baselined it (studio voices bipolar; was 0x1b1742f7c9b4dd4d);
    // T49 re-based it (console notes through the 6502 engine; was 0x110ab1b1ebd43407).
    // T53 re-based it (the VRC6 saw fix, d-2026-12-06-14; was 0xe17a0522c5090bd2).
    assert_eq!(render::hash(&export::render(&q)), 0xf4b5a42a0fa430b6);
    // A v8 file keeps unison, detune and drift.
    let mut u = p.clone();
    u.arrangement.lanes[0].unison = ui::state::Unison { voices: 3, detune: 15, drift: 4 };
    let again = file::from_str(&file::to_string(&u)).unwrap();
    assert_eq!(again.arrangement.lanes[0].unison, u.arrangement.lanes[0].unison);
    assert!(file::to_string(&u).contains("\"unison\": 3"));
}

/// RENAME.md: every `.chipdaw` file in the corpus (every format version)
/// opens, saves as `.cartwave` and opens again with the same text and the
/// same sound. The corpus keeps its `.chipdaw` files: they are the old files
/// this tests.
#[test]
fn every_corpus_file_round_trips_through_a_cartwave_file() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files: Vec<std::path::PathBuf> = vec![root.join("docs/songs/scale_test.chipdaw"), root.join("docs/batch4a/songs/stress64.chipdaw")];
    for v in ["v2", "v3", "v4", "v5", "v6", "v7", "v8"] {
        for e in std::fs::read_dir(root.join("docs/songs").join(v)).unwrap() {
            let path = e.unwrap().path();
            if path.extension().is_some_and(|x| x == file::LEGACY_EXTENSION) {
                files.push(path);
            }
        }
    }
    assert!(files.len() >= 60, "the corpus is there ({} files)", files.len());
    let out = std::env::temp_dir().join(format!("cartwave-corpus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    for (i, path) in files.iter().enumerate() {
        let p = file::load(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let to = out.join(format!("{i}.{}", file::EXTENSION));
        file::save(&p, &to).unwrap();
        let q = file::load(&to).unwrap();
        assert_eq!(file::to_string(&q), file::to_string(&p), "{}", path.display());
        // The short render (the golden test's): the full export of 60 files
        // is what the version tests above already pin.
        assert_eq!(render::hash(&render::render(&q, 2.0)), render::hash(&render::render(&p, 2.0)), "{}", path.display());
    }
    let _ = std::fs::remove_dir_all(out);
}

/// Version 8 files (docs/songs/v8, written by the build before the Presets +
/// Browser batch, hashes from it): (file, render::render hash,
/// export::render_channels hash, channels).
const V8: &[(&str, u64, u64, u16)] = &[
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392, 1),
    ("showcase", 0x4d7becc20e3b20c0, 0x7f5b9e8af55e3b25, 1),
    ("layout_2", 0x0ed6ecc43f6f774f, 0x2cf4414e02ee6487, 1),
    ("scale_test", 0xc9b79314c1c34227, 0xcb219ee8ea5b1210, 1),
    // Studio tracks: re-baselined in Batch 5 A3 (docs/batch5/a3-rebaseline.md).
    ("v7_studio_demo", 0x7a4d382d59dfa361, 0x80a4ffe0a991ff94, 1),
    ("v7_studio_showcase", 0x318838208dce4393, 0xef263a8fd22fd984, 1),
    ("v8_studio_unison", 0x8824a53f1bfbccff, 0x5b4353a90c865a3d, 1),
    ("v8_studio_unison_panned", 0x06d49548ea826b7d, 0xdc8b77c99f9abe05, 2),
    ("v8_arps", 0xc685e4e6e091adcc, 0x5f1a889a653e48a3, 1),
];

/// PB (format 9): version 8 files open with every instrument's arpeggio
/// speed at 1 (every frame, the only speed there was) and render exactly as
/// the build before the batch did; saved as version 9 (the default speed
/// isn't written) and reloaded, still the same.
#[test]
fn version_8_files_render_bit_identically_in_version_9() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v8");
    let mut bad = Vec::new();
    for &(name, want_r, want_e, want_ch) in V8 {
        let text = std::fs::read_to_string(dir.join(format!("{name}.chipdaw"))).unwrap();
        assert!(text.contains("\"version\": 8"), "{name} is a version 8 file");
        let p = file::from_str(&text).unwrap();
        assert!(p.arrangement.instruments.entries.iter().all(|e| e.inst.inst.arp_speed == 1 && e.inst.kit.iter().all(|k| k.inst.arp_speed == 1)), "{name}");
        let v9 = file::to_string(&p);
        assert!(v9.contains(&format!("\"version\": {}", file::VERSION)) && !v9.contains("\"arp_speed\""), "{name}: the default isn't written");
        let again = file::from_str(&v9).unwrap();
        if !rendered_before("v8", "channels", (want_r, want_e, want_ch), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let (x, ch) = export::render_channels(&p);
            let e = render::hash(&x);
            if (r, e, ch) != (want_r, want_e, want_ch) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x}), {ch} channels"));
            }
            if bare(&again) != bare(&p) {
                assert_eq!(render::hash(&export::render_channels(&again).0), e, "{name}: v9 round trip");
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Version 9 files (docs/songs/v9, written by main before Batch 5, with
/// v9corpus.rs.txt; HASHES.txt there): (file, render hash, export hash,
/// channels) from the Batch 5 build before format 10 (main's own, except the
/// three files with studio tracks: A3's re-baseline).
const V9: &[(&str, u64, u64, u16)] = &[
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392, 1),
    ("showcase", 0x4d7becc20e3b20c0, 0x7f5b9e8af55e3b25, 1),
    ("layout_2", 0x0ed6ecc43f6f774f, 0x2cf4414e02ee6487, 1),
    ("scale_test", 0xc9b79314c1c34227, 0xcb219ee8ea5b1210, 1),
    ("v7_studio_demo", 0x7a4d382d59dfa361, 0x80a4ffe0a991ff94, 1),
    ("v8_studio_unison_panned", 0x06d49548ea826b7d, 0xdc8b77c99f9abe05, 2),
    ("v9_arp_speed", 0x7fdf1992e8ce32db, 0x224fe4f26d1a850f, 1),
    ("v9_vrc6_presets", 0x57a338208f904710, 0xd2ede8ff0fff750c, 1),
    ("v9_studio_presets", 0x82b166aa4be7948d, 0x14402926fe5726ca, 1),
];

/// B5 (format 10): version 9 files open with no automation and render exactly
/// as before the format bump; saved as version 10 (nothing new written) and
/// reloaded, still the same.
#[test]
fn version_9_files_render_bit_identically_in_version_10() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v9");
    let mut bad = Vec::new();
    for &(name, want_r, want_e, want_ch) in V9 {
        let text = std::fs::read_to_string(dir.join(format!("{name}.chipdaw"))).unwrap();
        assert!(text.contains("\"version\": 9"), "{name} is a version 9 file");
        let p = file::from_str(&text).unwrap();
        assert!(p.arrangement.automation.envs.is_empty(), "{name}");
        let v10 = file::to_string(&p);
        assert!(v10.contains(&format!("\"version\": {}", file::VERSION)) && !v10.contains("\"automation\"") && !v10.contains("\"auto_lanes\""), "{name}: nothing new written");
        let again = file::from_str(&v10).unwrap();
        if !rendered_before("v9", "channels", (want_r, want_e, want_ch), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let (x, ch) = export::render_channels(&p);
            let e = render::hash(&x);
            if (r, e, ch) != (want_r, want_e, want_ch) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x}), {ch} channels"));
            }
            if bare(&again) != bare(&p) {
                assert_eq!(render::hash(&export::render_channels(&again).0), e, "{name}: v10 round trip");
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// AU-10: a format 10 file keeps its automation (every point, value and
/// curve, the Main gain, the shown lanes) and sounds the same reloaded; the
/// automation is heard (the render differs from the same song without it).
#[test]
fn au10_format_10_round_trip() {
    use ui::automation::{AutoOwner, Envelope, Pt};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v9");
    let mut p = file::load(&dir.join("v9_vrc6_presets.chipdaw")).unwrap();
    let plain = render::hash(&export::render_channels(&p).0);
    let id0 = p.arrangement.lanes[0].id;
    let a = &mut p.arrangement.automation;
    *a.edit(&(AutoOwner::Track(id0), "chip.duty".into())) = Envelope::new(vec![Pt::new(0, 0.0), Pt { t: 3840, v: 3.0, c: 0.4 }]);
    *a.edit(&(AutoOwner::Main, "main.gain".into())) = Envelope::new(vec![Pt::new(0, 0.0), Pt::new(7680, ui::automation::DB_FLOOR)]);
    a.shown.insert(AutoOwner::Track(id0), vec!["chip.duty".into(), "macro.volume".into()]);
    let text = file::to_string(&p);
    assert!(text.contains("\"automation\"") && text.contains("\"main.gain\"") && text.contains("\"auto_lanes\""));
    let q = file::from_str(&text).unwrap();
    assert_eq!(q.arrangement.automation.envs, p.arrangement.automation.envs);
    assert_eq!(q.arrangement.automation.shown, p.arrangement.automation.shown);
    let h = render::hash(&export::render_channels(&q).0);
    assert_eq!(h, render::hash(&export::render_channels(&p).0), "the same sound reloaded");
    assert_ne!(h, plain, "the automation is heard");
    // A file naming a track that isn't there is refused with a clear message.
    let bad = text.replacen(&format!("\"track\": {id0}"), "\"track\": 999", 1);
    assert!(file::from_str(&bad).unwrap_err().contains("track 999"));
}

/// A version 9 instrument keeps its arpeggio speed, and the speed is heard.
#[test]
fn arp_speed_is_saved_and_heard() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs/v8");
    let p = file::load(&dir.join("v8_arps.chipdaw")).unwrap();
    let mut q = p.clone();
    let id = q.arrangement.instruments.lane_id(0);
    q.arrangement.instruments.get_mut(id).unwrap().inst.arp_speed = 3;
    let text = file::to_string(&q);
    assert!(text.contains("\"arp_speed\": 3"));
    let again = file::from_str(&text).unwrap();
    assert_eq!(again.arrangement.instruments.get(id).unwrap().inst.arp_speed, 3);
    assert_ne!(render::hash(&export::render(&again)), render::hash(&export::render(&p)), "a slower arpeggio sounds different");
}

/// Version 10 files (docs/songs/v10, written by the build before format 11,
/// with examples/v10corpus.rs; HASHES.txt there): (file, render hash, export hash,
/// channels) from that build.
const V10: &[(&str, u64, u64, u16)] = &[
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392, 1),
    ("v7_studio_demo", 0x7a4d382d59dfa361, 0x80a4ffe0a991ff94, 1),
    ("v8_studio_unison_panned", 0x06d49548ea826b7d, 0xdc8b77c99f9abe05, 2),
    ("v9_vrc6_presets", 0x57a338208f904710, 0xd2ede8ff0fff750c, 1),
    ("v10_locked_automation", 0x4b13d5e85c71ac3f, 0x5ec9b959b7159274, 1),
    ("v10_studio_automation", 0x217a572ad8943656, 0x5b763b8a7f29e280, 2),
];

/// A corpus file's text (a checkout may have turned its line ends).
fn text_of(dir: &str, name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs").join(dir);
    std::fs::read_to_string(dir.join(format!("{name}.cartwave"))).unwrap().replace("\r\n", "\n")
}

/// Format 12 (phase A spec §4): an older (7–11) file's text as this build
/// saves it. The version is the current one (format 13 changes nothing
/// else in such a file), `profile` is `target`, each track's `lock` is
/// its `channel` (same values), `before_lock` is gone; nothing else changes.
fn as_current(text: &str) -> serde_json::Value {
    let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
    v.as_object_mut().unwrap().insert("version".into(), file::VERSION.into());
    v
}

fn as_v12(text: &str) -> serde_json::Value {
    let mut v: serde_json::Value = serde_json::from_str(text).unwrap();
    let o = v.as_object_mut().unwrap();
    o.insert("version".into(), file::VERSION.into());
    let profile = o.remove("profile").expect("a version 7-11 file has a profile");
    o.insert("target".into(), profile);
    for t in o["tracks"].as_array_mut().unwrap() {
        let t = t.as_object_mut().unwrap();
        t.remove("before_lock");
        if let Some(c) = t.remove("lock") {
            t.insert("channel".into(), c);
        }
    }
    v
}

/// The files of `list` render and export as pinned, and are saved as they
/// were except for the format 12 renames (`as_v12`), and as version 12 once
/// more, byte for byte, after a reload.
fn assert_pinned(dir: &str, list: &[(&str, u64, u64, u16)]) {
    let mut bad = Vec::new();
    for &(name, want_r, want_e, want_ch) in list {
        let text = text_of(dir, name);
        assert!(text.contains(&format!("\"version\": {}", &dir[1..])), "{name} is a {dir} file");
        let p = file::from_str(&text).unwrap();
        let saved = file::to_string(&p);
        // A version 12 file saves as itself with the current version (format 13).
        let want = if dir == "v12" { as_current(&text) } else { as_v12(&text) };
        if serde_json::from_str::<serde_json::Value>(&saved).unwrap() != want {
            bad.push(format!("{name}: saved differently"));
        }
        if file::to_string(&file::from_str(&saved).unwrap()) != saved {
            bad.push(format!("{name}: saved differently after a reload"));
        }
        if !rendered_before(dir, "channels", (want_r, want_e, want_ch), &p) {
            let r = render::hash(&render::render(&p, secs(&p)));
            let (x, ch) = export::render_channels(&p);
            let e = render::hash(&x);
            if (r, e, ch) != (want_r, want_e, want_ch) {
                bad.push(format!("{name}: render {r:#018x} (want {want_r:#018x}), export {e:#018x} (want {want_e:#018x}), {ch} channels"));
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// T5 (format 11): version 10 files open and render exactly as before the
/// bump, and are saved as they were (from format 12 with its renames).
#[test]
fn version_10_files_render_and_save_identically() {
    assert_pinned("v10", V10);
}

/// The migration 10 -> 11 was exact, and stays so in format 12: a tempo
/// envelope added to a version 10 file adds that one record, nothing else
/// (beyond format 12's renames); taken away again, it is the version 10 file
/// as format 12 saves it.
#[test]
fn a_tempo_envelope_adds_one_record_and_back() {
    use ui::automation::{AutoOwner, Envelope, Pt};
    let key = (AutoOwner::Main, "song.tempo".to_string());
    for &(name, ..) in V10 {
        let v10 = text_of("v10", name);
        let mut p = file::from_str(&v10).unwrap();
        let plain = file::to_string(&p);
        *p.arrangement.automation.edit(&key) = Envelope::new(vec![Pt::new(0, 70.5), Pt { t: 3840, v: 200.25, c: 0.3 }, Pt::new(3840, 90.0)]);
        let v11 = file::to_string(&p);
        let (a, mut b) = (as_v12(&v10), serde_json::from_str::<serde_json::Value>(&v11).unwrap());
        let list = b["automation"].as_array_mut().unwrap();
        let n = list.iter().position(|r| r["param"] == "song.tempo").unwrap();
        assert_eq!(list.remove(n)["points"].as_array().unwrap().len(), 3, "{name}");
        // A file without other automation has no list at all.
        if list.is_empty() {
            b.as_object_mut().unwrap().remove("automation");
        }
        assert_eq!(a, b, "{name}: nothing else differs");
        let q = file::from_str(&v11).unwrap();
        assert!(q.load_report.is_empty(), "{name}: nothing to report");
        assert_eq!(q.arrangement.automation.envs, p.arrangement.automation.envs, "{name}");
        assert_eq!(file::to_string(&q), v11, "{name}: saved again as it was");
        // Its last point deleted: an empty envelope is none.
        p.arrangement.automation.edit(&key).points.clear();
        assert_eq!(file::to_string(&p), plain, "{name}");
    }
}

/// Version 11 files (docs/songs/v11, written by the build that brought format
/// 11; HASHES.txt there): pinned from here on.
const V11: &[(&str, u64, u64, u16)] = &[
    ("v11_tempo_locked", 0x38b4deccc4c76178, 0xc98c98854a908a67, 1),
    ("v11_tempo_studio", 0x994821b874de8fe3, 0xf8071a393015af72, 2),
];

#[test]
fn version_11_files_render_as_pinned() {
    for &(name, ..) in V11 {
        assert!(text_of("v11", name).contains("\"song.tempo\""), "{name}");
    }
    assert_pinned("v11", V11);
}

/// A newer file is refused on its version alone, before anything else in it
/// is read, with the message that says what to do. Every build has had this
/// check, with its own newest version: a version 11 file gets it there.
#[test]
fn a_newer_file_is_refused_cleanly() {
    let next = file::NEWEST + 1;
    let newer = format!(r#"{{ "format": "chipdaw", "version": {next}, "something": "this build can't know" }}"#);
    let e = file::from_str(&newer).unwrap_err();
    assert!(e.contains(&format!("newer Cartwave (file format version {next})")) && e.contains(&format!("reads format {}", file::NEWEST)) && e.contains("Update Cartwave"), "{e}");
}

/// The console hash (phase A spec §4): the export with every studio track
/// muted, as `examples/corpus_hashes.rs` prints it.
fn console_hash(p: &file::Project) -> u64 {
    let mut q = p.clone();
    for l in &q.arrangement.lanes {
        if l.channel.is_none() {
            q.mute.set(l.id, true);
            q.solo.set(l.id, false);
        }
    }
    render::hash(&export::render_channels(&q).0)
}

/// T43 (format 12, phase A spec §4 steps 3–4): one file of every older
/// version (1–11) opens, renders, exports and plays its console tracks with
/// the same hashes after being saved as version 12 and reopened; the
/// version 12 text has none of the old names, and saves again unchanged.
#[test]
fn every_old_version_saves_as_version_12_with_the_same_hashes() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/songs");
    let files = [
        ("scale_test.chipdaw", 1),
        ("v2/demo_band.chipdaw", 2),
        ("v3/showcase.chipdaw", 3),
        ("v4/layout_2.chipdaw", 4),
        ("v5/volumes_mixed.chipdaw", 5),
        ("v6/v6_fader_minus3.chipdaw", 6),
        ("v7/v6_rows_pan_mute.chipdaw", 7),
        ("v8/v8_studio_unison_panned.chipdaw", 8),
        ("v9/v9_studio_presets.chipdaw", 9),
        ("v10/v10_locked_automation.cartwave", 10),
        ("v11/v11_tempo_studio.cartwave", 11),
    ];
    for (rel, version) in files {
        let text = std::fs::read_to_string(root.join(rel)).unwrap();
        assert!(text.contains(&format!("\"version\": {version},")), "{rel} is a version {version} file");
        let p = file::from_str(&text).unwrap();
        let hashes = |p: &file::Project| (render::hash(&render::render(p, 4.0)), render::hash(&export::render_channels(p).0), console_hash(p));
        let before = hashes(&p);
        let v12 = file::to_string(&p);
        assert!(v12.contains(&format!("\"version\": {},", file::VERSION)) && v12.contains("\"target\": ") && !v12.contains("\"profile\"") && !v12.contains("\"lock\"") && !v12.contains("before_lock"), "{rel}");
        let q = file::from_str(&v12).unwrap();
        assert!(q.load_report.is_empty(), "{rel}: {:?}", q.load_report);
        assert_eq!(q.target, p.target, "{rel}");
        assert_eq!(q.arrangement.lanes, p.arrangement.lanes, "{rel}");
        assert_eq!(hashes(&q), before, "{rel}: render, export and console hashes");
        assert_eq!(file::to_string(&q), v12, "{rel}: saved again unchanged");
    }
}

/// T43: a version 7–11 track's `before_lock` (fader and pan saved at lock
/// time) was never heard; the file opens without it, sounds the same, and
/// the load report lists the values.
#[test]
fn a_dropped_before_lock_is_listed_in_the_load_report() {
    let text = std::fs::read_to_string(v7_dir().join("v6_rows_pan_mute.chipdaw")).unwrap();
    assert!(text.contains("before_lock"));
    let p = file::from_str(&text).unwrap();
    let lines: Vec<&String> = p.load_report.iter().filter(|l| l.contains("before it was put on its voice") && l.contains("aren't kept")).collect();
    assert_eq!(lines.len(), text.matches("\"before_lock\"").count(), "{:?}", p.load_report);
    let (r, e, ..) = V7.iter().copied().find(|v| v.0 == "v6_rows_pan_mute").map(|v| (v.1, v.2, 0)).unwrap();
    assert_eq!((render::hash(&render::render(&p, secs(&p))), render::hash(&export::render(&p))), (r, e));
}

/// T43: each version has only its own names. A version 12 file with
/// `profile`, `lock` or `before_lock`, or an older one with `target` or
/// `channel`, is a damaged file; a channel of the wrong voice type, an
/// unknown channel or target, and two tracks on one channel are refused.
#[test]
fn version_12_names_are_checked() {
    let v12 = file::to_string(&file::from_str(&text_of("v10", "demo_band")).unwrap());
    assert!(file::from_str(&v12).is_ok());
    let bad = [
        v12.replacen("\"target\"", "\"profile\"", 1),
        v12.replacen("\"channel\"", "\"lock\"", 1),
        v12.replacen("\"channel\": \"2a03_p1\"", "\"channel\": \"2a03_p1\",\n      \"before_lock\": [-3.0, 0]", 1),
        v12.replacen(&format!("\"version\": {}", file::VERSION), "\"version\": 11", 1),
        v12.replacen("\"target\": \"famicom+vrc6\"", "\"target\": \"vrc7\"", 1),
        v12.replacen("\"channel\": \"2a03_p1\"", "\"channel\": \"2a03_p9\"", 1),
        v12.replacen("\"channel\": \"2a03_p1\"", "\"channel\": \"2a03_tri\"", 1),
        v12.replacen("\"channel\": \"2a03_p1\"", "\"channel\": \"2a03_p2\"", 1),
    ];
    for (i, b) in bad.iter().enumerate() {
        assert_ne!(b, &v12, "case {i} changed the text");
        assert!(file::from_str(b).is_err(), "case {i} is refused");
    }
}

/// Version 12 files (docs/songs/v12, written by this build from the version
/// 10 and 11 corpus; HASHES.txt there): the same hashes as those files.
const V12: &[(&str, u64, u64, u16)] = &[
    ("demo_band", 0x2dfaafae1934b8b9, 0x718e7038e7ea2392, 1),
    ("v7_studio_demo", 0x7a4d382d59dfa361, 0x80a4ffe0a991ff94, 1),
    ("v8_studio_unison_panned", 0x06d49548ea826b7d, 0xdc8b77c99f9abe05, 2),
    ("v9_vrc6_presets", 0x57a338208f904710, 0xd2ede8ff0fff750c, 1),
    ("v10_locked_automation", 0x4b13d5e85c71ac3f, 0x5ec9b959b7159274, 1),
    ("v10_studio_automation", 0x217a572ad8943656, 0x5b763b8a7f29e280, 2),
    ("v11_tempo_locked", 0x38b4deccc4c76178, 0xc98c98854a908a67, 1),
    ("v11_tempo_studio", 0x994821b874de8fe3, 0xf8071a393015af72, 2),
];

#[test]
fn version_12_files_render_as_pinned() {
    assert_pinned("v12", V12);
}
