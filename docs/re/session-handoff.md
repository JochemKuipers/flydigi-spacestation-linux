# Session handoff (2026-12-07)

Continue on branch **`rust-rewrite`**:  
https://github.com/JochemKuipers/flydigi-spacestation-linux/tree/rust-rewrite  
Latest push includes Rust crates, parity gate, RE notes/screenshots, this file.

## Rumble

- **DInput IF2 haptic** is `05 0F lo hi` padded to **32 B** (full HID OUT), refreshed ~15 ms. Matches working Python (`60b6c88`). Config cmds stay **12 B**.
- Rust + Python packets are identical; both felt dead until Windows Space Station was used.
- **Root cause of “no buzz”:** pad left in a **stale state** after Linux DInput↔XInput hops / incomplete mode flips — not a Rust codec bug.
- After opening Flydigi Space Station on Windows (bare metal), **rumble works again**. Prefer not to mode-switch just for rumble on Linux; keep DInput `05 0F` / 32 B.
- Post-restore Linux check: IPC `{"cmd":"rumble","low":255,"high":255,"duration_ms":1500}` → `{"ok":true}` on `flydigi-vader4d-rs.sock`.
- Live motor blob (slot 0) looked like `00 ff 00 ff 64 ff 00 ff 64` (main on, type 255, scale 100) even while haptic was dead.

## Parity gate

`.cursor/rules/ss-parity-gate.mdc` — do not claim done without live/wire proof; network/cloud excluded; scoreboard `docs/re/feature-matrix.md`.

## Open

- Feel-confirm Linux rumble in UI if dual-booting back (packet path already green).
- Config write ACK timeouts (parcel 14) still seen earlier on Linux — separate from rumble.
- SS4 forces XInput for Vader editing (`dinput_mode_not_supported` modal); Linux stays DInput by design.
- Recover a clean DInput haptic path after mode hops without needing Windows SS (unknown reset sequence).

## Chat

Cursor chat history may not transfer across OS installs. This file + `docs/re/xinput-framing.md` + `docs/protocol.md` haptic row are the durable context.
