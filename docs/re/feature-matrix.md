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
| USB/2.4G DInput IF2 `04b4:2412` | live | **done** (Rust daemon) |
| BT DInput input-only | live | **done** (Rust input path) |
| SS4 Electron ↔ service: named pipe `\\?\pipe\fcs.sock`, `FDG_` framed protobuf | main.js | n/a (we speak HID) |
| Mode switch DInput→XInput | SS4 IPC + live re-enum to `045e:028e` (**L**) | **excluded** (Linux stays DInput; SS4 forces XInput for Vader edit) |

## Profiles / config

| Control | Protocol | Status |
|---------|----------|--------|
| Read onboard config (slot) | `05 EB <cfgId>`; 84×10 parcels on v1.3 | **done** (Rust) |
| Write full config (stage) | start `05 EA` (234) + parcels cmd 34 | **done** (omit last + SaveFlash; live motor scale persist 2026-12-07) |
| Write partial flash | start `05 EF` (239) + changed parcels | **partial** (`probe_partial_flash` live 2026-12-07; unreliable ACKs — daemon keeps full stage 234) |
| Commit to flash | `05 50 03 tag0 tag1 sum` with SS3 doubled checksum; tags = random id | **done** (DInput + tags) |
| Read random id | `05 50 02 <cfgId>` → `0x0C97` on this pad | **done** (Rust) |
| Current slot | `05 EB A0` → slot 0, switch-slot 4 | **done** (Rust) |
| Switch slot | `05 50 05 <cfgId> <sum>` | **partial** (5 B SS switch + poll `EB A0`; live 0↔1↔2 apply seen 2026-12-07 — ACK still often silent) |
| Local (host) profiles | SS4 cmds 4116–4121 | **partial** (local JSON under `~/.local/share/flydigi-spacestation/profiles`; save/load live; no share) |
| Share / download shared | 4122–4124, 4133–4134 | excluded |
| Reset mapping | native key blob + clear host actions | **done** (Rust `reset_key_mapping` live; UI Reset all) |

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
| Read LED blob | `05 E5` (229) | **done** (Rust) |
| Write LED full | start `05 E7` (231) + parcels 51 | **done** (Rust; FLOW/breath/gradient/feedback/steady/close) |
| Write LED partial | start `05 E6` (230) | **partial** (framed + live send 2026-12-07; pad re-read unchanged on DInput — keep full 231) |
| Modes / groups / frames | SS4 `LedConfigBean` | **partial** (simple modes + official FLOW table; full multi-group editor later) |
| Grip sync | protobuf field | unknown |

## Feel

| Control | Protocol | Status |
|---------|----------|--------|
| Stick deadzone / outer | config 109–122 | **done** (Rust + SS UI) |
| Stick curve points / type | same | **done** (presets Default/Instant/Delayed/Custom) |
| Trigger curve | 123–136 | **done** (Rust + SS UI) |
| Trigger motors | 154–182 | **done** (vibration + stroke/amplitude on Trigger tab; f4) |
| Adaptive trigger modes | 185–224 | **n/a** on f4 (SS `supportAdaptTrigger` false); UI gated — allowlist `k2` only until another code confirmed |
| Grip motor scale / enable | 145–153 | **done** (Rust Common tab + SaveFlash) |
| Motion map / sens / deadzone | 137–144 | **done** (Rust save + UI Mapping to) |
| Gyro→mouse (host) | motion map_type 3 | **partial** (uinput device + save live; feel-check on tilt) |
| Report rate | DInput `05 80 09 <rate>` / read `05 80 06` | **done** (Rust live 2026-12-07: 1000↔500↔1000; UI Common) |
| Sleep time | DInput `05 F2 02 <mins>` + read `80/6` | **done** (Rust live 2026-12-07: 15↔5↔15; UI Common) |
| Stick debounce / auto-calib / rebound | DInput `80/7`, `80/8`, `80/13` + calib `226` | **done** (Rust live toggle auto-calib; UI Common helpers) |

## Buttons / macros

| Control | Protocol | Status |
|---------|----------|--------|
| Pad→pad remap + turbo | key map + `turbo_type` | **done** (Rust; live A→B persist then restore 2026-12-07) |
| Host keyboard / combo / macro | uinput keyboard + `button_actions.json` | **done** (Rust; UI keyboard/combo/macro; suppress pad btn) |
| Onboard macros | blob 230–769 | **done** (encode SS3 `getMacroByteArray`; live M1→A press/release SaveFlash + reread 2026-12-07; UI step apply) |
| Macro library (local) | host actions JSON | **done** (host keyboard/combo/macro persisted in `button_actions.json`; named browser not in SS f4 chrome) |

## Firmware

| Control | API / channel | Status |
|---------|---------------|--------|
| Catalog check | SS3 `pcNew?type=f4` at daemon startup | **done** (compare to pad; `info.fw_update` only if newer) |
| Download image | CDN URL from catalog | **partial** (zip extract on Install path when update available) |
| Flash IF3 Telink OTA | SS3 FFEF report 5 | **done** (Rust live same-version; UI Install only when update found) |
| Abort / recover stuck OTA | finish frame | **done** (Rust `firmware_abort` live) |

Only network access in the project. No app self-update, no telemetry.

## Device chrome / tests

| Control | Status |
|---------|--------|
| Live pad view / battery / fw / connection | **done** (Rust Slint SS chrome) |
| Button / stick / trigger / RGB test (`/handleTestPage`) | **partial** (rumble test on Common + Trigger; live pad overlay) |
| Adaptive trigger games (`/adaptTrigger`) | **n/a** on f4 (SS `supportAdaptTrigger` false; `adapterTriggerGames.json` is `[]`) |
| Manual / docs | **done** (Common → Open Vader 4 Pro manual → official URL) |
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

1. Exact SaveFlash / partial-write bytes on the XInput path (DInput path
   refused by SS4 UI until mode switch; DInput 239 data ACKs still silent).
2. Full LED multi-group editor parity (simple modes + FLOW table shipped).
3. Onboard macro recorder (UI has press/release step apply; no live capture).