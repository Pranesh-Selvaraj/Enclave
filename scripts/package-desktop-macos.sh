#!/usr/bin/env bash
# Package the native Rust desktop for macOS: an Enclave.app bundle and a .dmg.
#
# Usage: scripts/package-desktop-macos.sh
# Environment:
#   VERSION        package version (default: apps/desktop/Cargo.toml)
#   OUT_DIR        output directory (default: dist/desktop-macos)
#   ARCH           artifact arch label (default: uname -m)
#   APPLE_SIGNING_IDENTITY  optional Developer ID Application identity
#   APPLE_ID / APPLE_TEAM_ID / APPLE_APP_PASSWORD  optional notarisation
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

VERSION="${VERSION:-$(grep -m1 '^version' apps/desktop/Cargo.toml | sed -E 's/.*"([^"]+)".*/\1/')}"
OUT_DIR="${OUT_DIR:-$REPO_ROOT/dist/desktop-macos}"
BIN="${BIN:-$REPO_ROOT/apps/desktop/target/release/enclave-desktop}"
ARCH="${ARCH:-$(uname -m)}"

if [[ ! -x "$BIN" ]]; then
  echo "package-desktop-macos: missing release binary at $BIN" >&2
  exit 1
fi

mkdir -p "$OUT_DIR"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

APP="$WORK/Enclave.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m755 "$BIN" "$APP/Contents/MacOS/enclave-desktop"
install -m644 apps/desktop/assets/icons/icon.icns "$APP/Contents/Resources/icon.icns"

cat > "$APP/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Enclave</string>
  <key>CFBundleDisplayName</key><string>Enclave</string>
  <key>CFBundleIdentifier</key><string>com.enclave.app</string>
  <key>CFBundleVersion</key><string>__VERSION__</string>
  <key>CFBundleShortVersionString</key><string>__VERSION__</string>
  <key>CFBundleExecutable</key><string>enclave-desktop</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
sed -i '' "s/__VERSION__/${VERSION}/g" "$APP/Contents/Info.plist"

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  codesign --force --deep --options runtime --sign "$APPLE_SIGNING_IDENTITY" "$APP"
  echo "Signed Enclave.app with $APPLE_SIGNING_IDENTITY"
else
  # Ad-hoc signing keeps the bundle launchable on Apple Silicon without a
  # Developer ID; notarisation stays skipped until secrets are configured.
  codesign --force --deep --sign - "$APP"
  echo "Ad-hoc signed Enclave.app (no APPLE_SIGNING_IDENTITY configured)"
fi

DMG_STAGE="$WORK/dmg"
mkdir -p "$DMG_STAGE"
cp -R "$APP" "$DMG_STAGE/Enclave.app"
ln -s /Applications "$DMG_STAGE/Applications"
DMG="$OUT_DIR/Enclave-${VERSION}-macos-${ARCH}.dmg"
hdiutil create -volname "Enclave" -srcfolder "$DMG_STAGE" -ov -format UDZO "$DMG"

if [[ -n "${APPLE_SIGNING_IDENTITY:-}" && -n "${APPLE_ID:-}" && -n "${APPLE_TEAM_ID:-}" && -n "${APPLE_APP_PASSWORD:-}" ]]; then
  xcrun notarytool submit "$DMG" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" \
    --password "$APPLE_APP_PASSWORD" --wait
  xcrun stapler staple "$DMG"
  echo "Notarised $DMG"
else
  echo "Skipping notarisation (APPLE_SIGNING_IDENTITY / APPLE_ID / APPLE_TEAM_ID / APPLE_APP_PASSWORD not all set)"
fi

echo "Built:"
ls -lh "$OUT_DIR"
