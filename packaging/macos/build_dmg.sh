#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(grep -m1 '^version' "$ROOT_DIR/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
HOST_ARCH="$(uname -m)"
UNIVERSAL=false

if [[ "${1:-}" == "--universal" ]]; then
  UNIVERSAL=true
fi

DIST_DIR="$ROOT_DIR/dist/macos"
DMG_STAGE="$DIST_DIR/dmg-stage"
APP_DIR="$DMG_STAGE/Hostmagic.app"
CLI_STAGE="$DIST_DIR/hostmagic-cli"

rm -rf "$DMG_STAGE" "$CLI_STAGE" "$DIST_DIR/Hostmagic.app"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources" "$CLI_STAGE"

if [[ "$UNIVERSAL" == "true" ]]; then
  ARCH_LABEL="universal"
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  cargo build --release --workspace --manifest-path "$ROOT_DIR/Cargo.toml" --target aarch64-apple-darwin
  cargo build --release --workspace --manifest-path "$ROOT_DIR/Cargo.toml" --target x86_64-apple-darwin

  for bin in hostmagic-app hostmagic hm; do
    lipo -create \
      "$ROOT_DIR/target/aarch64-apple-darwin/release/$bin" \
      "$ROOT_DIR/target/x86_64-apple-darwin/release/$bin" \
      -output "$APP_DIR/Contents/MacOS/$bin"
    chmod 755 "$APP_DIR/Contents/MacOS/$bin"
  done
else
  ARCH_LABEL="$HOST_ARCH"
  cargo build --release --workspace --manifest-path "$ROOT_DIR/Cargo.toml"
  for bin in hostmagic-app hostmagic hm; do
    cp "$ROOT_DIR/target/release/$bin" "$APP_DIR/Contents/MacOS/$bin"
    chmod 755 "$APP_DIR/Contents/MacOS/$bin"
  done
fi

cp "$ROOT_DIR/packaging/macos/Info.plist" "$APP_DIR/Contents/Info.plist"
if command -v /usr/libexec/PlistBuddy >/dev/null 2>&1; then
  /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP_DIR/Contents/Info.plist" || true
  /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP_DIR/Contents/Info.plist" || true
fi

cp "$APP_DIR/Contents/MacOS/hostmagic" "$CLI_STAGE/hostmagic"
cp "$APP_DIR/Contents/MacOS/hm" "$CLI_STAGE/hm"
cp "$ROOT_DIR/LICENSE" "$CLI_STAGE/LICENSE"
cp "$ROOT_DIR/README.md" "$CLI_STAGE/README.md"
tar -czf "$DIST_DIR/hostmagic-${VERSION}-macos-${ARCH_LABEL}-cli.tar.gz" -C "$CLI_STAGE" .
rm -rf "$CLI_STAGE"

if command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
  ICONSET="$DIST_DIR/Hostmagic.iconset"
  rm -rf "$ICONSET"
  mkdir -p "$ICONSET"
  for sz in 16 32 128 256; do
    sips -z "$sz" "$sz" "$ROOT_DIR/assets/icons/hostmagic.png" --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
    sz2=$((sz * 2))
    sips -z "$sz2" "$sz2" "$ROOT_DIR/assets/icons/hostmagic.png" --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
  done
  iconutil -c icns "$ICONSET" -o "$APP_DIR/Contents/Resources/Hostmagic.icns"
  rm -rf "$ICONSET"
fi

if command -v codesign >/dev/null 2>&1; then
  codesign --force --deep --sign - "$APP_DIR" || true
fi

cp -R "$APP_DIR" "$DIST_DIR/Hostmagic.app"
ln -s /Applications "$DMG_STAGE/Applications"

if command -v hdiutil >/dev/null 2>&1; then
  rm -f "$DIST_DIR/Hostmagic-${VERSION}-macos-${ARCH_LABEL}.dmg"
  hdiutil create -volname "Hostmagic" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DIST_DIR/Hostmagic-${VERSION}-macos-${ARCH_LABEL}.dmg"
fi

rm -rf "$DMG_STAGE"
echo "Built macOS bundle at $DIST_DIR/Hostmagic.app"
