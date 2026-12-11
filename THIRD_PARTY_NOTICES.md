# Third-party notices

Cartwave is MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`). This file lists third-party code that ships inside
Cartwave's release files, with its license.

## The Linux AppImage

Every AppImage (`packaging/linux/build-appimage.sh`) starts with the **AppImage type2 runtime**, the small program that
mounts or extracts the image and runs Cartwave from it. It is downloaded from the AppImage project's releases at build
time and is not part of this repository. Source and build instructions: https://github.com/AppImage/type2-runtime

The runtime is one statically linked program containing code from:

| Component | License | License text |
|---|---|---|
| AppImage type2 runtime | MIT | https://github.com/AppImage/type2-runtime/blob/main/LICENSE |
| libfuse (libfuse3) | LGPL-2.1 | https://github.com/libfuse/libfuse/blob/master/LGPL2.txt |
| squashfuse | BSD-2-Clause | https://github.com/vasi/squashfuse/blob/master/LICENSE |
| musl libc | MIT | https://git.musl-libc.org/cgit/musl/tree/COPYRIGHT |
| zstd (libzstd) | BSD-3-Clause (or GPL-2.0) | https://github.com/facebook/zstd/blob/dev/LICENSE |
| zlib | zlib | https://zlib.net/zlib_license.html |

The runtime prints the same list itself: run the AppImage with `--appimage-help`. libfuse is LGPL-2.1: its source, and
the runtime's source and build scripts that link it, are available from the links above, so you can rebuild the
runtime with a modified libfuse and repack the AppImage with `appimagetool --runtime-file`.

## The window toolkit and accessibility

Cartwave's window, drawing and input come from **vizia**, built from Cartwave's fork of it (vizia 0.4.0 plus focused
commits), pinned to one commit in `Cargo.toml`. vizia connects the window to the system's screen readers through
**AccessKit**. Both are compiled into every Cartwave program.

| Component | Version | Licence | Licence text and source |
|---|---|---|---|
| vizia (fork: vizia, vizia_core, vizia_winit, vizia_style, vizia_reactive, vizia_storage, vizia_input, vizia_window, vizia_id) | 0.4.0 + fork commits (`Cargo.toml` rev) | MIT | https://github.com/jeffreyfrederick/vizia/blob/main/LICENSE (upstream: https://github.com/vizia/vizia) |
| accesskit | 0.24 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit |
| accesskit_winit | 0.33 | Apache-2.0 | https://github.com/AccessKit/accesskit/tree/main/adapters/winit |
| accesskit_consumer | 0.38 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit/tree/main/accesskit_consumer |
| accesskit_unix (Linux) | 0.22 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit/tree/main/adapters/unix |
| accesskit_atspi_common (Linux) | 0.19 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit/tree/main/adapters/atspi-common |
| accesskit_windows (Windows) | 0.34 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit/tree/main/adapters/windows |
| accesskit_macos (macOS) | 0.26 | MIT OR Apache-2.0 | https://github.com/AccessKit/accesskit/tree/main/adapters/macos |

| Parts of accesskit_windows and accesskit_atspi_common, derived from Chromium | (in the crates above) | BSD-3-Clause | https://github.com/AccessKit/accesskit/blob/main/LICENSE.chromium |

AccessKit's licence texts are at the root of its repository (`LICENSE-MIT`, `LICENSE-APACHE`, `LICENSE.chromium`):
https://github.com/AccessKit/accesskit. The exact versions are in `Cargo.lock`.
