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
