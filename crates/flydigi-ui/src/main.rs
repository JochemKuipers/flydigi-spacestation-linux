//! Space Station Linux UI — talks only to the Rust daemon (`flydigi-vader4d-rs.sock`).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use serde_json::{json, Value};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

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
    let path = rust_socket();
    if !path.exists() {
        return Err(format!(
            "Rust daemon not running ({}) — start flydigi-vader4d",
            path.display()
        ));
    }
    let mut stream = UnixStream::connect(&path).map_err(|e| format!("connect: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(25)));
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

fn apply_config(ui: &AppWindow, cfg: &Value) {
    ui.set_left_stick(curve_from_json(cfg, "/left_stick", 127.0));
    ui.set_right_stick(curve_from_json(cfg, "/right_stick", 127.0));
    ui.set_left_trigger(curve_from_json(cfg, "/left_trigger", 255.0));
    ui.set_right_trigger(curve_from_json(cfg, "/right_trigger", 255.0));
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
        ui.set_gyro_map(
            motion
                .get("map_type")
                .and_then(Value::as_u64)
                .unwrap_or(0) as i32,
        );
        ui.set_gyro_sens(f32_field(motion, "/sens_x", 63.0));
    }
    if let Some(tm) = cfg.get("trigger_motor") {
        ui.set_trig_motor_on(
            tm.get("main_switch")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        );
        ui.set_trig_motor_scale(f32_field(tm, "/left/line/scale", 100.0));
    }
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
                .min(4) as i32,
        );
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
                ui.set_device(DeviceInfo {
                    connected: info
                        .get("connected")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    name: SharedString::from(
                        info.get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("Vader 4 Pro"),
                    ),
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
                });
                if let Some(slot) = info.get("slot").and_then(Value::as_u64) {
                    ui.set_profile_slot(slot as i32);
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
            let scale = ui.get_trig_motor_scale() as u8;
            let mut body = if side == 0 {
                json!({
                    "cmd": "config_set_feel",
                    "left_trigger": curve_json(&ui.get_left_trigger()),
                    "save_flash": true
                })
            } else {
                json!({
                    "cmd": "config_set_feel",
                    "right_trigger": curve_json(&ui.get_right_trigger()),
                    "save_flash": true
                })
            };
            body["trigger_motor"] = json!({
                "main_switch": ui.get_trig_motor_on(),
                "left": {"scale": scale},
                "right": {"scale": scale},
            });
            let mode = ui.get_trig_adapt_mode();
            body["auto_trigger"] = if side == 0 {
                json!({"left": {"mode": mode}, "right": {"mode": mode}})
            } else {
                json!({"left": {"mode": mode}, "right": {"mode": mode}})
            };
            match rpc(body) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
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
            let _ = rpc(json!({
                "cmd": "gyro_mouse",
                "enable": map == 3,
                "sens": 0.02
            }));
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
                    ui.set_status(SharedString::from("gyro saved"));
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
            // SS3 getTestMotorCommand default uses 112/112 for 2s.
            match rpc(json!({"cmd":"rumble","low":112,"high":112,"duration_ms":2000})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    ui.set_status(SharedString::from("rumble 2s"));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error").and_then(Value::as_str).unwrap_or("rumble failed"),
                )),
                Err(e) => ui.set_status(SharedString::from(e)),
            }
        }
    });

    let ui_weak = ui.as_weak();
    ui.on_firmware_check(move || {
        if let Some(ui) = ui_weak.upgrade() {
            match rpc(json!({"cmd": "firmware_catalog"})) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    let fw = v.get("firmware").cloned().unwrap_or(json!({}));
                    let ver = fw.get("version").and_then(Value::as_str).unwrap_or("?");
                    let name = fw.get("name").and_then(Value::as_str).unwrap_or("");
                    ui.set_status(SharedString::from(format!(
                        "catalog {ver} {name} (flash gated)"
                    )));
                }
                Ok(v) => ui.set_status(SharedString::from(
                    v.get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("catalog failed"),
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
