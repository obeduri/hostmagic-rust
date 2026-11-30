#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"
VERSION="$(grep -m1 '^version' "$ROOT_DIR/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
DEB_ARCH="$(dpkg --print-architecture 2>/dev/null || echo amd64)"
TAR_ARCH="$(uname -m)"
DIST_DIR="$ROOT_DIR/dist/linux"
DEB_ROOT="$DIST_DIR/deb-pkg"
TAR_STAGE="$DIST_DIR/tar-stage"

cargo build --release --workspace --manifest-path "$ROOT_DIR/Cargo.toml"

rm -rf "$DEB_ROOT" "$TAR_STAGE"
mkdir -p \
  "$DEB_ROOT/DEBIAN" \
  "$DEB_ROOT/usr/bin" \
  "$DEB_ROOT/usr/share/applications" \
  "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps" \
  "$TAR_STAGE"

cp "$ROOT_DIR/target/release/hostmagic-app" "$DEB_ROOT/usr/bin/hostmagic-app"
cp "$ROOT_DIR/target/release/hostmagic" "$DEB_ROOT/usr/bin/hostmagic"
cp "$ROOT_DIR/target/release/hm" "$DEB_ROOT/usr/bin/hm"
cp "$ROOT_DIR/packaging/linux/hostmagic.desktop" "$DEB_ROOT/usr/share/applications/hostmagic.desktop"
cp "$ROOT_DIR/assets/icons/hostmagic.png" "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps/hostmagic.png"

cp "$ROOT_DIR/packaging/linux/deb/postinst" "$DEB_ROOT/DEBIAN/postinst"
chmod 755 "$DEB_ROOT/DEBIAN/postinst" "$DEB_ROOT/usr/bin/hostmagic-app" "$DEB_ROOT/usr/bin/hostmagic" "$DEB_ROOT/usr/bin/hm"

INSTALLED_SIZE="$(du -sk "$DEB_ROOT" | awk '{print $1}')"

cat > "$DEB_ROOT/DEBIAN/control" << EOF
Package: hostmagic
Version: ${VERSION}
Section: devel
Priority: optional
Architecture: ${DEB_ARCH}
Installed-Size: ${INSTALLED_SIZE}
Maintainer: Obed David Perez Uri <enobe220@gmail.com>
Homepage: https://github.com/obeduri/hostmagic-rust
Depends: libc6, libgl1, libxkbcommon0, libdbus-1-3, libssl3t64 | libssl3
Recommends: libcap2-bin
Description: Native Rust desktop, tray, and CLI tool for local .test domains and OAuth 2.0
 Hostmagic automates local full-stack development with .test domains,
 zero-conflict ephemeral ports, HTTP/WebSocket HMR reverse proxying,
 and Universal OAuth 2.0 callback bridging.
EOF

if command -v dpkg-deb >/dev/null 2>&1; then
  dpkg-deb --build "$DEB_ROOT" "$DIST_DIR/hostmagic_${VERSION}_${DEB_ARCH}.deb"
  echo "Built $DIST_DIR/hostmagic_${VERSION}_${DEB_ARCH}.deb"
fi

cp "$ROOT_DIR/target/release/hostmagic-app" "$TAR_STAGE/hostmagic-app"
cp "$ROOT_DIR/target/release/hostmagic" "$TAR_STAGE/hostmagic"
cp "$ROOT_DIR/target/release/hm" "$TAR_STAGE/hm"
cp "$ROOT_DIR/packaging/linux/hostmagic.desktop" "$TAR_STAGE/hostmagic.desktop"
cp "$ROOT_DIR/assets/icons/hostmagic.png" "$TAR_STAGE/hostmagic.png"
cp "$ROOT_DIR/LICENSE" "$TAR_STAGE/LICENSE"
cp "$ROOT_DIR/README.md" "$TAR_STAGE/README.md"
tar -czf "$DIST_DIR/hostmagic-${VERSION}-linux-${TAR_ARCH}.tar.gz" -C "$TAR_STAGE" .
rm -rf "$TAR_STAGE" "$DEB_ROOT"
