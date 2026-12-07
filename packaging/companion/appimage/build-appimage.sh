#!/usr/bin/env bash
# Build a Flydigi Space Station AppImage (x86_64) from the Rust release binary.
# Requires: curl; downloads appimagetool if missing.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
VERSION="$(cat "$ROOT/VERSION")"
BUILD="$ROOT/build/appimage"
APPDIR="$BUILD/FlydigiSpaceStation.AppDir"
ARCH="${ARCH:-x86_64}"

rm -rf "$BUILD"
mkdir -p "$APPDIR"

echo "==> Staging Space Station into AppDir"
python3 "$ROOT/packaging/stage.py" companion --force-build --out "$APPDIR"

mkdir -p "$APPDIR/usr/share/metainfo"
cat >"$APPDIR/flydigi-spacestation.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Flydigi Space Station
Exec=flydigi-spacestation
Icon=flydigi-spacestation
Categories=Utility;Settings;
Terminal=false
EOF
cp -f "$APPDIR/usr/share/icons/hicolor/scalable/apps/flydigi-spacestation.svg" \
  "$APPDIR/flydigi-spacestation.svg"

cat >"$APPDIR/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:${PATH:-}"
exec "$HERE/usr/bin/flydigi-spacestation" "$@"
EOF
chmod 755 "$APPDIR/AppRun"

TOOL="$BUILD/appimagetool"
if [[ ! -x "$TOOL" ]]; then
  echo "==> Fetching appimagetool"
  URL="https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${ARCH}.AppImage"
  curl -fsSL "$URL" -o "$TOOL"
  chmod +x "$TOOL"
fi

OUT="$ROOT/dist/Flydigi_Space_Station-${VERSION}-${ARCH}.AppImage"
mkdir -p "$ROOT/dist"
echo "==> Packing $OUT"
ARCH="$ARCH" "$TOOL" "$APPDIR" "$OUT"
echo "Built $OUT"
echo "Note: the driver (flydigi-vader4d) is a separate system package and is not bundled."
