//! Onboard config read / stage-write / SaveFlash over IF2.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use flydigi_core::config::{self, BLOB_LEN_V13};
use flydigi_core::dinput;
use flydigi_core::flash;
use flydigi_core::led::{self, LedConfig};
use flydigi_core::parcels::{
    assemble_parcels, expected_from_parcel0, gamepad_config_partial_chunks,
    gamepad_config_stage_chunks, led_config_write_chunks, parse_config_parcel, parse_led_parcel,
    parse_write_ack, read_config_cmd, read_led_cmd, CONFIG_PACKAGES_V13, LED_PACKAGES, MAX_PARCEL,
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
/// When `previous` is set and only a small span changed, uses SS partial flash
/// (`05 EF` / cmd 239). Otherwise full stage (omit last parcel) like fw 6.9.x.
pub fn write_config(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    data: &[u8],
    config_id: u8,
    save_flash: bool,
    previous: Option<&[u8]>,
) -> Result<(), String> {
    if data.len() != BLOB_LEN_V13 {
        return Err(format!(
            "expected {BLOB_LEN_V13} byte blob, got {}",
            data.len()
        ));
    }
    let chunks = previous
        .and_then(|prev| gamepad_config_partial_chunks(data, prev, config_id))
        .unwrap_or_else(|| gamepad_config_stage_chunks(data, config_id));
    let partial = chunks.first().is_some_and(|c| c[1] == 239);
    debug!(partial, parcels = chunks.len(), "config write");
    for (i, chunk) in chunks.iter().enumerate() {
        device
            .write_all(chunk)
            .map_err(|e| format!("write parcel {i}: {e}"))?;
        // Start header acks as 255/0; data parcels ack with absolute index (byte 13).
        let expect = if i == 0 {
            0
        } else {
            usize::from(chunk[13])
        };
        wait_ack(device, pad, expect)?;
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
    let data = led::encode(cfg);
    let chunks = led_config_write_chunks(&data, config_id);
    let last = chunks.len().saturating_sub(1);
    for (i, chunk) in chunks.iter().enumerate() {
        device
            .write_all(chunk)
            .map_err(|e| format!("LED write parcel {i}: {e}"))?;
        if i == last {
            // Brief drain; do not require ACK on the final parcel.
            drain_for(device, pad, Duration::from_millis(300), |data| {
                parse_write_ack(data).is_some()
            });
            break;
        }
        wait_ack(device, pad, i)?;
        std::thread::sleep(INTER_PARCEL);
    }
    Ok(())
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

/// Switch onboard profile slot (`05 50 05 cfgId sum`), then re-read config.
///
/// Returns `(active_slot, switch_slot_id, config_blob)`.
pub fn switch_slot(
    device: &mut HidDevice,
    pad: &mut PadUInput,
    config_id: u8,
) -> Result<(u8, u8, Vec<u8>), String> {
    if config_id > 3 {
        return Err("onboard slots are 0–3".into());
    }
    let pkt = flash::dinput_switch_config_packet(config_id);
    device
        .write_all(&pkt)
        .map_err(|e| format!("switch slot write: {e}"))?;
    let mut _acked = false;
    drain_for(device, pad, Duration::from_millis(900), |data| {
        if let Some(success) = flash::parse_dinput_switch_ack(data) {
            _acked = success;
            return true;
        }
        false
    });
    std::thread::sleep(Duration::from_millis(40));
    let (slot, switch_slot) = read_current_slot(device, pad).unwrap_or((config_id, 4));
    let blob = read_config(device, pad, slot)?;
    Ok((slot, switch_slot, blob))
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
