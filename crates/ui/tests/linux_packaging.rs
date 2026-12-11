//! The Linux package (packaging/linux, LX6) names the app the way the app
//! names itself: the desktop entry, its icon and the AppStream metadata carry
//! `identity::APP_ID` (the Wayland app id, which a desktop matches to the
//! entry's file name), and the copyright holder is `identity::AUTHOR`.

use std::path::{Path, PathBuf};
use ui::identity::{APP_ID, APP_NAME, AUTHOR};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    let p = root().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The `key=value` lines of the desktop entry's main group.
fn entry(text: &str) -> Vec<(String, String)> {
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("[Desktop Entry]"));
    lines
        .take_while(|l| !l.starts_with('['))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let (k, v) = l.split_once('=').unwrap_or_else(|| panic!("not key=value: {l}"));
            (k.to_string(), v.to_string())
        })
        .collect()
}

#[test]
fn the_desktop_entry_is_named_by_the_app_id() {
    let e = entry(&read(&format!("packaging/linux/{APP_ID}.desktop")));
    let get = |k: &str| e.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    assert_eq!(get("Type"), Some("Application"));
    assert_eq!(get("Name"), Some(APP_NAME));
    assert_eq!(get("Icon"), Some(APP_ID));
    // The binary the AppImage installs (crates/app/Cargo.toml [[bin]]), with one file.
    assert_eq!(get("Exec"), Some("cartwave %f"));
    assert_eq!(get("Terminal"), Some("false"));
    let keys: Vec<&str> = e.iter().map(|(k, _)| k.as_str()).collect();
    let mut unique = keys.clone();
    unique.dedup();
    assert_eq!(keys.len(), unique.len(), "a key twice: {keys:?}");
}

#[test]
fn the_metadata_names_the_app_and_its_author() {
    let m = read(&format!("packaging/linux/{APP_ID}.metainfo.xml"));
    assert!(m.contains(&format!("<id>{APP_ID}</id>")));
    assert!(m.contains(&format!("<name>{APP_NAME}</name>")));
    assert!(m.contains(&format!("<name>{AUTHOR}</name>")), "the developer is {AUTHOR}");
    assert!(m.contains(&format!("<launchable type=\"desktop-id\">{APP_ID}.desktop</launchable>")));
    assert!(m.contains("<project_license>MIT OR Apache-2.0</project_license>"));
}

#[test]
fn the_build_script_installs_what_the_entry_names() {
    let s = read("packaging/linux/build-appimage.sh");
    assert!(s.contains(&format!("ID={APP_ID}\n")), "build-appimage.sh's ID is the app id");
    assert!(s.contains("assets/icons/hicolor/*/apps/cartwave."), "build-appimage.sh installs the hicolor set");
    // The app icon's Linux set (ASSETS.md): every size, and the scalable drawing.
    let hicolor = root().join("assets/icons/hicolor");
    for px in [16, 22, 24, 32, 48, 64, 128, 256, 512] {
        let png = std::fs::read(hicolor.join(format!("{px}x{px}/apps/cartwave.png"))).unwrap();
        assert_eq!(&png[1..4], b"PNG", "{px} px");
        let (w, h) = (u32::from_be_bytes(png[16..20].try_into().unwrap()), u32::from_be_bytes(png[20..24].try_into().unwrap()));
        assert_eq!((w, h), (px, px), "{px} px icon's size");
    }
    assert!(read("assets/icons/hicolor/scalable/apps/cartwave.svg").starts_with("<svg "));
    let run = read("packaging/linux/AppRun");
    assert!(run.starts_with("#!/bin/sh\n"));
    assert!(run.contains("exec \"$HERE/usr/bin/cartwave\" \"$@\""));
}

/// What the AppImage's runtime contains is in THIRD_PARTY_NOTICES, with a
/// link to its source (d-2026-12-10-34).
#[test]
fn the_notices_list_the_appimage_runtime() {
    let n = read("THIRD_PARTY_NOTICES.md");
    for part in ["AppImage type2 runtime", "libfuse", "LGPL-2.1", "squashfuse", "musl", "zstd", "zlib", "https://github.com/AppImage/type2-runtime"] {
        assert!(n.contains(part), "THIRD_PARTY_NOTICES.md names {part}");
    }
    assert!(read("packaging/linux/build-appimage.sh").contains("type2-runtime"));
}
