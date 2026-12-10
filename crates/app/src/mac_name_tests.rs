//! MC1: the app menu's title on macOS when the binary runs unbundled.

use super::*;

#[test]
fn renames_only_an_unbundled_process() {
    // Unbundled (the gates, the tests, `cargo run`): no bundle identifier.
    assert!(needs_name(None, "cartwave"));
    // Already right: nothing to do.
    assert!(!needs_name(None, "Cartwave"));
    // Bundled: the bundle's Info.plist names the app; never touched.
    assert!(!needs_name(Some("com.jeffreyscottfrederick.cartwave"), "cartwave"));
}

/// The real call on the Mac: the test binary is unbundled, so afterwards the
/// process is named "Cartwave" (the name AppKit gives the app menu).
#[cfg(target_os = "macos")]
#[test]
fn unbundled_process_is_named_cartwave() {
    name_unbundled_app();
    assert_eq!(objc::process_name().as_deref(), Some(ui::identity::APP_NAME));
}
