//! Onboard config read / stage-write / SaveFlash over IF2.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use flydigi_core::config::{self, BLOB_LEN_V13, MOTOR_OFFSET};
use flydigi_core::dinput::{self, DeviceInfo};
use flydigi_core::flash;
use flydigi_core::led::{self, LedConfig};
use flydigi_core::parcels::{
    assemble_parcels, expected_from_parcel0, gamepad_config_partial_chunks,
    gamepad_config_stage_chunks, led_config_partial_chunks, led_config_write_chunks,
    parse_config_parcel, parse_led_parcel, parse_write_ack, read_config_cmd, read_led_cmd,
    CONFIG_PACKAGES_V13, LED_PACKAGES, MAX_PARCEL,
};
use flydigi_core::report;
use serde_json::{json, Value};
use tracing::debug;

use crate::hid::HidDevice;
use crate::uinput_pad::PadUInput;

const READ_TIMEOUT: Duration = Duration::from_secs(5);
const ACK_TIMEOUT: Duration = Duration::from_secs(3);
const INTER_PARCEL: Duration = Duration::from_millis(6);

fn drain_for(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    timeout: Duration,
    mut on_pkt: impl FnMut(&[u8]) -> bool,
) {
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; 64];
    while Instant::now() < deadline {
        match device.read(&mut buf) {
            Ok(0) => std::thread::sleep(Duration::from_millis(2)),
            Ok(n) => {
                let data = &buf[..n];
                if let Some(rep) = report::parse_v1(data) {
                    let _ = pad.publish(&rep);
                }
                if on_pkt(data) {
                    return;
                }
            }
            Err(_) => return,
        }
    }
}

/// Send GetDeviceInfo (236) and wait for the reply (dongle RF can be slow).
pub fn wait_device_info(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    timeout: Duration,
) -> Result<DeviceInfo, String> {
    let _ = device.write_all(&dinput::cmd12(dinput::CMD_GET_DEVICE_INFO, &[]));
    let mut got = None;
    drain_for(device, pad, timeout, |data| {
        if let Some(info) = dinput::parse_device_info(data) {
            got = Some(info);
            return true;
        }
        false
    });
    got.ok_or_else(|| "device info timeout".into())
}

/// Read the full onboard config blob (slot `config_id`).
pub fn read_config(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    config_id: u8,
) -> Result<Vec<u8>, String> {
    let _ = device.write_all(&read_config_cmd(config_id));
    let mut chunks: BTreeMap<u8, [u8; MAX_PARCEL]> = BTreeMap::new();
    let mut expected = CONFIG_PACKAGES_V13;
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut buf = [0u8; 64];
    while Instant::now() < deadline {
        match device.read(&mut buf) {
            Ok(0) => std::thread::sleep(Duration::from_millis(2)),
            Ok(n) => {
                let data = &buf[..n];
                if let Some(rep) = report::parse_v1(data) {
                    let _ = pad.publish(&rep);
                } else if let Some((idx, payload)) = parse_config_parcel(data) {
                    if idx == 0 {
                        expected = expected_from_parcel0(&payload, expected);
                    }
                    chunks.insert(idx, payload);
                    if chunks.len() >= expected
                        && (0..expected as u8).all(|i| chunks.contains_key(&i))
                    {
                        let list: Vec<_> = chunks.into_iter().collect();
                        return Ok(assemble_parcels(&list, expected));
                    }
                }
            }
            Err(e) => return Err(format!("hid read: {e}")),
        }
    }
    Err(format!(
        "config read timeout ({}/{} parcels)",
        chunks.len(),
        expected
    ))
}

fn wait_ack(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    expect_i: usize,
) -> Result<(), String> {
    let mut ok = false;
    drain_for(device, pad, ACK_TIMEOUT, |data| {
        if let Some((_cmd, ack)) = parse_write_ack(data) {
            let ack = usize::from(ack);
            // Transfer ordinal (matches LED write + Python write_parcels).
            if ack == expect_i || (expect_i == 0 && ack == 255) {
                ok = true;
                return true;
            }
        }
        false
    });
    if ok {
        Ok(())
    } else {
        Err(format!("config write ACK timeout at parcel {expect_i}"))
    }
}

/// Stage a config blob and optionally SaveFlash.
///
/// DInput on fw 6.9.3.3: use full stage (`05 EA` / 234 + parcels, omit last)
/// then SaveFlash. Partial flash (`05 EF` / 239) ACKs the start but stays
/// silent on data parcels here — keep the helper for later, do not use yet.
pub fn write_config(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    data: &[u8],
    config_id: u8,
    save_flash: bool,
    _previous: Option<&[u8]>,
) -> Result<(), String> {
    if data.len() != BLOB_LEN_V13 {
        return Err(format!(
            "expected {BLOB_LEN_V13} byte blob, got {}",
            data.len()
        ));
    }
    let chunks = gamepad_config_stage_chunks(data, config_id);
    debug!(parcels = chunks.len(), "config write (full stage)");
    for (i, chunk) in chunks.iter().enumerate() {
        let mut ok = false;
        for attempt in 0..3 {
            device
                .write_all(chunk)
                .map_err(|e| format!("write parcel {i}: {e}"))?;
            if wait_ack(device, pad, i).is_ok() {
                ok = true;
                break;
            }
            debug!(parcel = i, attempt, "config write ACK miss; retry");
        }
        if !ok {
            return Err(format!("config write ACK timeout at parcel {i}"));
        }
        std::thread::sleep(INTER_PARCEL);
    }
    if save_flash {
        let random = config::random_id_from_blob(data).unwrap_or(0);
        let pkt = flash::dinput_saveflash_packet(random);
        debug!(random, "SaveFlash");
        device
            .write_all(&pkt)
            .map_err(|e| format!("SaveFlash write: {e}"))?;
        drain_for(device, pad, Duration::from_millis(200), |_| false);
    }
    Ok(())
}

/// Full config object for IPC (SS tab data).
#[must_use]
pub fn config_summary_json(blob: &[u8]) -> Value {
    config::to_ipc_json(blob)
}

/// Apply a Feel / Joystick / Gyro / Trigger / Common motor patch, then stage+save.
pub fn patch_and_save(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    blob: &mut [u8],
    msg: &Value,
    save_flash: bool,
    config_id: u8,
) -> Result<Value, String> {
    let before = blob.to_vec();
    if let Some(arr) = msg.get("keys").and_then(Value::as_array) {
        config::patch_keys(blob, arr);
    }
    config::patch_feel(blob, msg);
    write_config(device, pad, blob, config_id, save_flash, Some(&before))?;
    Ok(config_summary_json(blob))
}

/// Read LED config blob and decode.
pub fn read_led(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    config_id: u8,
) -> Result<LedConfig, String> {
    let _ = device.write_all(&read_led_cmd(config_id));
    let mut chunks: BTreeMap<u8, [u8; MAX_PARCEL]> = BTreeMap::new();
    let expected = LED_PACKAGES;
    let deadline = Instant::now() + READ_TIMEOUT;
    let mut buf = [0u8; 64];
    while Instant::now() < deadline {
        match device.read(&mut buf) {
            Ok(0) => std::thread::sleep(Duration::from_millis(2)),
            Ok(n) => {
                let data = &buf[..n];
                if let Some(rep) = report::parse_v1(data) {
                    let _ = pad.publish(&rep);
                } else if let Some((idx, payload)) = parse_led_parcel(data) {
                    chunks.insert(idx, payload);
                    if chunks.len() >= expected
                        && (0..expected as u8).all(|i| chunks.contains_key(&i))
                    {
                        let list: Vec<_> = chunks.into_iter().collect();
                        let blob = assemble_parcels(&list, expected);
                        return led::decode(&blob).ok_or_else(|| "LED decode failed".into());
                    }
                }
            }
            Err(e) => return Err(format!("hid read: {e}")),
        }
    }
    Err(format!(
        "LED read timeout ({}/{} parcels)",
        chunks.len(),
        expected
    ))
}

/// Write LED config (last parcel fire-and-forget, matching Space Station).
pub fn write_led(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    cfg: &LedConfig,
    config_id: u8,
) -> Result<(), String> {
    write_led_chunks(
        device,
        pad,
        &led_config_write_chunks(&led::encode(cfg), config_id),
        true,
    )
}

/// Partial LED write (cmd 230) — same blob, SS `getStartFlashLEDCommand` framing.
///
/// ACKs for 230 are unreliable on this DInput fw; send best-effort then verify
/// with a follow-up `led_get` when proving effect.
pub fn write_led_partial(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    cfg: &LedConfig,
    config_id: u8,
) -> Result<(), String> {
    let data = led::encode(cfg);
    let count = data.len().div_ceil(MAX_PARCEL).max(1) as u8;
    write_led_chunks(
        device,
        pad,
        &led_config_partial_chunks(&data, config_id, 0, count),
        false,
    )
}

fn write_led_chunks(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    chunks: &[[u8; flydigi_core::parcels::PARCEL_WIRE_LEN]],
    strict_ack: bool,
) -> Result<(), String> {
    let last = chunks.len().saturating_sub(1);
    for (i, chunk) in chunks.iter().enumerate() {
        device
            .write_all(chunk)
            .map_err(|e| format!("LED write parcel {i}: {e}"))?;
        if i == last {
            drain_for(device, pad, Duration::from_millis(300), |data| {
                parse_write_ack(data).is_some()
            });
            break;
        }
        if strict_ack {
            wait_ack(device, pad, i)?;
        } else {
            drain_for(device, pad, Duration::from_millis(40), |data| {
                parse_write_ack(data).is_some_and(|(_, idx)| usize::from(idx) == i)
            });
        }
        std::thread::sleep(INTER_PARCEL);
    }
    Ok(())
}

/// Probe partial config flash (239): start + first changed parcel; report ACKs.
///
/// On fw 6.9.3.3 DInput, start ACK often succeeds then data parcels stay silent.
pub fn probe_partial_flash(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    blob: &[u8],
    config_id: u8,
) -> Result<Value, String> {
    if blob.len() < MAX_PARCEL * 2 {
        return Err("blob too short".into());
    }
    let mut mutated = blob.to_vec();
    // Flip one byte in parcel 14 (motor region) then restore via caller.
    let idx = MOTOR_OFFSET.min(mutated.len() - 1);
    mutated[idx] = mutated[idx].wrapping_add(1);
    let Some(chunks) = gamepad_config_partial_chunks(&mutated, blob, config_id) else {
        return Err("no partial span".into());
    };
    let mut acks = Vec::new();
    for (i, chunk) in chunks.iter().take(2).enumerate() {
        device
            .write_all(chunk)
            .map_err(|e| format!("probe write {i}: {e}"))?;
        let mut got = None;
        drain_for(device, pad, Duration::from_millis(400), |data| {
            if let Some(a) = parse_write_ack(data) {
                got = Some(a);
                return true;
            }
            false
        });
        acks.push(json!({"i": i, "ack": got, "cmd": chunk.get(1).copied()}));
        std::thread::sleep(INTER_PARCEL);
    }
    Ok(json!({
        "ok": true,
        "start_cmd": chunks.first().map(|c| c[1]),
        "parcel_count": chunks.len().saturating_sub(1),
        "acks": acks,
        "note": "DInput 6.9.3.3: expect start ACK then silent data — daemon keeps full stage",
    }))
}

#[must_use]
pub fn led_summary_json(cfg: &LedConfig) -> Value {
    let first = cfg
        .groups
        .first()
        .and_then(|g| g.first())
        .copied()
        .unwrap_or((0, 0, 0));
    json!({
        "mode": cfg.led_mode,
        "brightness": cfg.light_scale,
        "speed": cfg.loop_time,
        "rgb_num": cfg.rgb_num,
        "loop_end": cfg.loop_end,
        "r": first.0,
        "g": first.1,
        "b": first.2,
    })
}

/// Read current onboard slot (`05 EB A0`).
pub fn read_current_slot(device: &mut HidDevice, pad: &mut PadUInput) -> Result<(u8, u8), String> {
    device
        .write_all(&dinput::current_config_id_cmd())
        .map_err(|e| format!("current slot: {e}"))?;
    let mut found = None;
    drain_for(device, pad, Duration::from_millis(800), |data| {
        if let Some(pair) = dinput::parse_current_config_id(data) {
            found = Some(pair);
            return true;
        }
        false
    });
    found.ok_or_else(|| "current slot timeout".into())
}

/// Select an onboard profile for runtime apply + edit/save.
///
/// Sends SS `GetSwitchConfigCmd` (`05 50 05 <id> <sum>`, 5 B), then polls
/// `05 EB A0` until the active slot matches (or retries once). Always loads
/// the selected slot blob via `05 EB <cfgId>` for the UI.
///
/// Returns `(edit_slot, reported_active_slot, switch_slot_id, blob)`.
pub fn switch_slot(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    config_id: u8,
) -> Result<(u8, u8, u8, Vec<u8>), String> {
    if config_id > 3 {
        return Err("onboard slots are 0–3".into());
    }
    let pkt = flash::dinput_switch_config_packet(config_id);
    let mut applied = false;
    let mut reported = 0u8;
    let mut switch_slot = 4u8;
    for attempt in 0..2 {
        device
            .write_all(&pkt)
            .map_err(|e| format!("switch slot write: {e}"))?;
        drain_for(device, pad, Duration::from_millis(250), |data| {
            flash::parse_dinput_switch_ack(data) == Some(true)
        });
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(40));
            if let Ok((slot, sw)) = read_current_slot(device, pad) {
                reported = slot;
                switch_slot = sw;
                if slot == config_id {
                    applied = true;
                    break;
                }
            }
        }
        if applied {
            break;
        }
        if attempt == 0 {
            tracing::debug!(config_id, reported, "switch_slot: EB A0 mismatch, retry");
        }
    }
    let blob = read_config(device, pad, config_id)?;
    // Apply can settle during the blob read; refresh EB A0 for the truthful report.
    if let Ok((slot, sw)) = read_current_slot(device, pad) {
        reported = slot;
        switch_slot = sw;
        applied = slot == config_id;
    }
    if !applied {
        tracing::warn!(
            config_id,
            reported,
            "switch_slot: loaded blob for edit; active slot may not have applied"
        );
    }
    Ok((config_id, reported, switch_slot, blob))
}

/// Read SS3 AllFuncSetConfig (`05 80 06`).
pub fn read_func_config(
    device: &mut HidDevice,
    pad: &mut PadUInput,
) -> Result<flydigi_core::func_config::FuncSetConfig, String> {
    device
        .write_all(&flydigi_core::func_config::read_all_func_set_cmd())
        .map_err(|e| format!("func config read: {e}"))?;
    let mut found = None;
    drain_for(device, pad, Duration::from_millis(900), |data| {
        if let Some(cfg) = flydigi_core::func_config::parse_func_set_reply(data) {
            found = Some(cfg);
            return true;
        }
        false
    });
    found.ok_or_else(|| "func config timeout".into())
}

/// Set joystick return rate (DInput `05 80 09 <rate> <sum>`).
pub fn set_return_rate(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    rate: u8,
) -> Result<flydigi_core::func_config::FuncSetConfig, String> {
    if flydigi_core::func_config::rate_to_hz(rate).is_none() {
        return Err(format!("invalid return rate byte {rate} (want 1/2/4/8)"));
    }
    let pkt = flydigi_core::func_config::set_return_rate_cmd(rate);
    device
        .write_all(&pkt)
        .map_err(|e| format!("set return rate: {e}"))?;
    // Fire-and-forget like SS; confirm by re-reading func set.
    drain_for(device, pad, Duration::from_millis(200), |_| false);
    std::thread::sleep(Duration::from_millis(50));
    let cfg = read_func_config(device, pad)?;
    if cfg.return_rate != rate {
        return Err(format!(
            "return rate write not reflected (want {rate}, got {})",
            cfg.return_rate
        ));
    }
    Ok(cfg)
}

fn write_func_byte(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    pkt: [u8; 12],
) -> Result<flydigi_core::func_config::FuncSetConfig, String> {
    device
        .write_all(&pkt)
        .map_err(|e| format!("func set write: {e}"))?;
    drain_for(device, pad, Duration::from_millis(200), |_| false);
    std::thread::sleep(Duration::from_millis(50));
    read_func_config(device, pad)
}

pub fn set_trigger_jitter(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    enabled: bool,
) -> Result<flydigi_core::func_config::FuncSetConfig, String> {
    write_func_byte(
        device,
        pad,
        flydigi_core::func_config::set_trigger_jitter_cmd(enabled),
    )
}

pub fn set_joy_auto_correct(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    enabled: bool,
) -> Result<flydigi_core::func_config::FuncSetConfig, String> {
    write_func_byte(
        device,
        pad,
        flydigi_core::func_config::set_joy_auto_correct_cmd(enabled),
    )
}

pub fn set_js_rebounce(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    enabled: bool,
) -> Result<flydigi_core::func_config::FuncSetConfig, String> {
    write_func_byte(
        device,
        pad,
        flydigi_core::func_config::set_js_rebounce_cmd(enabled),
    )
}

pub fn joystick_reset(device: &mut HidDevice, pad: &mut PadUInput) -> Result<(), String> {
    device
        .write_all(&flydigi_core::func_config::joystick_reset_cmd())
        .map_err(|e| format!("joystick reset: {e}"))?;
    drain_for(device, pad, Duration::from_millis(300), |_| false);
    Ok(())
}

/// Reset all onboard key slots to native (map_id = id, turbo off) + SaveFlash.
pub fn reset_key_mapping(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    slot: u8,
) -> Result<(Vec<u8>, Value), String> {
    let mut blob = read_config(device, pad, slot)?;
    let mut keys = Vec::new();
    for id in 0u8..32 {
        keys.push(json!({"id": id, "map_id": id, "turbo_type": 0, "turbo": 0}));
    }
    config::patch_keys(&mut blob, &keys);
    write_config(device, pad, &blob, slot, true, None)?;
    let summary = config_summary_json(&blob);
    Ok((blob, summary))
}

/// Set idle sleep minutes (DInput `05 F2 02 <mins> <sum>`).
pub fn set_sleep_time(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    minutes: u8,
) -> Result<flydigi_core::func_config::FuncSetConfig, String> {
    if !flydigi_core::func_config::valid_sleep_minutes(minutes) {
        return Err(format!("invalid sleep minutes {minutes}"));
    }
    device
        .write_all(&flydigi_core::func_config::set_sleep_time_cmd(minutes))
        .map_err(|e| format!("set sleep: {e}"))?;
    drain_for(device, pad, Duration::from_millis(200), |_| false);
    std::thread::sleep(Duration::from_millis(50));
    let cfg = read_func_config(device, pad)?;
    if cfg.sleep_time != minutes {
        return Err(format!(
            "sleep write not reflected (want {minutes}, got {})",
            cfg.sleep_time
        ));
    }
    Ok(cfg)
}

/// ReadRandomId (80/2) helper.
pub fn read_random_id(device: &mut HidDevice, pad: &mut PadUInput) -> Result<u16, String> {
    // Plain sum is accepted by this pad for the read.
    let mut pkt = [0u8; 12];
    pkt[0] = dinput::REPORT_ID;
    pkt[1] = dinput::CMD_SUBFUNC;
    pkt[2] = 2;
    pkt[3] = 0;
    pkt[4] = (5u16 + 80 + 2).wrapping_rem(256) as u8;
    device
        .write_all(&pkt)
        .map_err(|e| format!("ReadRandomId: {e}"))?;
    let mut found = None;
    drain_for(device, pad, Duration::from_millis(800), |data| {
        if let Some((id, _)) = flash::parse_dinput_random_id(data) {
            if id != 0 {
                found = Some(id);
                return true;
            }
        }
        false
    });
    found.ok_or_else(|| "ReadRandomId timeout".into())
}
