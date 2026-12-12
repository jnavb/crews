#!/bin/bash
# Wraps the release binaries from target/release in dist/Crews-<version>-linux-x86_64.AppImage.
# Run `cargo build --release --bin Crews --bin crews-login` first (rust-toolchain.toml picks the nightly).
# The AppImage uses the system's GTK 3 and WebKitGTK 4.1 (needed by the sign-in window).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
ARCH="${ARCH:-x86_64}"
APPDIR="$ROOT/dist/AppDir"
OUT="$ROOT/dist/Crews-$VERSION-linux-$ARCH.AppImage"

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/crews" "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/icons/hicolor/scalable/apps"

install -m755 "$ROOT/target/release/Crews" "$ROOT/target/release/crews-login" "$APPDIR/usr/bin/"
cp -R "$ROOT/resources" "$ROOT/images" "$APPDIR/usr/share/crews/"
rm -rf "$APPDIR/usr/share/crews/resources/macos"
install -m755 "$ROOT/packaging/linux/AppRun" "$APPDIR/AppRun"
cp "$ROOT/resources/crews.desktop" "$APPDIR/crews.desktop"
cp "$ROOT/resources/crews.desktop" "$APPDIR/usr/share/applications/"
cp "$ROOT/resources/crews.svg" "$APPDIR/crews.svg"
cp "$ROOT/resources/crews.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/"
# PNG sizes for desktops that don't render SVG icons, and .DirIcon, which must be a PNG
# (thumbnailers and AppImage managers use it)
if command -v rsvg-convert >/dev/null; then
  for size in 48 64 128 256 512; do
    dir="$APPDIR/usr/share/icons/hicolor/${size}x${size}/apps"
    mkdir -p "$dir"
    rsvg-convert -w "$size" -h "$size" "$ROOT/resources/crews.svg" -o "$dir/crews.png"
  done
  cp "$APPDIR/usr/share/icons/hicolor/256x256/apps/crews.png" "$APPDIR/.DirIcon"
else
  echo "rsvg-convert not found: the AppImage gets only the SVG icon" >&2
fi

# A fixed appimagetool release, checked against its published SHA-256
APPIMAGETOOL_VERSION=1.9.1
case "$ARCH" in
  x86_64) APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0 ;;
  aarch64) APPIMAGETOOL_SHA256=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158 ;;
  *) echo "No pinned appimagetool for $ARCH" >&2; exit 1 ;;
esac
APPIMAGETOOL="${APPIMAGETOOL:-$ROOT/dist/appimagetool-$APPIMAGETOOL_VERSION}"
if [[ ! -x "$APPIMAGETOOL" ]]; then
  curl -fsSL -o "$APPIMAGETOOL.download" \
    "https://github.com/AppImage/appimagetool/releases/download/$APPIMAGETOOL_VERSION/appimagetool-$ARCH.AppImage"
  echo "$APPIMAGETOOL_SHA256  $APPIMAGETOOL.download" | sha256sum -c -
  chmod +x "$APPIMAGETOOL.download"
  mv "$APPIMAGETOOL.download" "$APPIMAGETOOL"
fi

# Extract-and-run so it works without FUSE (CI runners, containers)
APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$ARCH" "$APPIMAGETOOL" --no-appstream "$APPDIR" "$OUT"
echo "Built $OUT"
