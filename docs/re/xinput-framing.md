# XInput vs DInput framing (SS4 service log)

Source: `captures/vm/service_log_20261207.txt` from Space Station
4.2.3.1 `SpaceStationService` while Vader 4 Pro was attached in the
`ss-oracle` VM (2026-12-07).

## Mode switch

UI modal ("Please switch mode" / mislabeled as firmware-update mode)
sends IPC `IpcCommandEnum_SwitchToXInputMode`. Service runs
`SwitchModeCommandXInput` on the **DInput** protocol thread; pad then
re-enumerates as `045e:028e` (Xbox 360, serial `FLYDIGI_VADER4`).
DInput→XInput HID: `05 ED` (`DongleCommand.getSwitchAndroid2XInput`).

**XInput→DInput** (SS3 `SwitchXInput2Android`): not a HID vendor cmd —
a rumble handshake on the Xbox OUT endpoint (`0x05`):

| Step | Left | Right | Delay |
|------|------|-------|-------|
| 1 | `0xAA` | `0xBB` | 100–150 ms |
| 2 | `0xBB` | `0xAA` | 100–150 ms |
| 3 | `0xAA` | `0xBB` | 100–150 ms |
| 4 | `0x00` | `0x00` | — |

Report bytes: `00 08 00 <L> <R> 00 00 00`. Live-proven on Linux via
pyusb after unbinding `xpad` (2026-12-07) → re-enum `04b4:2412`.

## Wire prefix

| Mode | Host→device report id / prefix | Notes |
|------|--------------------------------|-------|
| DInput IF2 | `05 …` (15–32 B HID) | Same as Linux daemon today |
| XInput | Xbox HID with payload at offset 14: `00 14 00…` then **`A5 …`** | Matches `captures/ss-remap-save` |

## Command map (XInput)

| Purpose | cmdId | Example ack payload (after `A5`) |
|---------|-------|----------------------------------|
| Heartbeat / info | `0x10` | `10 55 34 33 10 38 33 69 …` (device 0x55, fw 6.9.3.3) |
| Current config id | `0x20` | `20 00 A0 04` → slot 0, switch-slot 4 |
| Read mapping config | `0x21` | replies as `22 <idx> <10 B>` parcels |
| Read RGB / LED | `0x26` | replies as `27 <idx> …` |
| Extra info | `0x30` | `30 01 … 55` |
| Subcmd block | `0x50` | `50 04 0C 97` = all-config random (**0x0C97**); `50 05 01` = apply mapping by cfg id |
| UID | `0xA0` | `A0 17 21 37 38 93 0D AD 43 30 FF…` |

## Command map (DInput, same session)

| Purpose | cmdId (report[1]) | Ack pattern |
|---------|-------------------|-------------|
| Heartbeat | `0xEC` (236) | `FF F0 55 … 33 69 … EC` |
| Current config id | `0xEB` (235) + `A0` | `FF F0 AA AC 00 A0 04` |
| Extra info | `0xF5` | `FF F0 F5 …` |
| UID | `0xFA` | `FF F0 FA A0 …` |

## Write + save (live, grip-vibration toggle)

IPC `UpdateConfig` with `vibrationConfig: { max:255, scale:100 }` then:

| Step | Service command | cmdId | Ack payload after `A5` |
|------|-----------------|-------|------------------------|
| 1 | `WriteMappingConfigCommandStartXInput` | `0x23` | `23 00 00 00 00 00 80 80 80 80 …` |
| 2 | `WriteMappingConfigPackCommandXInput` (×2) | `0x24` | `24 01 00 3F 3F 7F 7F 00 FF 00 FF 64 …` |
| 3 | (≈5 s debounce) IPC `SaveConfig` | | |
| 4 | `SaveCurrentMappingConfigCommandXInput` | `0x50` | `50 03 01 …` |

So XInput **SaveFlash** is still subcmd **`0x03`** under `0x50`, i.e.
`A5 50 03 <tags…>` — same opcode family as DInput `05 50 03`. The
host usbmon capture `captures/ss-remap-save` (`A5 50 03 0C 97`) is this
path. Tags are not echoed in the ack (ack shows `50 03 01` = status OK).

DInput equivalents from SS3: start `05 EA` (234) + parcels cmd 34;
XInput uses start `0x23` + parcels `0x24` inside the `A5` Xbox framing.
