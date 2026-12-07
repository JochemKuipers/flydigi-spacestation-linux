#!/usr/bin/env bash
# Push packaging/aur/* to the AUR.
# Usage: packaging/aur/publish.sh [version]
# Env:
#   AUR_SSH_PRIVATE_KEY  optional private key (CI); otherwise default SSH agent
#   AUR_DRY_RUN=1        prepare commits locally, do not push
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
AUR_DIR="$ROOT/packaging/aur"
VER="${1:-$(tr -d '[:space:]' <"$ROOT/VERSION")}"
WORKDIR="${AUR_WORKDIR:-$(mktemp -d)}"
PACKAGES=(flydigi-vader4d flydigi-spacestation vader-companion)

cleanup() {
  [[ -n "${AUR_WORKDIR:-}" ]] || rm -rf "$WORKDIR"
}
trap cleanup EXIT

echo "AUR publish version=$VER workdir=$WORKDIR"

if [[ -n "${AUR_SSH_PRIVATE_KEY:-}" ]]; then
  mkdir -p "$HOME/.ssh"
  chmod 700 "$HOME/.ssh"
  KEYFILE="$HOME/.ssh/aur_deploy"
  printf '%s\n' "$AUR_SSH_PRIVATE_KEY" >"$KEYFILE"
  chmod 600 "$KEYFILE"
  ssh-keyscan -t ed25519,rsa aur.archlinux.org >>"$HOME/.ssh/known_hosts" 2>/dev/null
  export GIT_SSH_COMMAND="ssh -i $KEYFILE -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes"
fi

TARBALL_URL="https://github.com/JochemKuipers/flydigi-spacestation-linux/archive/refs/tags/v${VER}.tar.gz"
SUM=""
for _try in 1 2 3; do
  SUM="$(curl -fsSL --retry 3 --retry-delay 2 "$TARBALL_URL" | sha256sum | awk '{print $1}')" || SUM=""
  # reject empty-file hash (failed/truncated download)
  if [[ -n "$SUM" && "$SUM" != e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 ]]; then
    break
  fi
  SUM=""
  sleep 2
done
[[ -n "$SUM" ]] || {
  echo "failed to checksum $TARBALL_URL" >&2
  exit 1
}
echo "sha256=$SUM  $TARBALL_URL"

# Render PKGBUILD + .SRCINFO for $VER / $SUM into $dest.
render_pkg() {
  local pkg="$1" dest="$2"
  local srcdir="$AUR_DIR/$pkg"
  local oldver

  cp "$srcdir/PKGBUILD" "$dest/PKGBUILD"
  oldver="$(sed -nE 's/^pkgver=//p' "$dest/PKGBUILD" | head -1)"
  sed -i -E "s/^pkgver=.*/pkgver=${VER}/" "$dest/PKGBUILD"
  if grep -q '^source=' "$dest/PKGBUILD"; then
    perl -0pi -e "s/sha256sums=\\([^)]*\\)/sha256sums=('${SUM}')/s" "$dest/PKGBUILD"
  fi
  [[ -f "$srcdir/$pkg.install" ]] && cp "$srcdir/$pkg.install" "$dest/"

  if [[ -f "$srcdir/.SRCINFO" ]]; then
    cp "$srcdir/.SRCINFO" "$dest/.SRCINFO"
    # Bump every version token that matched the template pkgver.
    if [[ -n "$oldver" && "$oldver" != "$VER" ]]; then
      sed -i -E "s/${oldver}/${VER}/g" "$dest/.SRCINFO"
    fi
    sed -i -E "s/^(\tpkgver = ).*/\\1${VER}/" "$dest/.SRCINFO"
    if grep -q 'sha256sums' "$dest/.SRCINFO"; then
      sed -i -E "s/^(\tsha256sums = ).*/\\1${SUM}/" "$dest/.SRCINFO"
    fi
  elif command -v makepkg >/dev/null; then
    (cd "$dest" && makepkg --printsrcinfo >.SRCINFO)
  else
    echo "missing $srcdir/.SRCINFO and no makepkg" >&2
    exit 1
  fi
}

# Keep in-repo templates in sync with the version we just published.
sync_templates() {
  local pkg="$1" dest="$2"
  cp "$dest/PKGBUILD" "$AUR_DIR/$pkg/PKGBUILD"
  cp "$dest/.SRCINFO" "$AUR_DIR/$pkg/.SRCINFO"
  [[ -f "$dest/$pkg.install" ]] && cp "$dest/$pkg.install" "$AUR_DIR/$pkg/"
}

for pkg in "${PACKAGES[@]}"; do
  echo "==> $pkg"
  repo="$WORKDIR/$pkg"
  rm -rf "$repo"
  git clone --depth 1 "ssh://aur@aur.archlinux.org/${pkg}.git" "$repo"
  render_pkg "$pkg" "$repo"
  # Only rewrite local templates when publishing from a git work tree (not CI container mounts that are read-only intent).
  if [[ "${AUR_SYNC_TEMPLATES:-1}" == 1 && -w "$AUR_DIR/$pkg" ]]; then
    sync_templates "$pkg" "$repo"
  fi
  (
    cd "$repo"
    git config user.name "BanzaiBrotha"
    git config user.email "banzaibrotha@users.noreply.github.com"
    git add PKGBUILD .SRCINFO
    [[ -f "$pkg.install" ]] && git add "$pkg.install"
    if git diff --cached --quiet; then
      echo "no changes for $pkg"
      exit 0
    fi
    rel="$(sed -nE 's/^pkgrel=//p' PKGBUILD | head -1)"
    git commit -m "Update to ${VER}-${rel}"
    if [[ "${AUR_DRY_RUN:-0}" == 1 ]]; then
      echo "dry-run: skipping push for $pkg"
      git --no-pager show --stat
    else
      git push origin HEAD:master
      echo "pushed $pkg ${VER}-${rel}"
    fi
  )
done

echo "done"
