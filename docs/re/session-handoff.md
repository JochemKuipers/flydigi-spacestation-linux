# Session handoff (2026-12-07)

Continue from this branch (`rust-rewrite`) after dual-boot Windows SS work.

## Rumble

- **DInput IF2 haptic** is `05 0F lo hi` padded to **32 B** (full HID OUT), refreshed ~15 ms. Matches working Python (`60b6c88`). Config cmds stay **12 B**.
- Rust + Python packets are identical; both felt dead until Windows Space Station was used.
- **Root cause of “no buzz”:** pad left in a **stale state** after Linux DInput↔XInput hops / incomplete mode flips — not a Rust codec bug.
- After opening Flydigi Space Station on Windows (this machine), **rumble works again**. Prefer not to mode-switch just for rumble on Linux; keep DInput `05 0F` / 32 B.
- Live motor blob (slot 0) looked like `00 ff 00 ff 64 ff 00 ff 64` (main on, type 255, scale 100) even while haptic was dead.

## Parity gate

`.cursor/rules/ss-parity-gate.mdc` — do not claim done without live/wire proof; network/cloud excluded; scoreboard `docs/re/feature-matrix.md`.

## Open

- Re-verify DInput rumble on Linux **now that SS restored the pad** (UI test / IPC `rumble` 255/255).
- Config write ACK timeouts (parcel 14) still seen earlier on Linux — separate from rumble.
- SS4 forces XInput for Vader editing (`dinput_mode_not_supported` modal); Linux stays DInput by design.

## Chat

Cursor chat history may not transfer across OS installs. This file + `docs/re/xinput-framing.md` + `docs/protocol.md` haptic row are the durable context.
