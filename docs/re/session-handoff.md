# Session handoff (2026-12-07)

Continue on branch **`rust-rewrite`** (tagged **`v0.2.0`** Rust rewrite):  
https://github.com/JochemKuipers/flydigi-spacestation-linux/tree/rust-rewrite  
Primary binaries: `flydigi-vader4d` + `flydigi-spacestation`. Distro packaging still stages Python — use GH Release binaries or `cargo build --release`.

## Rumble

- **DInput IF2 haptic** is `05 0F lo hi` padded to **32 B** (full HID OUT), refreshed ~15 ms. Matches working Python (`60b6c88`). Config cmds stay **12 B**.
- Rust + Python packets are identical; both felt dead until Windows Space Station was used.
- **Root cause of “no buzz”:** pad left in a **stale state** after Linux DInput↔XInput hops / incomplete mode flips — not a Rust codec bug.
- After opening Flydigi Space Station on Windows (bare metal), **rumble works again**. Prefer not to mode-switch just for rumble on Linux; keep DInput `05 0F` / 32 B.
- Post-restore Linux check: IPC `{"cmd":"rumble","low":255,"high":255,"duration_ms":1500}` → `{"ok":true}` on `flydigi-vader4d-rs.sock`.
- Live motor blob (slot 0) looked like `00 ff 00 ff 64 ff 00 ff 64` (main on, type 255, scale 100) even while haptic was dead.

## Parity gate

`.cursor/rules/ss-parity-gate.mdc` — do not claim done without live/wire proof; network/cloud excluded; scoreboard `docs/re/feature-matrix.md`.

## Config write

- Live 2026-12-07: full stage 234 + omit last + SaveFlash persists (motor 96→reread→100).
- Partial 239: start ACK ok, data parcels silent on this fw — daemon stays on full stage.
- ACK index = transfer ordinal `i` (same as LED / Python), not absolute blob parcel id.

## OTA (Rust IF3 — not Python)

- Channel: USB **FFEF** / report **5** / 64 B. Framing from SS3 `ota_write` + `archive/firmware/f4/`.
- IPC: `firmware_catalog`, `firmware_preflight`, `firmware_abort`, `firmware_flash` (`confirm`=`"FLASH"`, 120s waiter). Default image = archived `6.9.3.3` bin.
- Live 2026-12-07 Rust full flash: 0→100% ~38s; finish (pad rebooted before success status); pad returned `firmware=6.9.3.3`, slot read + rumble OK.
- Catalog fetched on daemon startup; `info.fw_update` only when catalog > pad. UI shows Install only then (no always-on Firmware button).

## Open

- SS4 forces XInput for Vader editing (`dinput_mode_not_supported` modal); Linux stays DInput by design.
- Recover a clean DInput haptic path after mode hops without needing Windows SS (unknown reset sequence).
- Partial flash 239 data-ACK sequence still unknown on DInput.
- Gyro map_type currently **3** (mouse) on slot 0 for tilt feel-check; host uinput “Gyro Mouse” + deadzone 40.
- Host profiles: save/load JSON blobs (round-trip motor 100↔88 proven).
- Onboard slot apply: `50 05` 5 B + poll/`EB A0` refresh; live 0↔1 with motor 100↔50 and matching `reported_active` (2026-12-07).
- Report rate: DInput `80/6` read + `80/9` set (12 B pad); live 1000↔500 restore; Common tab.
- Sleep time: DInput `F2/02` set; live 15↔5 restore; Common tab.
- Host actions: Rust uinput keyboard + `~/.config/flydigi-vader4d/button_actions.json`; Button tab host/combo; suppress pad.
- Reset all mappings + stick helpers (debounce/auto-calib/rebound) + calib `226` live.
- Onboard macros: encode + UI + live SaveFlash M1→A reread OK (2026-12-07).
- LED partial 230: framed/sent; pad re-read unchanged — stay on full 231.
- 239: `probe_partial_flash` exercised; daemon stays on full stage.
- Adapt-trigger: f4 has no `supportAdaptTrigger` (SS hides modes); UI gated via `device::support_adapt_trigger` allowlist (`k2` only for now).
- Manual: Common tab opens official Flydigi URL.
- Host macro mode in Button tab (uinput steps) + host actions JSON.

## Chat

Cursor chat history may not transfer across OS installs. This file + `docs/re/xinput-framing.md` + `docs/protocol.md` haptic row are the durable context.
