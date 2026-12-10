//! EN2: the headless app has no audio engine. `headless::app()` used to run
//! `build_ui` whole, which starts the engine and opens the machine's default
//! output unless `CARTWAVE_AUDIO=0` is set; every test had to remember the
//! variable, and one that didn't opened the device (slow, the owner's output,
//! and the engine-drop race EN1 found on macOS). Now the headless app is
//! built without the engine, whatever the environment says.

use vizia::prelude::DataContext;

use crate::AppState;

const CHILD: &str = "CARTWAVE_TEST_HEADLESS_ENGINE_CHILD";

/// Runs `test` in a child test process without `CARTWAVE_AUDIO`, so nothing
/// set by this process (or the shell) keeps the engine off.
fn in_child(test: &str) {
    let dir = std::env::temp_dir().join(format!("cartwave-{}-{}", test.replace("::", "-"), std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", test, "--nocapture"])
        .env("CARTWAVE_DATA_DIR", &dir)
        .env_remove("CARTWAVE_AUDIO")
        .env_remove("CHIPDAW_AUDIO")
        .env(CHILD, "1")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

#[test]
fn the_headless_app_starts_no_audio_engine() {
    if std::env::var_os(CHILD).is_none() {
        return in_child("headless_engine_tests::the_headless_app_starts_no_audio_engine");
    }
    let cx = crate::headless::app();
    let started = cx.data::<AppState>().engine.is_some();
    assert!(!started, "the headless app started the audio engine (CARTWAVE_AUDIO unset)");
}
