# Flydigi Vader 4 Pro — Linux DInput + Space Station port

Native Linux support for the Flydigi Vader 4 Pro **without** Xbox/XInput spoofing, `xpad`, or Steam Input.

## Status

| Component | Status |
|-----------|--------|
| Diagnosis (dongle DInput) | Done — [docs/diagnosis.md](docs/diagnosis.md) |
| Protocol (IF2 cmds + config) | Live-verified — [docs/protocol.md](docs/protocol.md) |
| `flydigi-vader4d` (Rust daemon) | Primary — `crates/flydigi-daemon` |
| Space Station Linux GUI | Primary — Slint UI `crates/flydigi-ui` (`flydigi-spacestation`) |
| Firmware updater | Working — USB IF3 HID OTA ([docs/firmware.md](docs/firmware.md)); wired only |
| Bluetooth DInput (blue) | Input working — calibrated map ([docs/bluetooth.md](docs/bluetooth.md)) |
| Bluetooth XInput (white) | Xbox `045e:02e0` spoof — out of scope |
| Legacy Python tree | Still in-repo for reference; packaging ships Rust |

**Feature matrix:** [docs/re/feature-matrix.md](docs/re/feature-matrix.md). Full LED / rumble / onboard config = **dongle or USB**. BT DInput is input-only (same limit as official Space Station).

## Requirements

- Linux with `hidraw` + `uinput`
- Rust stable (edition 2021) for building from source
- Slint UI: fontconfig + X11/xkbcommon (+ Qt6 widgets style optional)
- Controller in **PC/DInput** mode (blue LED)
- Dongle or wired USB `04b4:2412` (for config/LED/rumble), and/or BT `d7d7:0041`

## Packages

| Package | Role |
|---------|------|
| `flydigi-vader4d` | Rust daemon, udev, user systemd unit |
| `flydigi-spacestation` | Slint UI (+ `vader-companion` symlink) |

See [packaging/README.md](packaging/README.md). GitHub Releases attach binaries, FHS stage tarballs, and `.deb`s.

## Quick start (from source)

```bash
# udev (once)
sudo cp udev/*.rules /etc/udev/rules.d/ && sudo udevadm control --reload

# Build
cargo build --release -p flydigi-daemon -p flydigi-ui

# Run
./target/release/flydigi-vader4d &
./target/release/flydigi-spacestation
```

Optional: install the user systemd unit from `packaging/systemd/flydigi-vader4d.service` (point `ExecStart` at your install path).

The daemon creates a uinput device named **Flydigi Vader 4 Pro** and listens on `$XDG_RUNTIME_DIR/flydigi-vader4d.sock` (USB keeps `04b4:2412`; BT publishes `d7d7:0041`).

## Architecture

```
USB IF2 hidraw  ─┐
                 ├──► flydigi-vader4d ──► uinput (games)
BT VADER4P evdev─┘         │
                           └── Unix socket ──► flydigi-spacestation / flydigi-ctl
```

USB IF2 is exclusive to the daemon. On BT the daemon grabs `Flydigi VADER4P` so `KEY_ENTER` (Z) does not type into the desktop.

## Docs

- [docs/diagnosis.md](docs/diagnosis.md) — why stock Linux DInput looks broken
- [docs/protocol.md](docs/protocol.md) — V1 report + IF2 command/config map
- [docs/bluetooth.md](docs/bluetooth.md) — BT pairing / capture checklist
- [docs/firmware.md](docs/firmware.md) — F4 HID OTA (IF3) + archived image
- [docs/windows-vm.md](docs/windows-vm.md) — Windows VM oracle + host usbmon capture

## Space Station extract

Installer is Inno Setup **7**. Extracted via Wine into `vendor/spacestation-4.2.2.3/app/` (gitignored). Stack: Electron 36 + NativeAOT `SpaceStationService.exe`.
