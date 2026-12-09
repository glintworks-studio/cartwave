# menu_vizia

> Note (RT1, Run 20): most of the old scripts under `docs/*/tools` that this file names were removed; git history keeps them (`git log --diff-filter=D -- docs`).

> *Historical report, kept as written under the working title ChipDAW. Since the rename (2026-11-27, [RENAME.md](../../../../RENAME.md)) the app is Cartwave by Glintworks: projects save as `.cartwave`, the executable is `cartwave`, and environment variables are `CARTWAVE_*` (the `CHIPDAW_*` names still work).*

muda 0.22 native File/Edit menu bar on a vizia window (ChipDAW fork). Build: `CARGO_TARGET_DIR=../target ~/.cargo/bin/cargo build --release` in this folder; run `../target/release/menu_vizia.exe [--accel none|hook|hook-swallow]` from this folder (log: `menu_vizia.log`); drive it with `../../tools/uxdrive.ps1 -Title MenuProbe -Do "activate; keys ctrl+s; keys alt+f; wait 1500; keys esc esc"`.
