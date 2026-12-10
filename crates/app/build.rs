//! Windows: embed a manifest dependency on Common Controls 6, which the
//! "Save / Don't Save / Cancel" task dialog (rfd's `common-controls-v6`
//! feature) needs. Same lines as `crates/ui/build.rs` (for its tests and
//! examples, which link rfd too).
//!
//! macOS: embed a minimal Info.plist (`CFBundleName` only) in the `cartwave`
//! binary's `__TEXT,__info_plist` section. Run unbundled (the gates, tests,
//! `cargo run`), macOS otherwise names the app after the file, so the app
//! menu next to the Apple logo read "cartwave" (MC1). A bundled build uses its
//! bundle's own Info.plist, which takes precedence.

/// The app's name as macOS shows it; a test checks it against `ui::identity::APP_NAME`.
const APP_NAME: &str = "Cartwave";

fn main() {
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target == "windows" && env == "msvc" {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    }
    // Written on every platform (the tests read it); linked in on macOS only.
    let plist_path = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR")).join("Info.plist");
    std::fs::write(&plist_path, plist()).expect("write Info.plist");
    if target == "macos" {
        println!("cargo:rustc-link-arg-bin=cartwave=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist_path.display());
    }
    println!("cargo:rustc-env=CARTWAVE_EMBEDDED_APP_NAME={APP_NAME}");
    println!("cargo:rerun-if-changed=build.rs");
}

fn plist() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict><key>CFBundleName</key><string>{APP_NAME}</string></dict></plist>\n"
    )
}
