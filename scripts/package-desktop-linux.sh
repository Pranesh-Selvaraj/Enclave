#!/usr/bin/env bash
# Package the native Rust desktop for Linux: AppImage (the updater vehicle)
# and a .deb for manual installs.
#
# Usage: scripts/package-desktop-linux.sh
# Environment:
#   VERSION   package version (default: derived from apps/desktop/Cargo.toml)
#   OUT_DIR   output directory (default: dist/desktop-linux)
#
# Run from anywhere; requires a built release binary at
# apps/desktop/target/release/enclave-desktop (cargo build --release).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

VERSION="${VERSION:-$(grep -m1 '^version' apps/desktop/Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')}"
OUT_DIR="${OUT_DIR:-$REPO_ROOT/dist/desktop-linux}"
BIN="${BIN:-$REPO_ROOT/apps/desktop/target/release/enclave-desktop}"
APPIMAGETOOL_URL="${APPIMAGETOOL_URL:-https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage}"

if [[ ! -x "$BIN" ]]; then
  echo "package-desktop-linux: missing release binary at $BIN" >&2
  exit 1
fi

mkdir -p "$OUT_DIR"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

APPDIR="$WORK/Enclave.AppDir"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/icons/hicolor/256x256/apps" "$APPDIR/usr/share/applications"
install -m755 "$BIN" "$APPDIR/usr/bin/enclave-desktop"
install -m644 apps/desktop/assets/icons/128x128@2x.png "$APPDIR/enclave-desktop.png"
install -m644 apps/desktop/assets/icons/128x128@2x.png \
  "$APPDIR/usr/share/icons/hicolor/256x256/apps/enclave-desktop.png"

cat > "$APPDIR/enclave-desktop.desktop" <<'EOF'
[Desktop Entry]
Name=Enclave
Comment=Private, local-first knowledge base
Exec=enclave-desktop
Icon=enclave-desktop
Type=Application
Categories=Office;Utility;
Terminal=false
StartupWMClass=enclave-desktop
EOF
install -m644 "$APPDIR/enclave-desktop.desktop" \
  "$APPDIR/usr/share/applications/enclave-desktop.desktop"

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/enclave-desktop" "$@"
EOF
chmod +x "$APPDIR/AppRun"

TOOL="$WORK/appimagetool"
curl -fsSL -o "$TOOL" "$APPIMAGETOOL_URL"
chmod +x "$TOOL"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 "$TOOL" "$APPDIR" \
  "$OUT_DIR/Enclave-${VERSION}-linux-x86_64.AppImage"

DEB_ROOT="$WORK/deb"
mkdir -p "$DEB_ROOT/DEBIAN" "$DEB_ROOT/usr/bin" "$DEB_ROOT/usr/share/applications" \
  "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps"
install -m755 "$BIN" "$DEB_ROOT/usr/bin/enclave-desktop"
install -m644 "$APPDIR/enclave-desktop.desktop" \
  "$DEB_ROOT/usr/share/applications/enclave-desktop.desktop"
install -m644 apps/desktop/assets/icons/128x128@2x.png \
  "$DEB_ROOT/usr/share/icons/hicolor/256x256/apps/enclave-desktop.png"
cat > "$DEB_ROOT/DEBIAN/control" <<EOF
Package: enclave-desktop
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: amd64
Maintainer: Enclave contributors <noreply@example.invalid>
Installed-Size: $(du -sk "$DEB_ROOT/usr" | cut -f1)
Depends: libc6, libxkbcommon0, libwayland-client0, libx11-6, libxcursor1, libxrandr2, libxi6, libgl1
Description: Private, local-first knowledge base
 Native Enclave desktop: encrypted vault, block editor, whiteboard,
 databases and graph, built on the shared Rust core.
EOF
dpkg-deb --root-owner-group --build "$DEB_ROOT" \
  "$OUT_DIR/enclave-desktop_${VERSION}_amd64.deb"

echo "Built:"
ls -lh "$OUT_DIR"
