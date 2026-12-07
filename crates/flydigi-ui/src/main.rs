//! Space Station Linux UI — talks only to the Rust daemon (`flydigi-vader4d-rs.sock`).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

slint::include_modules!();

/// Current onboard map label per key id (for remap panel).
static KEY_MAPS: LazyLock<Mutex<HashMap<i32, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn rust_socket() -> PathBuf {
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        return PathBuf::from(runtime).join("flydigi-vader4d-rs.sock");
    }
    PathBuf::from("/tmp/flydigi-vader4d-rs.sock")
}

fn rpc(cmd: Value) -> Result<Value, String> {
    rpc_timeout(cmd, Duration::from_secs(25))
}

fn rpc_timeout(cmd: Value, read_timeout: Duration) -> Result<Value, String> {
    let path = rust_socket();
    if !path.exists() {
        return Err(format!(
            "Rust daemon not running ({}) — start flydigi-vader4d",
            path.display()
        ));
    }
    let mut stream = UnixStream::connect(&path).map_err(|e| format!("connect: {e}"))?;
    let _ = stream.set_read_timeout(Some(read_timeout));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    stream
        .write_all(format!("{cmd}\n").as_bytes())
        .map_err(|e| format!("write: {e}"))?;
    let mut reader = BufReader::new(stream);
    let mut resp = String::new();
    reader
        .read_line(&mut resp)
        .map_err(|e| format!("read: {e}"))?;
    serde_json::from_str(resp.trim()).map_err(|e| format!("json: {e} ({resp})"))
}

fn f32_field(v: &Value, path: &str, default: f32) -> f32 {
    v.pointer(path)
        .and_then(Value::as_f64)
        .or_else(|| v.pointer(path).and_then(Value::as_u64).map(|u| u as f64))
        .unwrap_or(f64::from(default)) as f32
}

fn curve_from_json(cfg: &Value, path: &str, default_end: f32) -> CurveInfo {
    let base = cfg.pointer(path);
    CurveInfo {
        curve_type: base
            .and_then(|v| v.get("type"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as f32,
        zero: f32_field(cfg, &format!("{path}/zero"), 0.0),
        p0x: f32_field(cfg, &format!("{path}/p0x"), 63.0),
        p0y: f32_field(cfg, &format!("{path}/p0y"), 63.0),
        p1x: f32_field(cfg, &format!("{path}/p1x"), default_end),
        p1y: f32_field(cfg, &format!("{path}/p1y"), default_end),
        end: f32_field(cfg, &format!("{path}/end"), default_end),
        scale: 100.0,
    }
}

/// SS Trigger stroke = `curve.Zero` … `curve.End` (End kept == Point1_X).
/// Repair stale blobs where End < Zero by falling back to Point1_X.
fn trigger_from_json(cfg: &Value, path: &str) -> CurveInfo {
    let mut c = curve_from_json(cfg, path, 255.0);
    let mut start = c.zero.clamp(0.0, 255.0);
    let mut end = c.end.clamp(0.0, 255.0);
    if end < start {
        end = c.p1x.clamp(start, 255.0);
    }
    if end < start {
        std::mem::swap(&mut start, &mut end);
    }
    c.zero = start;
    c.end = end;
    c.p0x = start;
    c.p0y = start;
    c.p1x = end;
    c.p1y = end;
    c.curve_type = 0.0;
    c
}

/// SS3 `TriggerViewModel` stroke write: Zero/Point0 = start, End/Point1 = end.
fn trigger_stroke_json(start: u8, end: u8) -> Value {
    let (start, end) = if start <= end {
        (start, end)
    } else {
        (end, start)
    };
    json!({
        "type": 0,
        "zero": start,
        "p0x": start,
        "p0y": start,
        "p1x": end,
        "p1y": end,
        "end": end,
    })
}

fn apply_config(ui: &AppWindow, cfg: &Value) {
    ui.set_left_stick(curve_from_json(cfg, "/left_stick", 127.0));
    ui.set_right_stick(curve_from_json(cfg, "/right_stick", 127.0));
    ui.set_left_trigger(trigger_from_json(cfg, "/left_trigger"));
    ui.set_right_trigger(trigger_from_json(cfg, "/right_trigger"));
    if let Some(motor) = cfg.get("motor") {
        ui.set_grip_on(
            motor
                .get("main_switch")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        );
        ui.set_grip_scale(f32_field(motor, "/left/scale", 100.0));
    }
    if let Some(motion) = cfg.get("motion") {
        let map = motion
            .get("map_type")
            .and_then(Value::as_u64)
            .unwrap_or(0) as i32;
        ui.set_gyro_map(map);
        let sens = f32_field(motion, "/sens_x", 63.0);
        ui.set_gyro_sens(sens);
        // Re-arm host mouse if this profile stores MapType mouse.
        if map == 3 {
            let host_sens = (f64::from(sens) / 63.0) * 0.02;
            let _ = rpc(json!({
                "cmd": "gyro_mouse",
                "enable": true,
                "sens": host_sens,
                "deadzone": motion
                    .get("zero")
                    .and_then(Value::as_u64)
                    .unwrap_or(40)
                    .max(8) as i32
            }));
        }
    }
    if let Some(tm) = cfg.get("trigger_motor") {
        ui.set_trig_motor_on(
            tm.get("main_switch")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        );
        let mut scale = f32_field(tm, "/left/line/scale", 50.0);
        if scale < 1.0 {
            scale = 1.0;
        }
        ui.set_trig_motor_scale(scale.min(100.0));
        let mut amin = f32_field(tm, "/left/line/min", 30.0).clamp(1.0, 100.0);
        let mut amax = f32_field(tm, "/left/line/max", 80.0).clamp(1.0, 100.0);
        if amax < amin {
            std::mem::swap(&mut amin, &mut amax);
        }
        ui.set_trig_amp_min(amin);
        ui.set_trig_amp_max(amax);
    }
    if ui.get_device().support_adapt_trigger {
        if let Some(at) = cfg.get("auto_trigger") {
            let side = ui.get_trig_side();
            let path = if side == 0 {
                "/left/mode"
            } else {
                "/right/mode"
            };
            ui.set_trig_adapt_mode(
                at.pointer(path)
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    .min(5) as i32,
            );
        }
    }
    if let Some(keys) = cfg.get("keys").and_then(Value::as_array) {
        let mut maps = HashMap::new();
        for k in keys {
            let Some(id) = k.get("id").and_then(Value::as_u64) else {
                continue;
            };
            let name = k.get("name").and_then(Value::as_str).unwrap_or("?");
            let map = k.get("map_name").and_then(Value::as_str).unwrap_or(name);
            let remapped = k.get("remapped").and_then(Value::as_bool).unwrap_or(false);
            maps.insert(
                id as i32,
                if remapped {
                    format!("→ {map}")
                } else {
                    "(native)".into()
                },
            );
        }
        let sel = ui.get_selected_key_id();
        if let Some(label) = maps.get(&sel) {
            ui.set_selected_map(SharedString::from(label.clone()));
        }
        *KEY_MAPS.lock().unwrap() = maps;
    }
    if let Some(macros) = cfg.get("macros").and_then(Value::as_array) {
        let rows: Vec<SharedString> = macros
            .iter()
            .filter_map(|m| {
                let name = m.get("btn_name").and_then(Value::as_str).unwrap_or("?");
                let steps = m.get("steps").and_then(Value::as_array)?.len();
                Some(SharedString::from(format!("{name}  ·  {steps} steps")))
            })
            .collect();
        ui.set_macro_rows(ModelRc::new(VecModel::from(rows)));
    } else {
        ui.set_macro_rows(ModelRc::new(VecModel::<SharedString>::from(vec![])));
    }
}

fn refresh_all(ui: &AppWindow) {
    match rpc(json!({"cmd": "info"})) {
        Ok(v) if v.get("ok") == Some(&json!(true)) => {
            if let Some(info) = v.get("info") {
                let device_code = info
                    .get("device_code")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .or_else(|| {
                        info.get("device_id")
                            .and_then(Value::as_u64)
                            .and_then(|id| u8::try_from(id).ok())
                            .and_then(flydigi_core::device::code_from_device_id)
                            .map(str::to_owned)
                    })
                    .unwrap_or_else(|| "f4".into());
                let support_adapt = info
                    .get("support_adapt_trigger")
                    .and_then(Value::as_bool)
                    .unwrap_or_else(|| {
                        flydigi_core::device::support_adapt_trigger(&device_code)
                    });
                ui.set_device(DeviceInfo {
                    connected: info
                        .get("connected")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    name: SharedString::from({
                        let raw = info
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Vader 4 Pro");
                        // USB product string is noisy ("Flydigi Flydigi VADER4").
                        if raw.to_ascii_uppercase().contains("VADER") {
                            "Vader 4 Pro"
                        } else {
                            raw
                        }
                    }),
                    firmware: SharedString::from(
                        info.get("firmware")
                            .and_then(Value::as_str)
                            .unwrap_or("—"),
                    ),
                    battery: info.get("battery").and_then(Value::as_u64).unwrap_or(0) as i32,
                    transport: SharedString::from(
                        info.get("transport")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                    ),
                    device_code: SharedString::from(device_code),
                    support_adapt_trigger: support_adapt,
                });
                if let Some(slot) = info.get("slot").and_then(Value::as_u64) {
                    ui.set_profile_slot(slot as i32);
                }
                if let Some(upd) = info.get("fw_update") {
                    let available = upd
                        .get("available")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    ui.set_fw_update_available(available);
                    ui.set_fw_update_version(SharedString::from(
                        upd.get("version").and_then(Value::as_str).unwrap_or(""),
                    ));
                    let pad = upd
                        .get("pad_version")
                        .and_then(Value::as_str)
                        .unwrap_or("?");
                    let name = upd.get("name").and_then(Value::as_str).unwrap_or("");
                    ui.set_fw_update_label(SharedString::from(if name.is_empty() {
                        format!("pad {pad} → update available")
                    } else {
                        format!("{name} · pad {pad}")
                    }));
                } else {
                    ui.set_fw_update_available(false);
                    ui.set_fw_update_version(SharedString::from(""));
                    ui.set_fw_update_label(SharedString::from(""));
                }
            }
            ui.set_status(SharedString::from(""));
        }
        Ok(v) => ui.set_status(SharedString::from(
            v.get("error")
                .and_then(Value::as_str)
                .unwrap_or("info failed"),
        )),
        Err(e) => ui.set_status(SharedString::from(e)),
    }
    match rpc(json!({"cmd": "func_config_get"})) {
        Ok(v) if v.get("ok") == Some(&json!(true)) => {
            if let Some(rate) = v
                .pointer("/func/return_rate")
                .and_then(Value::as_u64)
            {
                ui.set_report_rate(rate as i32);
            }
            if let Some(mins) = v.pointer("/func/sleep_time").and_then(Value::as_u64) {
                ui.set_sleep_minutes(mins as i32);
            }
            if let Some(b) = v
                .pointer("/func/trigger_jitter_off")
                .and_then(Value::as_bool)
            {
                // wire flag is "jitter eliminated" (on when true in our parse)
                ui.set_trigger_jitter(b);
            }
            if let Some(b) = v
                .pointer("/func/joy_auto_correct")
                .and_then(Value::as_bool)
            {
                ui.set_joy_auto_correct(b);
            }
            if let Some(b) = v.pointer("/func/js_rebounce").and_then(Value::as_bool) {
                ui.set_js_rebounce(b);
            }
        }
        _ => {}
    }
    match rpc(json!({"cmd": "actions_get"})) {
        Ok(v) if v.get("ok") == Some(&json!(true)) => {
            if let Some(keys) = v.get("keys").and_then(Value::as_array) {
                let names: Vec<SharedString> = keys
                    .iter()
                    .filter_map(|k| k.as_str().map(SharedString::from))
                    .collect();
                ui.set_host_key_choices(ModelRc::new(VecModel::from(names)));
            }
        }
        _ => {}
    }

    if let Ok(v) = rpc(json!({"cmd": "current_slot"})) {
        if let Some(slot) = v.get("slot").and_then(Value::as_u64) {
            ui.set_profile_slot(slot as i32);
        }
    }

    match rpc(json!({"cmd": "config_get", "refresh": true})) {
        Ok(v) if v.get("ok") == Some(&json!(true)) => {
            if let Some(cfg) = v.get("config") {
                apply_config(ui, cfg);
            }
            if let Some(slot) = v.get("slot").and_then(Value::as_u64) {
                ui.set_profile_slot(slot as i32);
            }
        }
        Ok(v) => ui.set_status(SharedString::from(
            v.get("error")
                .and_then(Value::as_str)
                .unwrap_or("config_get failed"),
        )),
        Err(e) => ui.set_status(SharedString::from(e)),
    }

    if let Ok(v) = rpc(json!({"cmd": "led_get"})) {
        if let Some(led) = v.get("led") {
            ui.set_led(LedInfo {
                mode: led.get("mode").and_then(Value::as_u64).unwrap_or(5) as i32,
                r: led.get("r").and_then(Value::as_u64).unwrap_or(0) as f32,
                g: led.get("g").and_then(Value::as_u64).unwrap_or(0) as f32,
                b: led.get("b").and_then(Value::as_u64).unwrap_or(0) as f32,
                brightness: led
                    .get("brightness")
                    .and_then(Value::as_u64)
                    .unwrap_or(50) as f32,
                speed: led.get("speed").and_then(Value::as_u64).unwrap_or(50) as f32,
            });
        }
    }

    refresh_host_profiles(ui);
}

fn curve_json(c: &CurveInfo) -> Value {
    json!({
        "type": c.curve_type as u8,
        "zero": c.zero as u8,
        "p0x": c.p0x as u8,
        "p0y": c.p0y as u8,
        "p1x": c.p1x as u8,
        "p1y": c.p1y as u8,
        "end": c.end as u8,
    })
}

fn refresh_host_profiles(ui: &AppWindow) {
    match rpc(json!({"cmd": "host_profile_list"})) {
        Ok(v) if v.get("ok") == Some(&json!(true)) => {
            let names: Vec<SharedString> = v
                .get("profiles")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(SharedString::from))
                        .collect()
                })
                .unwrap_or_default();
            let idx = ui.get_host_profile_index().clamp(
                0,
                names.len().saturating_sub(1) as i32,
            );
            ui.set_host_profiles(slint::ModelRc::new(slint::VecModel::from(names)));
            ui.set_host_profile_index(idx);
        }
        _ => {}
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ui = AppWindow::new()?;

    let ui_weak = ui.as_weak();
    ui.on_refresh(move || {
        if let Some(ui) = ui_weak.upgrade() {
            refresh_all(&ui);
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_switch_profile(move |slot| {
        if let Some(ui) = ui_weak.upgrade() {
            ui.set_profile_slot(slot);
            match rpc(json!({"cmd": "switch_slot", "slot": slot})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    if let Some(cfg) = v.get("config") {
                        apply_config(&ui, cfg);
                    }
                    if let Some(s) = v.get("slot").and_then(Value::as_u64) {
                        ui.set_profile_slot(s as i32);
                    }
                    ui.set_status(SharedString::from(format!("profile slot {slot}")));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("switch failed"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_refresh_host_profiles(move || {
        if let Some(ui) = ui_weak.upgrade() {
            refresh_host_profiles(&ui);
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_save_host_profile(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let slot = ui.get_profile_slot();
            let name = format!(
                "slot{slot}-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0)
            );
            match rpc(json!({"cmd": "host_profile_save", "name": name})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    let saved = v
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("profile");
                    refresh_host_profiles(&ui);
                    ui.set_status(SharedString::from(format!("saved host profile {saved}")));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("host save failed"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_load_host_profile(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let names = ui.get_host_profiles();
            let idx = ui.get_host_profile_index();
            if idx < 0 || idx as usize >= names.row_count() {
                ui.set_status(SharedString::from("pick a host profile"));
                return;
            }
            let name = names.row_data(idx as usize).unwrap_or_default();
            match rpc(json!({"cmd": "host_profile_load", "name": name.to_string()})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    if let Some(cfg) = v.get("config") {
                        apply_config(&ui, cfg);
                    }
                    ui.set_status(SharedString::from(format!("loaded host profile {name}")));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("host load failed"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_common(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let on = ui.get_grip_on();
            let scale = ui.get_grip_scale() as u8;
            match rpc(json!({
                "cmd": "config_set_motor",
                "main_switch": on,
                "left": {"scale": scale},
                "right": {"scale": scale},
                "save_flash": true
            })) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    ui.set_status(SharedString::from("vibration saved"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_report_rate(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let rate = ui.get_report_rate() as u8;
            match rpc(json!({"cmd": "report_rate_set", "rate": rate})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    let hz = v.get("hz").and_then(Value::as_u64).unwrap_or(0);
                    if let Some(r) = v.get("return_rate").and_then(Value::as_u64) {
                        ui.set_report_rate(r as i32);
                    }
                    ui.set_status(SharedString::from(format!("report rate {hz} Hz")));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_sleep_time(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let minutes = ui.get_sleep_minutes() as u8;
            match rpc(json!({"cmd": "sleep_time_set", "minutes": minutes})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    if let Some(m) = v.get("sleep_time").and_then(Value::as_u64) {
                        ui.set_sleep_minutes(m as i32);
                    }
                    ui.set_status(SharedString::from(if minutes == 0 {
                        "sleep never".into()
                    } else {
                        format!("sleep {minutes} min")
                    }));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_led(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let led = ui.get_led();
            match rpc(json!({
                "cmd": "led_set",
                "mode": led.mode,
                "r": led.r as u8,
                "g": led.g as u8,
                "b": led.b as u8,
                "brightness": led.brightness as u8,
                "speed": led.speed as u8
            })) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    ui.set_status(SharedString::from("light applied"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_joystick(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let side = ui.get_joy_side();
            let body = if side == 0 {
                json!({
                    "cmd": "config_set_sticks",
                    "left_stick": curve_json(&ui.get_left_stick()),
                    "save_flash": true
                })
            } else {
                json!({
                    "cmd": "config_set_sticks",
                    "right_stick": curve_json(&ui.get_right_stick()),
                    "save_flash": true
                })
            };
            match rpc(body) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    ui.set_status(SharedString::from("joystick saved"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_trigger(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let side = ui.get_trig_side();
            let (start, end) = if side == 0 {
                let t = ui.get_left_trigger();
                (t.zero as u8, t.end as u8)
            } else {
                let t = ui.get_right_trigger();
                (t.zero as u8, t.end as u8)
            };
            let stroke = trigger_stroke_json(start, end);
            let mut body = if side == 0 {
                json!({
                    "cmd": "config_set_feel",
                    "left_trigger": stroke.clone(),
                    "save_flash": true
                })
            } else {
                json!({
                    "cmd": "config_set_feel",
                    "right_trigger": stroke.clone(),
                    "save_flash": true
                })
            };
            let scale = ui.get_trig_motor_scale().clamp(1.0, 100.0) as u8;
            let mut amin = ui.get_trig_amp_min().clamp(1.0, 100.0) as u8;
            let mut amax = ui.get_trig_amp_max().clamp(1.0, 100.0) as u8;
            if amax < amin {
                std::mem::swap(&mut amin, &mut amax);
            }
            // SS syncs vibration intensity + amplitude across both triggers.
            body["trigger_motor"] = json!({
                "main_switch": ui.get_trig_motor_on(),
                "left": {"scale": scale, "min": amin, "max": amax},
                "right": {"scale": scale, "min": amin, "max": amax},
            });
            if ui.get_device().support_adapt_trigger {
                let mode = ui.get_trig_adapt_mode();
                body["auto_trigger"] = json!({
                    "left": {"mode": mode},
                    "right": {"mode": mode}
                });
            }
            match rpc(body) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    // Refresh UI curves from what we wrote so L/R stay consistent.
                    if side == 0 {
                        ui.set_left_trigger(trigger_from_json(
                            &json!({"left_trigger": stroke}),
                            "/left_trigger",
                        ));
                    } else {
                        ui.set_right_trigger(trigger_from_json(
                            &json!({"right_trigger": stroke}),
                            "/right_trigger",
                        ));
                    }
                    ui.set_trig_amp_min(f32::from(amin));
                    ui.set_trig_amp_max(f32::from(amax));
                    ui.set_status(SharedString::from("trigger saved"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_gyro(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let map = ui.get_gyro_map();
            let sens = ui.get_gyro_sens() as u8;
            // Host mouse: scale so UI mid (63) ≈ 0.02 (previous default).
            let host_sens = (f64::from(sens) / 63.0) * 0.02;
            match rpc(json!({
                "cmd": "gyro_mouse",
                "enable": map == 3,
                "sens": host_sens,
                "deadzone": 40
            })) {
                Ok(v) if v.get("ok") != Some(&json!(true)) && map == 3 => {
                    ui.set_status(SharedString::from(
                        v.get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("gyro mouse failed"),
                    ));
                    return;
                }
                Err(e) if map == 3 => {
                    ui.set_status(SharedString::from(e));
                    return;
                }
                _ => {}
            }
            match rpc(json!({
                "cmd": "config_set_motion",
                "motion": {
                    "map_type": map,
                    "sens_x": sens,
                    "sens_y": sens
                },
                "save_flash": true
            })) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    ui.set_status(SharedString::from(if map == 3 {
                        "gyro → mouse (host) saved"
                    } else {
                        "gyro saved"
                    }));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_host_action(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let id = ui.get_selected_key_id();
            if id < 0 {
                ui.set_status(SharedString::from("select a button first"));
                return;
            }
            let mode = ui.get_host_action_mode();
            let ka = ui.get_host_key_a().to_string();
            let kb = ui.get_host_key_b().to_string();
            let mut keys = vec![ka];
            if mode == 2 && !kb.is_empty() {
                keys.insert(0, kb);
            }
            let mode_s = match mode {
                2 => "combo",
                3 => "macro",
                _ => "keyboard",
            };
            let mut actions = json!({});
            if let Ok(v) = rpc(json!({"cmd": "actions_get"})) {
                if let Some(a) = v.get("actions").cloned() {
                    actions = a;
                }
            }
            let mut entry = json!({"mode": mode_s, "keys": keys});
            if mode == 3 {
                entry["hold_ms"] = json!(ui.get_host_macro_hold_ms() as u64);
                entry["delay_ms"] = json!(ui.get_host_macro_delay_ms() as u64);
                entry["trigger"] = json!("once");
            }
            actions[id.to_string()] = entry;
            match rpc(json!({"cmd": "actions_set", "actions": actions})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    let _ = rpc(json!({
                        "cmd": "config_set_keys",
                        "keys": [{"id": id, "map_id": 254, "turbo_type": 0, "turbo": 0}],
                        "save_flash": true
                    }));
                    ui.set_status(SharedString::from(format!("host {mode_s} on key {id}")));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_onboard_macro(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let id = ui.get_selected_key_id();
            if id < 0 {
                ui.set_status(SharedString::from("select a button first"));
                return;
            }
            let target = ui.get_onboard_macro_target().clamp(0, 21) as u8;
            let hold = (ui.get_onboard_macro_hold_ms() as u32).max(16);
            let mut macros = Vec::new();
            if let Ok(v) = rpc(json!({"cmd": "config_get"})) {
                if let Some(arr) = v
                    .get("config")
                    .and_then(|c| c.get("macros"))
                    .and_then(Value::as_array)
                {
                    for m in arr {
                        if m.get("btn").and_then(Value::as_u64) != Some(id as u64) {
                            macros.push(m.clone());
                        }
                    }
                }
            }
            macros.push(json!({
                "btn": id,
                "trigger_type": 0,
                "steps": [
                    {"time_ms": 0, "btn": target, "state": 1},
                    {"time_ms": hold, "btn": target, "state": 0},
                ]
            }));
            if macros.len() > 5 {
                ui.set_status(SharedString::from("onboard macros max 5 — clear one first"));
                return;
            }
            match rpc(json!({"cmd": "config_set_macros", "macros": macros, "save_flash": true})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    if let Some(cfg) = v.get("config") {
                        apply_config(&ui, cfg);
                    }
                    ui.set_status(SharedString::from(format!(
                        "onboard macro on key {id} → btn {target}"
                    )));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_clear_onboard_macro(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let id = ui.get_selected_key_id();
            if id < 0 {
                return;
            }
            let mut macros = Vec::new();
            if let Ok(v) = rpc(json!({"cmd": "config_get"})) {
                if let Some(arr) = v
                    .get("config")
                    .and_then(|c| c.get("macros"))
                    .and_then(Value::as_array)
                {
                    for m in arr {
                        if m.get("btn").and_then(Value::as_u64) != Some(id as u64) {
                            macros.push(m.clone());
                        }
                    }
                }
            }
            match rpc(json!({"cmd": "config_set_macros", "macros": macros, "save_flash": true})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    if let Some(cfg) = v.get("config") {
                        apply_config(&ui, cfg);
                    }
                    ui.set_status(SharedString::from("onboard macro cleared"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_open_manual(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let url = "https://shops.flydigi.com/pages/flydigi-vader-4-pro-gaming-controller-user-manual";
            match std::process::Command::new("xdg-open").arg(url).spawn() {
                Ok(_) => ui.set_status(SharedString::from("opened official manual")),
                Err(e) => ui.set_status(SharedString::from(format!("open manual: {e}"))),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_clear_host_action(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let id = ui.get_selected_key_id();
            if id < 0 {
                return;
            }
            let mut actions = json!({});
            if let Ok(v) = rpc(json!({"cmd": "actions_get"})) {
                if let Some(a) = v.get("actions").cloned() {
                    actions = a;
                }
            }
            if let Some(obj) = actions.as_object_mut() {
                obj.remove(&id.to_string());
            }
            let _ = rpc(json!({"cmd": "actions_set", "actions": actions}));
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_reset_all_mapping(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let _ = rpc(json!({"cmd": "actions_set", "actions": {}}));
            match rpc(json!({"cmd": "reset_key_mapping"})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    if let Some(cfg) = v.get("config") {
                        apply_config(&ui, cfg);
                    }
                    ui.set_status(SharedString::from("all mappings reset"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_func_flags(move || {
        if let Some(ui) = ui_weak.upgrade() {
            for (which, en) in [
                ("trigger_jitter", ui.get_trigger_jitter()),
                ("joy_auto_correct", ui.get_joy_auto_correct()),
                ("js_rebounce", ui.get_js_rebounce()),
            ] {
                let _ = rpc(json!({"cmd": "func_flag_set", "which": which, "enabled": en}));
            }
            ui.set_status(SharedString::from("stick helpers applied"));
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_joystick_reset(move || {
        if let Some(ui) = ui_weak.upgrade() {
            match rpc(json!({"cmd": "joystick_reset"})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    ui.set_status(SharedString::from("stick calibrate sent"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_apply_keys(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let id = ui.get_selected_key_id();
            if id < 0 {
                ui.set_status(SharedString::from("select a button first"));
                return;
            }
            let map_id = ui.get_remap_target();
            let turbo = ui.get_remap_turbo();
            match rpc(json!({
                "cmd": "config_set_keys",
                "keys": [{
                    "id": id,
                    "map_id": map_id,
                    "turbo_type": if turbo { 1 } else { 0 },
                    "turbo": if turbo { 1 } else { 0 }
                }],
                "save_flash": true
            })) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    if let Some(cfg) = v.get("config") {
                        apply_config(&ui, cfg);
                    }
                    ui.set_status(SharedString::from("button remap saved"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("fail"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_rumble_test(move || {
        if let Some(ui) = ui_weak.upgrade() {
            // Map grip intensity % → OUT lo/hi. SS default test is 112 (~44%);
            // Strong is 255. At 100% use Strong so the slider matches feel.
            let scale = ui.get_grip_scale().clamp(0.0, 100.0) / 100.0;
            let level = (255.0 * scale).round().clamp(0.0, 255.0) as u8;
            match rpc(json!({
                "cmd": "rumble",
                "low": level,
                "high": level,
                "duration_ms": 2000
            })) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    ui.set_status(SharedString::from(format!(
                        "rumble 2s @ {level}/255 ({:.0}%)",
                        scale * 100.0
                    )));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("rumble failed"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_firmware_install(move || {
        if let Some(ui) = ui_weak.upgrade() {
            if !ui.get_fw_update_available() {
                ui.set_status(SharedString::from("no firmware update available"));
                return;
            }
            ui.set_status(SharedString::from(
                "installing firmware (~40s, keep USB)…",
            ));
            match rpc_timeout(
                json!({
                    "cmd": "firmware_flash",
                    "confirm": "FLASH",
                    "skip_preflight": false
                }),
                Duration::from_secs(180),
            ) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    ui.set_fw_update_available(false);
                    let msg = v
                        .get("flash")
                        .and_then(Value::as_str)
                        .unwrap_or("flash ok");
                    ui.set_status(SharedString::from(format!(
                        "{msg} — wait for pad reconnect"
                    )));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("flash failed"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_select_key(move |name, key_id| {
        if let Some(ui) = ui_weak.upgrade() {
            ui.set_selected_key(name);
            ui.set_selected_key_id(key_id);
            let map = KEY_MAPS
                .lock()
                .unwrap()
                .get(&key_id)
                .cloned()
                .unwrap_or_else(|| "(native)".into());
            ui.set_selected_map(SharedString::from(map));
            if (0..22).contains(&key_id) {
                ui.set_remap_target(key_id);
            }
        }
    });

    let live_ui = ui.as_weak();
    let stop = Arc::new(Mutex::new(false));
    let stop_t = Arc::clone(&stop);
    std::thread::spawn(move || {
        let path = rust_socket();
        loop {
            if *stop_t.lock().unwrap() {
                break;
            }
            let Ok(mut stream) = UnixStream::connect(&path) else {
                std::thread::sleep(Duration::from_millis(500));
                continue;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            if stream.write_all(b"{\"cmd\":\"subscribe\"}\n").is_err() {
                continue;
            }
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            let mut last_sig = String::new();
            let mut last_ui = std::time::Instant::now() - Duration::from_secs(1);
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                if line.contains("\"event\":\"report\"") {
                    // Throttle UI updates (~45 Hz) and skip identical frames.
                    let sig = line.clone();
                    if sig == last_sig || last_ui.elapsed() < Duration::from_millis(22) {
                        line.clear();
                        continue;
                    }
                    last_sig = sig;
                    last_ui = std::time::Instant::now();
                    if let Ok(v) = serde_json::from_str::<Value>(line.trim()) {
                        let ui = live_ui.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui.upgrade() {
                                let n = |k: &str| {
                                    v.get(k).and_then(Value::as_i64).unwrap_or(0) as f32 / 32767.0
                                };
                                let btns = v.get("buttons").cloned().unwrap_or(json!({}));
                                let pressed = |k: &str| {
                                    btns.get(k).and_then(Value::as_bool).unwrap_or(false)
                                };
                                let hat_x = v.get("hat_x").and_then(Value::as_i64).unwrap_or(0);
                                let hat_y = v.get("hat_y").and_then(Value::as_i64).unwrap_or(0);
                                let up = hat_y < 0;
                                let down = hat_y > 0;
                                let left = hat_x < 0;
                                let right = hat_x > 0;
                                let live = LivePad {
                                    lx: n("lx"),
                                    ly: n("ly"),
                                    rx: n("rx"),
                                    ry: n("ry"),
                                    lt: v.get("lt").and_then(Value::as_u64).unwrap_or(0) as f32
                                        / 255.0,
                                    rt: v.get("rt").and_then(Value::as_u64).unwrap_or(0) as f32
                                        / 255.0,
                                    a: pressed("a"),
                                    b: pressed("b"),
                                    x: pressed("x"),
                                    y: pressed("y"),
                                    lb: pressed("lb"),
                                    rb: pressed("rb"),
                                    up,
                                    down,
                                    left,
                                    right,
                                    select: pressed("select"),
                                    start: pressed("start"),
                                    c: pressed("c"),
                                    z: pressed("z"),
                                    ls: pressed("ls"),
                                    rs: pressed("rs"),
                                    m1: pressed("m1"),
                                    m2: pressed("m2"),
                                    m3: pressed("m3"),
                                    m4: pressed("m4"),
                                    fn_btn: pressed("fn"),
                                    home: pressed("guide"),
                                };
                                let mut names: Vec<&str> = Vec::new();
                                if live.up {
                                    names.push("↑");
                                }
                                if live.right {
                                    names.push("→");
                                }
                                if live.down {
                                    names.push("↓");
                                }
                                if live.left {
                                    names.push("←");
                                }
                                if live.a {
                                    names.push("A");
                                }
                                if live.b {
                                    names.push("B");
                                }
                                if live.x {
                                    names.push("X");
                                }
                                if live.y {
                                    names.push("Y");
                                }
                                if live.lb {
                                    names.push("LB");
                                }
                                if live.rb {
                                    names.push("RB");
                                }
                                let lt_label;
                                if live.lt > 0.02 {
                                    lt_label = format!("LT {:.0}%", live.lt * 100.0);
                                    names.push(lt_label.as_str());
                                }
                                let rt_label;
                                if live.rt > 0.02 {
                                    rt_label = format!("RT {:.0}%", live.rt * 100.0);
                                    names.push(rt_label.as_str());
                                }
                                if live.select {
                                    names.push("Select");
                                }
                                if live.start {
                                    names.push("Start");
                                }
                                if live.c {
                                    names.push("C");
                                }
                                if live.z {
                                    names.push("Z");
                                }
                                if live.ls {
                                    names.push("L3");
                                }
                                if live.rs {
                                    names.push("R3");
                                }
                                if live.m1 {
                                    names.push("M1");
                                }
                                if live.m2 {
                                    names.push("M2");
                                }
                                if live.m3 {
                                    names.push("M3");
                                }
                                if live.m4 {
                                    names.push("M4");
                                }
                                if live.fn_btn {
                                    names.push("Fn");
                                }
                                if live.home {
                                    names.push("Home");
                                }
                                ui.set_pressed_label(SharedString::from(names.join("  ")));
                                ui.set_live(live);
                            }
                        });
                    }
                }
                line.clear();
                if *stop_t.lock().unwrap() {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });

    refresh_all(&ui);
    let r = ui.run();
    *stop.lock().unwrap() = true;
    r?;
    Ok(())
}
