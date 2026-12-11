#!/bin/bash
# Builds Cartwave's AppImage for x86_64 Linux: target/appimage/Cartwave-<version>-x86_64.AppImage.
#
#   packaging/linux/build-appimage.sh            builds the release binary, then the AppImage
#   packaging/linux/build-appimage.sh --no-build packages the binary already at target/release/cartwave
#
# Needs: a Rust toolchain (unless --no-build), rsvg-convert (librsvg) for the icon sizes, curl for the
# first run. appimagetool and the AppImage runtime come from the AppImage project's releases
# (https://github.com/AppImage/appimagetool, https://github.com/AppImage/type2-runtime) into
# target/appimage/tools/, once; their SHA-256 is printed, and APPIMAGETOOL_SHA256 / RUNTIME_SHA256
# make the build refuse any other file. APPIMAGETOOL and RUNTIME name local copies instead. The runtime ships
# inside every AppImage: its licences are in THIRD_PARTY_NOTICES.md.
#
# The image holds the cartwave binary, its desktop entry, AppStream metadata and icons. It uses the
# system's libraries, which every Linux desktop has: glibc, ALSA (PipeWire and PulseAudio reach it
# through their ALSA plugins), fontconfig, FreeType, OpenGL/EGL, X11 or Wayland. The binary needs the
# glibc it was built against or newer: the script prints that version; build on the oldest system
# you want to support.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
HERE="$ROOT/packaging/linux"
ID=com.jeffreyscottfrederick.cartwave
OUT="$ROOT/target/appimage"
TOOLS="$OUT/tools"
APPDIR="$OUT/Cartwave.AppDir"
BIN="$ROOT/target/release/cartwave"
ARCH=x86_64

build=1
for a in "$@"; do
    case "$a" in
        --no-build) build=0 ;;
        -h|--help) sed -n '2,18p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "build-appimage: unknown option $a" >&2; exit 2 ;;
    esac
done
[ "$(uname -m)" = "$ARCH" ] || { echo "build-appimage: builds for $ARCH only (this machine: $(uname -m))" >&2; exit 2; }
command -v rsvg-convert >/dev/null || { echo "build-appimage: needs rsvg-convert (librsvg)" >&2; exit 2; }

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/crates/app/Cargo.toml" | head -n1)
[ -n "$VERSION" ] || { echo "build-appimage: no version in crates/app/Cargo.toml" >&2; exit 2; }

if [ "$build" = 1 ]; then
    (cd "$ROOT" && cargo build --release -p app)
fi
[ -x "$BIN" ] || { echo "build-appimage: no binary at target/release/cartwave (build it, or drop --no-build)" >&2; exit 2; }

# fetch <url> <file> <expected sha256 or empty>: downloads once, checks the hash when one is given.
fetch() {
    local url=$1 file=$2 want=$3
    if [ ! -s "$file" ]; then
        mkdir -p "$(dirname "$file")"
        curl -fsSL -o "$file.part" "$url"
        mv "$file.part" "$file"
    fi
    local got
    got=$(sha256sum "$file" | cut -d' ' -f1)
    echo "  $(basename "$file") sha256 $got"
    if [ -n "$want" ] && [ "$got" != "$want" ]; then
        echo "build-appimage: $(basename "$file") is not the pinned file (want $want)" >&2
        exit 1
    fi
}
echo "Tools:"
TOOL=${APPIMAGETOOL:-$TOOLS/appimagetool-$ARCH.AppImage}
RT=${RUNTIME:-$TOOLS/runtime-$ARCH}
fetch "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage" "$TOOL" "${APPIMAGETOOL_SHA256:-}"
fetch "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-$ARCH" "$RT" "${RUNTIME_SHA256:-}"
chmod +x "$TOOL"

# The AppDir, from scratch each time.
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/metainfo" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps"
install -m 755 "$BIN" "$APPDIR/usr/bin/cartwave"
install -m 755 "$HERE/AppRun" "$APPDIR/AppRun"
install -m 644 "$HERE/$ID.desktop" "$APPDIR/usr/share/applications/$ID.desktop"
install -m 644 "$HERE/$ID.metainfo.xml" "$APPDIR/usr/share/metainfo/$ID.metainfo.xml"
ln -s "usr/share/applications/$ID.desktop" "$APPDIR/$ID.desktop"

# Icons: the full drawing from 48 px up, the simplified one at 32 px and below (VISION.md "App icon").
install -m 644 "$ROOT/assets/icons/cartwave.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/$ID.svg"
for px in 16 24 32 48 64 128 256 512; do
    src="$ROOT/assets/icons/cartwave.svg"
    [ "$px" -le 32 ] && src="$ROOT/assets/icons/cartwave-small.svg"
    dir="$APPDIR/usr/share/icons/hicolor/${px}x${px}/apps"
    mkdir -p "$dir"
    rsvg-convert -w "$px" -h "$px" -f png "$src" -o "$dir/$ID.png"
done
ln -s "usr/share/icons/hicolor/256x256/apps/$ID.png" "$APPDIR/$ID.png"
ln -s "$ID.png" "$APPDIR/.DirIcon"

FILE="$OUT/Cartwave-$VERSION-$ARCH.AppImage"
rm -f "$FILE"
# APPIMAGE_EXTRACT_AND_RUN: appimagetool runs without FUSE (many build machines and containers have none).
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$ARCH "$TOOL" --no-appstream --runtime-file "$RT" "$APPDIR" "$FILE" >"$OUT/appimagetool.out" 2>&1 \
    || { cat "$OUT/appimagetool.out" >&2; exit 1; }

echo "Built $FILE ($(du -h "$FILE" | cut -f1))"
if command -v objdump >/dev/null; then
    echo "Needs glibc $(objdump -T "$BIN" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -n1) or newer."
fi
