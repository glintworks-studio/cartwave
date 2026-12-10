//! MC2: the minimal wrapper an unbundled macOS run starts itself from, so the
//! Dock and Cmd-Tab say "Cartwave".

use crate::dev_bundle::{info_plist, wrapper_for};
use std::path::{Path, PathBuf};

#[test]
fn a_plain_binary_gets_a_wrapper_next_to_it() {
    let (app, link) = wrapper_for(Path::new("/w/target/release/cartwave"), "Cartwave").expect("a wrapper");
    assert_eq!(app, PathBuf::from("/w/target/release/Cartwave.app"));
    assert_eq!(link, PathBuf::from("/w/target/release/Cartwave.app/Contents/MacOS/cartwave"));
}

#[test]
fn a_bundled_binary_runs_as_it_is() {
    assert_eq!(wrapper_for(Path::new("/Applications/Cartwave.app/Contents/MacOS/cartwave"), "Cartwave"), None);
    assert_eq!(wrapper_for(Path::new("/w/target/release/Cartwave.app/Contents/MacOS/cartwave"), "Cartwave"), None);
}

#[test]
fn the_wrapper_names_the_app_and_has_no_identity() {
    let p = info_plist(ui::identity::APP_NAME, "cartwave");
    assert!(p.contains("<key>CFBundleName</key><string>Cartwave</string>"), "{p}");
    assert!(p.contains("<key>CFBundleExecutable</key><string>cartwave</string>"), "{p}");
    assert!(p.contains("<key>NSHighResolutionCapable</key><true/>"), "{p}");
    assert!(!p.contains("CFBundleIdentifier"), "{p}");
}
