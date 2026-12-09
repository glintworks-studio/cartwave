# settings_window

> Note (RT1, Run 20): most of the old scripts under `docs/*/tools` that this file names were removed; git history keeps them (`git log --diff-filter=D -- docs`).

Second vizia window (Settings) opened from a button, sharing the main window model; logs frames per window per second. Build: `CARGO_TARGET_DIR=../target ~/.cargo/bin/cargo build --release` here; run `../target/release/settings_window.exe` from this folder (log: `settings_window.log`); drive with `../../tools/uxdrive.ps1 -Title SettingsProbe -Do "click 60 25"`.
