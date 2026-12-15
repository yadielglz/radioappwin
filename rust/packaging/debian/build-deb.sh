#!/usr/bin/env bash
set -euo pipefail

VERSION="26.1214.2100"
ARCH="amd64"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
RUST_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
BIN="$RUST_ROOT/target/release/radioapp-studio"

if [[ ! -f "$BIN" ]]; then
  echo "Release binary not found at $BIN — build with: cargo build --release --workspace" >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p "$STAGE/DEBIAN"
mkdir -p "$STAGE/usr/bin"
mkdir -p "$STAGE/usr/share/applications"
mkdir -p "$STAGE/usr/share/icons/hicolor/256x256/apps"

install -m 755 "$BIN" "$STAGE/usr/bin/radioapp-studio"
install -m 644 "$SCRIPT_DIR/radioapp-studio.desktop" "$STAGE/usr/share/applications/radioapp-studio.desktop"
install -m 644 "$SCRIPT_DIR/radioapp-studio.png" "$STAGE/usr/share/icons/hicolor/256x256/apps/radioapp-studio.png"

INSTALLED_KB="$(du -sk "$STAGE/usr" | awk '{print $1}')"

cat > "$STAGE/DEBIAN/control" <<EOF
Package: radioapp-studio
Version: ${VERSION}
Section: sound
Priority: optional
Architecture: ${ARCH}
Installed-Size: ${INSTALLED_KB}
Depends: libc6, libasound2t64 | libasound2, libgtk-3-0t64 | libgtk-3-0, libgl1
Maintainer: Glz Technical Services <support@glztech.local>
Description: RadioApp Studio — Native Rust Broadcast Automation Workstation
 Professional radio station automation with FM RadioGapless transitions,
 24-hour Visual Rotation Manager, Sweeper & Station ID threshold enforcement,
 EBU R128 loudness normalization, 5ms lookahead brickwall limiter, and live
 Icecast2 / SHOUTcast MP3 streaming.
EOF

OUT_DEB="${1:-$RUST_ROOT/../radioapp-studio_${VERSION}_${ARCH}.deb}"
dpkg-deb --build --root-owner-group "$STAGE" "$OUT_DEB"
echo "Built Debian package: $OUT_DEB"
