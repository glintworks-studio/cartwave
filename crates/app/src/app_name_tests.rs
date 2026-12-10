//! MC1: the name `build.rs` embeds for macOS (the app menu's title when the
//! binary runs unbundled) is the product's name.

#[test]
fn embedded_macos_name_is_the_app_name() {
    assert_eq!(env!("CARTWAVE_EMBEDDED_APP_NAME"), ui::identity::APP_NAME);
}

#[test]
fn embedded_plist_names_the_app_and_nothing_else() {
    let plist = include_str!(concat!(env!("OUT_DIR"), "/Info.plist"));
    assert!(plist.contains("<key>CFBundleName</key><string>Cartwave</string>"), "{plist}");
    // No identifier: it would give the plain binary a bundle identity
    // (defaults domain, privacy prompts) that only the real bundle should have.
    assert!(!plist.contains("CFBundleIdentifier"), "{plist}");
}
