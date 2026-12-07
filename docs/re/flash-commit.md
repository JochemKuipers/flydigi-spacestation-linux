# Flash commit (Space Station 3.4.9.5 + live DInput probe)

Evidence: ILSpy of `LibCommon` / `GameController.ServiceHandler` /
`FlydigiSpaceStation` from SS3 3.4.9.5, plus a live probe of this pad on
2026-12-07 (IF2, DInput, fw 6.9.3.3).

## Observed on this pad

| Probe | OUT | IN (key bytes) |
|-------|-----|----------------|
| Device info 236 | `05 EC …` | device_id=`55` (85), fw nibble-packed `33 69` → 6.9.3.3 |
| ReadRandomId 80/2 cfg 0 | `05 50 02 00 <sum>` | `[3]=50 [4]=02 [5]=0C [6]=97` → random **`0x0C97`** |
| Current config id `05 EB A0` | | `[3]=AA [4]=AC [5]=00 [6]=A0 [7]=04` → slot **0**, switch slot **4** |
| Config read 235 cfg 0 | 84 × 10 B parcels | version **1.3**, package_length wire 84, blob 840 B |

Random bytes also sit in the config blob at offsets **225–226** as `0C 97`
(big-endian). Same tags as the host usbmon capture
`captures/ss-remap-save.SUMMARY.md` (`A5 50 03 0C 97`).

## SaveFlash packet (SS3 `DongleCommand.GetFlashSaveConfigCmd`)

```
[05, 50, 03, tag0, tag1, sum, 0…]   // 15 B total (10+5)
```

- `tag0/tag1` = high/low bytes of the 16-bit random id (for `0x0C97` → `0C 97`).
- `sum` is the SS3 loop `for i in 0..len-2: a[5] += a[i]`. Because `i`
  reaches 5, byte 5 is added to itself → **`sum = 2 × (5+80+3+tag0+tag1) & 0xFF`**.
  For tags `0C 97`: `2 × 251 = 502 → 0xF6`.
- Python currently sends tags `(0,0)` and the plain (non-doubled) sum. That
  matches neither SS3 nor the live capture.

`ReadRandomId` (`05 50 02 cfgId <ss3sum>`) is answered with the same random
regardless of whether the checksum is the SS3 doubled form or the plain sum
(both ACKed on this pad). Parse path:
`UsbDataManager.HandlerReadRandomIdCB` → `(buf[5]<<8)|buf[6]`, cfg = `buf[7]`.

## Two write paths in SS3

1. **Full stage (DInput)** — `getStartCommand` **234** + parcels cmd **34**,
   then (optionally) SaveFlash. Used for a whole-blob write.
2. **Partial flash (DInput)** — `getStartFlashCommand` **239** with
   `(startIndex, parcelCount, 0xA0, cfgId)` + the changed parcels only
   (`DInputDataUtils.FormatterTempConfigFullData`). This is what
   `FlashGamepadConfigService.ApplyFlashConfigInfo` uses for differential
   saves.

`ConfigManager.SaveFlashConfig()` **refuses DInput**
(`!UniqueData.IsDInput()`). The UI commit of the random id via 80/3 is
therefore an **XInput-only** call in SS3.

**Live Linux DInput counter-example (2026-12-07, fw 6.9.3.3):** staging via
234 + parcels (omit last data parcel) then DInput `80/3` with tags = blob
random id (`0xCC39` on this pad) **does** persist across daemon restart /
hidraw reopen. Tags `(0,0)` previously failed; SS3 doubled checksum + real
tags are required. XInput remains the path Space Station itself uses.

## LED

- Full LED write start: **231**; parcels cmd **51**.
- Partial LED flash start: **230** (`getStartFlashLEDCommand`).
- Read LED: **229**. SS3 completes when chunk index == `LEDPackageLength`
  (not a hard-coded 49).

## Profile slots

- Read current: `05 EB A0` → reply `AA AC …`.
- Switch: `05 50 05 <cfgId> <sum>` (`GetSwitchConfigCmd`).
- Slots 0–3 are onboard profiles; 4–7 are the host/tmp keyboard-mouse overlay
  path (`CFGId < 4 || CFGId > 7` → `WriteTmpConfig`).


## Live SS4 observation (2026-12-07, ss-oracle VM)

Space Station 4.2.3.1 showed a modal when opening the connected Vader 4 Pro
in DInput (`04b4:2412`):

> Please switch mode — Your controller is currently in firmware update mode
> and cannot perform remapping…

Clicking **Switch to standard mode** re-enumerated the pad as
**Xbox 360 Controller** `045e:028e` (serial `FLYDIGI_VADER4`). That aligns
with SS3 gating `SaveFlashConfig` behind `!IsDInput()` and with IPC
`IpcCommandEnum_SwitchToXInputMode = 65528`. The modal copy says "firmware
update mode" but the wire effect is **DInput → XInput**.

Confirmed on XInput (service log after grip-vibration toggle): write start
`A5 23`, packs `A5 24`, then SaveFlash **`A5 50 03`** (ack `A5 50 03 01`).
Same opcode as DInput `05 50 03`; tags `0C 97` appear on the OUT side (see
`captures/ss-remap-save`). Full table in [xinput-framing.md](xinput-framing.md).

Implication for Linux: either speak XInput `A5` framing for the official
save path, or prove DInput `05 50 03` with correct tags persists (still open).
