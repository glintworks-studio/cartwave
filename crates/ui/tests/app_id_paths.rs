//! Renaming the app id (2026-12-07: `studio.glintworks.cartwave` became
//! `com.jeffreyscottfrederick.cartwave`) moves no user files: settings,
//! presets, the recovery file and the session marker live in the data folder,
//! which is named "Cartwave" (`cartwave` on Linux), never after the id.
//!
//! One test in this file: it sets the process's environment (temp folders
//! only, never the real user folders), so nothing else may run beside it.

use std::path::PathBuf;

#[test]
fn the_data_folder_does_not_follow_the_app_id() {
    let root = std::env::temp_dir().join(format!("cartwave-app-id-paths-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    for k in ["CARTWAVE_DATA_DIR", "CHIPDAW_DATA_DIR", "XDG_DATA_HOME"] {
        std::env::remove_var(k);
    }
    std::env::set_var("HOME", &root);
    std::env::set_var("APPDATA", &root);

    let dir = ui::file::data_dir().expect("a data folder");
    let expected: PathBuf = if cfg!(target_os = "windows") {
        root.join("Cartwave")
    } else if cfg!(target_os = "macos") {
        root.join("Library/Application Support/Cartwave")
    } else {
        root.join(".local/share/cartwave")
    };
    assert_eq!(dir, expected);
    let text = dir.to_string_lossy().to_lowercase();
    for old in ["studio.glintworks.cartwave", "glintworks"] {
        assert!(!text.contains(old), "{}", dir.display());
    }
    assert!(!text.contains(ui::identity::APP_ID), "{}", dir.display());

    // The move from the folder before the rename still targets the same folder.
    let legacy = ui::file::legacy_data_dir().expect("the old folder");
    assert_eq!(legacy.parent(), dir.parent());

    let _ = std::fs::remove_dir_all(&root);
}
