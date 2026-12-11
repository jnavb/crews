#!/bin/bash
# Builds the release binary and wraps it in target/release/Crews.app (ad-hoc signed).
#   --universal  build for Apple silicon and Intel and combine them (what releases ship)
#   --install    also copy the bundle to ~/Applications
# The nightly comes from rust-toolchain.toml.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP="$ROOT/target/release/Crews.app"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1)"
UNIVERSAL=0
INSTALL=0
for arg in "$@"; do
  case "$arg" in
    --universal) UNIVERSAL=1 ;;
    --install) INSTALL=1 ;;
    *) echo "usage: $0 [--universal] [--install]" >&2; exit 2 ;;
  esac
done

cd "$ROOT"
BINS=(Crews crews-login)
if [[ $UNIVERSAL == 1 ]]; then
  TARGETS=(aarch64-apple-darwin x86_64-apple-darwin)
  rustup target add "${TARGETS[@]}"
  for target in "${TARGETS[@]}"; do
    cargo build --release --locked --target "$target" --bin Crews --bin crews-login
  done
else
  cargo build --release --bin Crews --bin crews-login
fi

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
# The login page opens its sign-in window by running crews-login from next to the app binary
for bin in "${BINS[@]}"; do
  if [[ $UNIVERSAL == 1 ]]; then
    slices=()
    for target in "${TARGETS[@]}"; do slices+=("target/$target/release/$bin"); done
    lipo -create "${slices[@]}" -output "$APP/Contents/MacOS/$bin"
  else
    cp "target/release/$bin" "$APP/Contents/MacOS/"
  fi
done
cp "$ROOT/resources/macos/AppIcon.icns" "$APP/Contents/Resources/"
cp -R "$ROOT/resources" "$ROOT/images" "$APP/Contents/Resources/"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Crews</string>
  <key>CFBundleDisplayName</key><string>Crews</string>
  <key>CFBundleIdentifier</key><string>local.crews.app</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleExecutable</key><string>Crews</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

codesign --force --sign - "$APP/Contents/MacOS/crews-login"
codesign --force --sign - "$APP"
echo "Built $APP ($(lipo -archs "$APP/Contents/MacOS/Crews"))"

if [[ $INSTALL == 1 ]]; then
  mkdir -p "$HOME/Applications"
  rm -rf "$HOME/Applications/Crews.app"
  cp -R "$APP" "$HOME/Applications/"
  echo "Installed $HOME/Applications/Crews.app"
fi
