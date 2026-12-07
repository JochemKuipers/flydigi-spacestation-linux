# Packaging

Packages ship the **Rust** stack:

| Package | What | Formats |
|---------|------|---------|
| **flydigi-vader4d** | Daemon binary, udev rules, user systemd unit | AUR, `.deb`, `.rpm` |
| **flydigi-spacestation** | Slint UI + desktop entry + bundled F4 firmware | AUR, `.deb`, `.rpm`, **AppImage** |

`vader-companion` is a transitional AUR stub that depends on `flydigi-spacestation`. The staged tree also installs a `vader-companion` → `flydigi-spacestation` symlink.

Version is read from [`../VERSION`](../VERSION). Staging runs `cargo build --release`.

## Quick local stage (no package manager)

```bash
python3 packaging/stage.py all --force-build
# → build/stage-driver   build/stage-companion
```

Inspect the FHS trees under `build/stage-*`, then install with `sudo cp -a` if you want a manual smoke test.

## AUR

Recipes live in `aur/flydigi-vader4d/` and `aur/flydigi-spacestation/`.

Until checksums are pinned after a public tarball:

```bash
cd packaging/aur/flydigi-vader4d
# Point source at the repo root for a local makepkg:
#   source=("flydigi-vader4d-$pkgver::git+file://$PWD/../../..")
makepkg -si
cd ../flydigi-spacestation && makepkg -si
```

Companion depends on `flydigi-vader4d`. After install:

```bash
systemctl --user enable --now flydigi-vader4d.service
flydigi-spacestation
```

## Debian / Ubuntu (`.deb`)

```bash
# needs: debhelper, dpkg-dev, cargo, rustc, Slint/Qt build deps…
./packaging/build-deb.sh
# or faster local: ./packaging/build-deb-simple.sh
# → dist/flydigi-vader4d_*.deb  dist/flydigi-spacestation_*.deb
```

## Fedora / RHEL (`.rpm`)

```bash
# needs: rpm-build, cargo, rust, …
./packaging/build-rpm.sh
# → dist/*.rpm
```

## AppImage (UI only)

```bash
./packaging/companion/appimage/build-appimage.sh
# → dist/Flydigi_Space_Station-<ver>-x86_64.AppImage
```

The AppImage does **not** include the driver — install `flydigi-vader4d` so the UI can talk to the pad.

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
