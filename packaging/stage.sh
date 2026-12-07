#!/usr/bin/env bash
# Stage FHS trees for flydigi-vader4d and flydigi-spacestation.
# Usage: packaging/stage.sh [driver|companion|all] [--force-build] [--out DIR]
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BUILD="$ROOT/build"
RELEASE="$ROOT/target/release"

WHAT="all"
OUT=""
FORCE=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    driver|companion|all) WHAT="$1" ;;
    --force-build) FORCE=1 ;;
    --out)
      OUT="${2:?}"
      shift
      ;;
    --layout|--bundle-flydigi)
      # Ignored compatibility flags from the old Python stager.
      [[ "$1" == --layout ]] && shift
      ;;
    -h|--help)
      sed -n '2,3p' "$0"
      exit 0
      ;;
    *)
      echo "unknown arg: $1" >&2
      exit 2
      ;;
  esac
  shift
done

cargo_build() {
  local force="$1"
  if [[ "$force" -eq 0 && -x "$RELEASE/flydigi-vader4d" && -x "$RELEASE/flydigi-spacestation" ]]; then
    echo "using existing release binaries in $RELEASE"
    return
  fi
  echo "cargo build --release -p flydigi-daemon -p flydigi-ui --locked"
  (cd "$ROOT" && cargo build --release -p flydigi-daemon -p flydigi-ui --locked)
}

install_bin() {
  local src="$1" dest="$2"
  [[ -f "$src" ]] || {
    echo "missing binary: $src (run cargo build --release first)" >&2
    exit 1
  }
  install -Dm755 "$src" "$dest"
}

stage_driver() {
  local dest="$1"
  rm -rf "$dest"
  install_bin "$RELEASE/flydigi-vader4d" "$dest/usr/bin/flydigi-vader4d"
  install -Dm644 "$ROOT/packaging/systemd/flydigi-vader4d.service" \
    "$dest/usr/lib/systemd/user/flydigi-vader4d.service"
  install -Dm644 "$ROOT/udev/69-flydigi-vader4-hide-raw.rules" \
    "$dest/usr/lib/udev/rules.d/69-flydigi-vader4-hide-raw.rules"
  install -Dm644 "$ROOT/udev/99-flydigi-vader4.rules" \
    "$dest/usr/lib/udev/rules.d/99-flydigi-vader4.rules"
  install -Dm644 "$ROOT/README.md" "$dest/usr/share/doc/flydigi-vader4d/README.md"
  echo "staged driver → $dest"
}

stage_companion() {
  local dest="$1"
  rm -rf "$dest"
  install_bin "$RELEASE/flydigi-spacestation" "$dest/usr/bin/flydigi-spacestation"
  ln -sfn flydigi-spacestation "$dest/usr/bin/vader-companion"
  install -Dm644 "$ROOT/packaging/desktop/flydigi-spacestation.desktop" \
    "$dest/usr/share/applications/flydigi-spacestation.desktop"
  install -Dm644 "$ROOT/crates/flydigi-ui/assets/vader4pro_app_icon.svg" \
    "$dest/usr/share/icons/hicolor/scalable/apps/flydigi-spacestation.svg"
  local fw_src="$ROOT/archive/firmware/f4/6.9.3.3/F4_Telink87_Gamepad_6933_1025.bin"
  if [[ -f "$fw_src" ]]; then
    install -Dm644 "$fw_src" \
      "$dest/usr/share/flydigi-spacestation/firmware/$(basename "$fw_src")"
  fi
  install -Dm644 "$ROOT/README.md" "$dest/usr/share/doc/flydigi-spacestation/README.md"
  echo "staged companion → $dest"
}

case "$WHAT" in
  all)
    cargo_build "$FORCE"
    stage_driver "${OUT:-$BUILD/stage-driver}"
    # --out only applies to a single target; all uses default companion path.
    stage_companion "$BUILD/stage-companion"
    ;;
  driver)
    cargo_build "$FORCE"
    stage_driver "${OUT:-$BUILD/stage-driver}"
    ;;
  companion)
    cargo_build "$FORCE"
    stage_companion "${OUT:-$BUILD/stage-companion}"
    ;;
esac
