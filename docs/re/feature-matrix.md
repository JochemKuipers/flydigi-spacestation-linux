# Feature matrix — Space Station → Linux companion

Target: **Vader 4 Pro** (`f4`, device id **85**). Other devices stay
data-driven and untested.

Sources:

- SS4 **4.2.3.1** Electron (`vendor/spacestation-4.2.3.1/`): IPC channel list,
  recovered protobuf under `vendor/spacestation-4.2.3.1/proto/main/`.
- SS3 **3.4.9.5** managed decompile (`vendor/ss3-src/`): HID framing that the
  NativeAOT service still implements for `f4`.
- Live DInput probe 2026-12-07 — see [flash-commit.md](flash-commit.md).

Status key: **done** (Python has it) · **fix** (must ship in Rust) ·
**partial** · **excluded** (account/cloud) · **n/a** (not on f4) ·
**unknown** (needs VM capture).

## Transport

| Item | Evidence | Status |
|------|----------|--------|
| USB/2.4G DInput IF2 `04b4:2412` | live | done → port |
| BT DInput input-only | live | done → port |
| SS4 Electron ↔ service: named pipe `\\?\pipe\fcs.sock`, `FDG_` framed protobuf | main.js | n/a (we speak HID) |
| Mode switch DInput→XInput | SS4 IPC + live re-enum to `045e:028e` (**L**) | fix (official save path uses XInput `A5`) |

## Profiles / config

| Control | Protocol | Status |
|---------|----------|--------|
| Read onboard config (slot) | `05 EB <cfgId>`; 84×10 parcels on v1.3 | **done** (Rust) |
| Write full config (stage) | start `05 EA` (234) + parcels cmd 34 | **done** (omit last + SaveFlash) |
| Write partial flash | start `05 EF` (239) + changed parcels | **done** (Rust, span ≤ half) |
| Commit to flash | `05 50 03 tag0 tag1 sum` with SS3 doubled checksum; tags = random id | **done** (DInput + tags) |
| Read random id | `05 50 02 <cfgId>` → `0x0C97` on this pad | **done** (Rust) |
| Current slot | `05 EB A0` → slot 0, switch-slot 4 | **done** (Rust) |
| Switch slot | `05 50 05 <cfgId> <sum>` | **done** (Rust) |
| Local (host) profiles | SS4 cmds 4116–4121 | fix (local files only, no share) |
| Share / download shared | 4122–4124, 4133–4134 | excluded |
| Reset mapping | 4127 | fix |

### Config blob v1.3 (840 B) — SS3 `GamepadConfigUtilsV2`

| Range | Field |
|-------|-------|
| 0–1 | version (`01 03`) |
| 2 | package length (wire = value, UI shows value; SS3 `PackageLength`) |
| 3–12 | legacy LED (10 B) |
| 13–108 | keys 32×3 |
| 109–122 | stick curves 2×7 |
| 123–136 | trigger curves 2×7 |
| 137–144 | motion |
| 145–153 | grip motors |
| 154–182 | trigger motors (29 B) |
| 183–184 | lunpan |
| 185–224 | adaptive / auto trigger (40 B) |
| 225–226 | random id (BE) |
| 227–229 | reserved `FF` |
| 230–769 | onboard macros |
| 770+ | reserved / padding to 840 |

## Lighting

| Control | Protocol | Status |
|---------|----------|--------|
| Read LED blob | `05 E5` (229) | done → port |
| Write LED full | start `05 E7` (231) + parcels 51 | done → port |
| Write LED partial | start `05 E6` (230) | fix |
| Modes / groups / frames | SS4 `LedConfigBean` | fix (expose full model) |
| Grip sync | protobuf field | unknown |

## Feel

| Control | Protocol | Status |
|---------|----------|--------|
| Stick deadzone / outer | config 109–122 | **done** (Rust + SS UI) |
| Stick curve points / type | same | **done** (presets Default/Instant/Delayed/Custom) |
| Trigger curve | 123–136 | **done** (Rust + SS UI) |
| Trigger motors / adaptive | 154–224 | **done** (motors + auto-trigger mode in Trigger tab) |
| Grip motor scale / enable | 145–153 | done → port |
| Motion map / sens / deadzone | 137–144 | done → port |
| Gyro→mouse (host) | motion map_type 3 | fix |
| Report rate | IPC 4179 / `05 50` sub | unknown |
| Sleep time | IPC 4180 | unknown |
| Stick debounce / auto-calib / rebound | IPC 4183–4185 | unknown |

## Buttons / macros

| Control | Protocol | Status |
|---------|----------|--------|
| Pad→pad remap + turbo | key map + `turbo_type` | done → port |
| Host keyboard / combo / macro | daemon actions JSON | done → port |
| Onboard macros | blob 230–769 | **done** (decode + IPC/UI list; editor later) |
| Macro library (local) | IPC 4128–4138 without share | fix |

## Firmware

| Control | API / channel | Status |
|---------|---------------|--------|
| Catalog check (user-triggered) | SS3 `GET …/android/v3/Firmwares/pcNew?type=f4` | done → port |
| Download image (user-triggered) | CDN URL from catalog | fix |
| Flash IF3 Telink OTA | proven same-version | done → port |
| Abort / recover stuck OTA | finish frame | done → port |

Only network access in the project. No app self-update, no telemetry.

## Device chrome / tests

| Control | Status |
|---------|--------|
| Live pad view / battery / fw / connection | **done** (Rust Slint SS chrome) |
| Button / stick / trigger / RGB test (`/handleTestPage`) | partial (rumble test + live overlay) |
| Adaptive trigger games (`/adaptTrigger`) | fix (local list only) |
| Manual / docs | done → port |
| Account, login, cloud sync, community | excluded |

## SS4 renderer routes (from `index-DfobnxJB.js`)

In scope for f4 when the device is connected: `/home/index`, `/connectDevices`,
`/deviceCenter`, `/equipementList`, `/handleTestPage`, `/adaptTrigger`,
`/settingsModalPage`, `/screenPage` (n/a for this pad), firmware via
`/Update/firmware`.

Excluded by policy: `/memberCenter`, `/creditMall`, `/space-api/member/*`.

Other device shells (kept data-driven, untested): `/cooler/index`,
`/keyboard/index`, `/charging/index`, `/chargerDiyPage`.

## SS4 Vader UI (live screenshots 2026-12-07)

Device home `#/home/index?id=0` after XInput connect. Tabs under the pad
preview: **Common · Button · Joystick · Gyro · Trigger**.

Onboard profiles shown: General Gaming, Shooter Games, Fighting Games,
Racing Games (+ inactive configs).

Common tab: light mode (e.g. Dynamic glow), brightness, cycle time, grip
vibration on/intensity, trigger vibration.

Joystick tab: left/right select, mapping-to, circularity, sensitivity curve
presets (Default/Instant/Delay/Custom), active-range offset + dead zone.

Screenshots: `docs/re/ss-tabs/{common,Button,Joystick,Gyro,Trigger}.png`,
welcome/settings under `docs/re/ss-*.png`.

## Open questions (VM)

1. Exact SaveFlash / partial-write bytes on the XInput path (capture in
   progress; DInput path refused by SS4 UI until mode switch).
2. Exact report-rate and sleep-time HID bytes for f4.
3. Full LED group count on the wire (49 vs 50 parcels).
4. Host-side actions / macro recorder UI entry points under Button tab.