//! MC3: the macOS dev wrapper carries Cartwave's icon (`assets/icons/Cartwave.icns`,
//! made by `tools/assets/make_icns.py`), so the Dock and Cmd-Tab show it and
//! not the generic app icon.

use crate::dev_bundle::{icon_path, info_plist, ICON, ICON_FILE};
use std::path::{Path, PathBuf};

/// The .icns entries: (type, PNG width, PNG height).
fn entries(icns: &[u8]) -> Vec<(String, u32, u32)> {
    assert_eq!(&icns[..4], b"icns");
    assert_eq!(u32::from_be_bytes(icns[4..8].try_into().unwrap()) as usize, icns.len(), "the header's length is the file's");
    let mut out = Vec::new();
    let mut i = 8;
    while i < icns.len() {
        let kind = String::from_utf8_lossy(&icns[i..i + 4]).into_owned();
        let n = u32::from_be_bytes(icns[i + 4..i + 8].try_into().unwrap()) as usize;
        let png = &icns[i + 8..i + n];
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "{kind}: a PNG");
        let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(png[20..24].try_into().unwrap());
        out.push((kind, w, h));
        i += n;
    }
    assert_eq!(i, icns.len(), "the entries end where the file does");
    out
}

#[test]
fn the_icon_has_every_size_the_dock_and_finder_use() {
    let got = entries(ICON);
    let want = [("icp4", 16), ("icp5", 32), ("ic11", 32), ("ic12", 64), ("ic07", 128), ("ic13", 256), ("ic08", 256), ("ic14", 512), ("ic09", 512), ("ic10", 1024)];
    assert_eq!(got.len(), want.len(), "{got:?}");
    for ((kind, w, h), (k, px)) in got.iter().zip(want) {
        assert_eq!((kind.as_str(), *w, *h), (k, px, px));
    }
}

#[test]
fn the_wrapper_names_its_icon_and_keeps_it_in_resources() {
    let p = info_plist(ui::identity::APP_NAME, "cartwave");
    assert!(p.contains(&format!("<key>CFBundleIconFile</key><string>{ICON_FILE}</string>")), "{p}");
    assert_eq!(ICON_FILE, "Cartwave.icns");
    assert_eq!(icon_path(Path::new("/w/target/release/Cartwave.app")), PathBuf::from("/w/target/release/Cartwave.app/Contents/Resources/Cartwave.icns"));
}
