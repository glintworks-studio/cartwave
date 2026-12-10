//! macOS, run unbundled (`cargo run`, the gates): the app runs itself again
//! from a minimal `Cartwave.app` next to the binary, so the Dock and Cmd-Tab
//! say "Cartwave" and not the file's name, "cartwave" (MC2), with Cartwave's
//! icon, not the generic app icon (MC3).
//!
//! The Dock and the Cmd-Tab switcher take an app's name from LaunchServices,
//! and for a plain binary that name is the file name: neither the Info.plist
//! embedded in the binary (MC1, `build.rs`) nor a later rename changes what
//! the Dock shows (measured, MC2). A bundle does. The wrapper holds only an
//! Info.plist, the icon and a symbolic link to the binary, so a rebuild needs no copy;
//! the app replaces itself with `exec` (the same process id, arguments,
//! environment and output), once (`CARTWAVE_IN_WRAPPER`). A real bundle, or a
//! folder that can't be written, runs as it is.

// The helpers run on macOS only; their tests run everywhere.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::path::{Path, PathBuf};

/// The app icon (`assets/icons/Cartwave.icns`, made by
/// `tools/assets/make_icns.py` from the locked icon board), in the binary on
/// macOS only.
#[cfg(any(target_os = "macos", test))]
pub const ICON: &[u8] = include_bytes!("../../../assets/icons/Cartwave.icns");

/// The icon's file name in the wrapper's `Contents/Resources`.
pub const ICON_FILE: &str = "Cartwave.icns";

/// Where the wrapper at `app` keeps its icon.
pub fn icon_path(app: &Path) -> PathBuf {
    app.join("Contents").join("Resources").join(ICON_FILE)
}

/// The wrapper's Info.plist: the name, the executable, the icon and a
/// high-resolution window. No `CFBundleIdentifier`: that identity (defaults
/// domain, privacy prompts) belongs to the real bundle only.
pub fn info_plist(name: &str, exe: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\"><dict>\
         <key>CFBundleName</key><string>{name}</string>\
         <key>CFBundleExecutable</key><string>{exe}</string>\
         <key>CFBundlePackageType</key><string>APPL</string>\
         <key>CFBundleIconFile</key><string>{ICON_FILE}</string>\
         <key>NSHighResolutionCapable</key><true/>\
         </dict></plist>\n"
    )
}

/// The wrapper's folder and the link to run, for the binary at `exe`; `None`
/// when the binary already runs from a bundle.
pub fn wrapper_for(exe: &Path, name: &str) -> Option<(PathBuf, PathBuf)> {
    if exe.to_string_lossy().contains(".app/Contents/MacOS/") {
        return None;
    }
    let file = exe.file_name()?;
    let app = exe.parent()?.join(format!("{name}.app"));
    let link = app.join("Contents").join("MacOS").join(file);
    Some((app, link))
}

/// Runs the app again from its wrapper; returns only when it doesn't (a real
/// bundle, the second run, or an error, printed in one line).
#[cfg(target_os = "macos")]
pub fn rerun_in_wrapper(name: &str) {
    use std::os::unix::process::CommandExt;
    /// Set for the run inside the wrapper, so it doesn't wrap again.
    const GUARD: &str = "CARTWAVE_IN_WRAPPER";
    if std::env::var_os(GUARD).is_some() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let Some((app, link)) = wrapper_for(&exe, name) else { return };
    let file = exe.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
    let made = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(link.parent().expect("MacOS folder"))?;
        let icon = icon_path(&app);
        std::fs::create_dir_all(icon.parent().expect("Resources folder"))?;
        let mut changed = false;
        let plist = app.join("Contents").join("Info.plist");
        let want = info_plist(name, &file);
        if std::fs::read_to_string(&plist).ok().as_deref() != Some(want.as_str()) {
            std::fs::write(&plist, want)?;
            changed = true;
        }
        if std::fs::read(&icon).ok().as_deref() != Some(ICON) {
            std::fs::write(&icon, ICON)?;
            changed = true;
        }
        if changed {
            // LaunchServices reads a bundle again when its date changes: a
            // wrapper made before the icon (MC2) shows it from now on. Not
            // fatal: the app runs either way.
            let _ = std::fs::File::open(&app).and_then(|f| f.set_modified(std::time::SystemTime::now()));
        }
        let ours = || std::fs::read_link(&link).ok().as_deref() == Some(exe.as_path());
        if !ours() {
            let _ = std::fs::remove_file(&link);
            // Another start may make the same link at the same time: theirs is as good.
            if let Err(e) = std::os::unix::fs::symlink(&exe, &link) {
                if !ours() {
                    return Err(e);
                }
            }
        }
        Ok(())
    })();
    if let Err(e) = made {
        eprintln!("app wrapper: {e}");
        return;
    }
    let e = std::process::Command::new(&link).args(std::env::args_os().skip(1)).env(GUARD, "1").exec();
    eprintln!("app wrapper: {e}");
}

/// Off macOS there is nothing to do.
#[cfg(not(target_os = "macos"))]
pub fn rerun_in_wrapper(_name: &str) {}
