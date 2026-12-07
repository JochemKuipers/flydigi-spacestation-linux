# Packaging

Packages ship the **Rust** stack. Staging is a shell script (`stage.sh`); CI builds
and packages via GitHub Actions (`.github/workflows/ci.yml`, `release.yml`).

| Package | What | Formats |
|---------|------|---------|
| **flydigi-vader4d** | Daemon binary, udev rules, user systemd unit | AUR, `.deb`, `.rpm` |
| **flydigi-spacestation** | Slint UI + desktop entry + bundled F4 firmware | AUR, `.deb`, `.rpm`, **AppImage** |

`vader-companion` is a transitional AUR stub that depends on `flydigi-spacestation`.
The staged tree also installs a `vader-companion` → `flydigi-spacestation` symlink.

Version is read from [`../VERSION`](../VERSION).

## CI / release

- **CI** (push/PR): `cargo test` / clippy + stage + simple `.deb` smoke
- **Release** (tag `v*`): build → package → GitHub Release → AUR (`packaging/aur/publish.sh`)

```
build  →  package (stage.sh + .deb + FHS tarballs)  →  publish  →  aur
```

AUR auto-publish needs repo secret `AUR_SSH_PRIVATE_KEY` = the existing **AUR Key** from 1Password (already registered on the AUR account). Set repo variable `AUR_PUBLISH=false` to disable.
## Quick local stage

```bash
./packaging/stage.sh all --force-build
# → build/stage-driver   build/stage-companion
```

## AUR

```bash
yay -S flydigi-vader4d flydigi-spacestation
systemctl --user enable --now flydigi-vader4d.service
flydigi-spacestation
```

Manual push (same path CI uses):

```bash
./packaging/aur/publish.sh          # reads VERSION
./packaging/aur/publish.sh 0.2.0    # or explicit
AUR_DRY_RUN=1 ./packaging/aur/publish.sh   # prepare only
```
## Debian / Ubuntu

```bash
./packaging/build-deb.sh          # debhelper path
./packaging/build-deb-simple.sh   # fast local .deb from stage.sh
```

## Fedora / RHEL

```bash
./packaging/build-rpm.sh
```

## AppImage (UI only)

```bash
./packaging/companion/appimage/build-appimage.sh
```

Driver is not bundled in the AppImage — install `flydigi-vader4d` separately.

## Layout after install

```
/usr/bin/flydigi-vader4d
/usr/bin/flydigi-spacestation
/usr/bin/vader-companion          # symlink → flydigi-spacestation
/usr/lib/systemd/user/flydigi-vader4d.service
/usr/lib/udev/rules.d/69-flydigi-vader4-hide-raw.rules
/usr/lib/udev/rules.d/99-flydigi-vader4.rules
/usr/share/applications/flydigi-spacestation.desktop
/usr/share/flydigi-spacestation/firmware/*.bin
```
