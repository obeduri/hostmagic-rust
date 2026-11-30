#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(grep -m1 '^version' "$ROOT_DIR/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
ARCH="$(uname -m)"
DIST_DIR="$ROOT_DIR/dist/macos"
APP_DIR="$DIST_DIR/Hostmagic.app"
CLI_STAGE="$DIST_DIR/hostmagic-cli"

cargo build --release --workspace --manifest-path "$ROOT_DIR/Cargo.toml"

rm -rf "$APP_DIR" "$CLI_STAGE"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources" "$CLI_STAGE"

cp "$ROOT_DIR/packaging/macos/Info.plist" "$APP_DIR/Contents/Info.plist"
if command -v /usr/libexec/PlistBuddy >/dev/null 2>&1; then
  /usr/libexec/PlistBuddy -c "Set :CFBundleShortVersionString $VERSION" "$APP_DIR/Contents/Info.plist" || true
  /usr/libexec/PlistBuddy -c "Set :CFBundleVersion $VERSION" "$APP_DIR/Contents/Info.plist" || true
fi

cp "$ROOT_DIR/target/release/hostmagic-app" "$APP_DIR/Contents/MacOS/hostmagic-app"
cp "$ROOT_DIR/target/release/hostmagic" "$APP_DIR/Contents/MacOS/hostmagic"
cp "$ROOT_DIR/target/release/hm" "$APP_DIR/Contents/MacOS/hm"

cp "$ROOT_DIR/target/release/hostmagic" "$CLI_STAGE/hostmagic"
cp "$ROOT_DIR/target/release/hm" "$CLI_STAGE/hm"
cp "$ROOT_DIR/LICENSE" "$CLI_STAGE/LICENSE"
cp "$ROOT_DIR/README.md" "$CLI_STAGE/README.md"
tar -czf "$DIST_DIR/hostmagic-${VERSION}-macos-${ARCH}-cli.tar.gz" -C "$CLI_STAGE" .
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

if command -v hdiutil >/dev/null 2>&1; then
  rm -f "$DIST_DIR/Hostmagic-${VERSION}-macos-${ARCH}.dmg"
  hdiutil create -volname "Hostmagic" -srcfolder "$APP_DIR" -ov -format UDZO "$DIST_DIR/Hostmagic-${VERSION}-macos-${ARCH}.dmg"
fi

echo "Built macOS bundle at $APP_DIR"
