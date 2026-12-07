//! Newline-delimited JSON control plane (Rust daemon only).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tracing::{info, warn};

use std::sync::Mutex;

use crate::button_actions::ActionPlayer;
use crate::state::{HidRequest, SharedState};

pub type ActionsHandle = Arc<Mutex<ActionPlayer>>;

pub fn serve(path: &Path, state: SharedState, actions: ActionsHandle) -> std::io::Result<()> {
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let listener = UnixListener::bind(path)?;
    info!(?path, "ipc listening");
    for conn in listener.incoming() {
        match conn {
            Ok(stream) => {
                let state = Arc::clone(&state);
                let actions = Arc::clone(&actions);
                std::thread::spawn(move || {
                    if let Err(e) = handle_client(stream, state, actions) {
                        warn!(error = %e, "ipc client error");
                    }
                });
            }
            Err(e) => warn!(error = %e, "ipc accept failed"),
        }
    }
    Ok(())
}

fn submit(state: &SharedState, req: HidRequest) -> Value {
    submit_timeout(state, req, Duration::from_secs(20))
}

fn submit_timeout(state: &SharedState, req: HidRequest, timeout: Duration) -> Value {
    let (lock, cv) = &**state;
    let mut st = lock.lock().expect("state");
    if !st.connected {
        return json!({"ok": false, "error": "pad not connected"});
    }
    if st.pending.is_some() {
        return json!({"ok": false, "error": "busy"});
    }
    st.pending = Some(req);
    st.pending_result = None;
    cv.notify_all();
    let deadline = std::time::Instant::now() + timeout;
    while st.pending_result.is_none() {
        let now = std::time::Instant::now();
        if now >= deadline {
            // Do not clear `pending` — HID thread may still be running (OTA).
            return json!({"ok": false, "error": "hid op timeout"});
        }
        let (guard, wait) = cv
            .wait_timeout(st, deadline.saturating_duration_since(now))
            .expect("cv");
        st = guard;
        if wait.timed_out() && st.pending_result.is_none() {
            return json!({"ok": false, "error": "hid op timeout"});
        }
    }
    st.pending_result
        .take()
        .unwrap_or_else(|| json!({"ok": false, "error": "no result"}))
}

fn handle_client(
    stream: UnixStream,
    state: SharedState,
    actions: ActionsHandle,
) -> std::io::Result<()> {
    let mut writer = stream.try_clone()?;
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(writer, "{}", json!({"ok": false, "error": e.to_string()}));
                continue;
            }
        };
        let cmd = req.get("cmd").and_then(Value::as_str).unwrap_or("");
        let resp = match cmd {
            "ping" => json!({"ok": true, "pong": true}),
            "info" => {
                // Dongle RF often misses the one-shot connect probe; block briefly
                // so UI Refresh / startup sees fw + battery before config reads.
                let need_probe = {
                    let (lock, _) = &*state;
                    let st = lock.lock().expect("state");
                    st.connected && st.firmware.is_none()
                };
                if need_probe {
                    let _ = submit_timeout(
                        &state,
                        HidRequest::DeviceInfoGet,
                        Duration::from_secs(2),
                    );
                }
                let (lock, _) = &*state;
                let st = lock.lock().expect("state");
                json!({"ok": true, "info": st.info_json()})
            }
            "config_get" => {
                let refresh = req.get("refresh").and_then(Value::as_bool).unwrap_or(false);
                if !refresh {
                    let (lock, _) = &*state;
                    let st = lock.lock().expect("state");
                    if let Some(blob) = st.cfg_raw.as_ref() {
                        let summary = crate::config_io::config_summary_json(blob);
                        drop(st);
                        let _ = writeln!(writer, "{}", json!({"ok": true, "config": summary}));
                        continue;
                    }
                }
                submit(&state, HidRequest::ConfigGet)
            }
            // SS Joystick / Trigger / Common / Gyro patches
            "config_set_sticks" | "config_set_feel" | "config_set_motor"
            | "config_set_motion" | "config_set_keys" => submit(
                &state,
                HidRequest::ConfigPatch {
                    body: req.clone(),
                    save_flash: req.get("save_flash").and_then(Value::as_bool).unwrap_or(true),
                },
            ),
            "config_set_macros" => submit(
                &state,
                HidRequest::ConfigSetMacros {
                    macros: req.get("macros").cloned().unwrap_or(json!([])),
                    save_flash: req.get("save_flash").and_then(Value::as_bool).unwrap_or(true),
                },
            ),
            "probe_partial_flash" => submit(&state, HidRequest::ProbePartialFlash),
            "rumble" => submit(
                &state,
                HidRequest::Rumble {
                    low: req.get("low").and_then(Value::as_u64).unwrap_or(0) as u8,
                    high: req.get("high").and_then(Value::as_u64).unwrap_or(0) as u8,
                    duration_ms: req.get("duration_ms").and_then(Value::as_u64).unwrap_or(1500),
                },
            ),
            "read_random_id" => submit(&state, HidRequest::ReadRandomId),
            "led_get" => submit(&state, HidRequest::LedGet),
            "led_set" => submit(
                &state,
                HidRequest::LedSet {
                    mode: req.get("mode").and_then(Value::as_u64).unwrap_or(5) as u8,
                    r: req.get("r").and_then(Value::as_u64).unwrap_or(0) as u8,
                    g: req.get("g").and_then(Value::as_u64).unwrap_or(0) as u8,
                    b: req.get("b").and_then(Value::as_u64).unwrap_or(0) as u8,
                    brightness: req.get("brightness").and_then(Value::as_u64).unwrap_or(80) as u8,
                    speed: req.get("speed").and_then(Value::as_u64).unwrap_or(50) as u8,
                    partial: req.get("partial").and_then(Value::as_bool).unwrap_or(false),
                },
            ),
            "gyro_mouse" => submit(
                &state,
                HidRequest::GyroMouse {
                    enable: req.get("enable").and_then(Value::as_bool).unwrap_or(false),
                    sens: req.get("sens").and_then(Value::as_f64),
                    deadzone: req
                        .get("deadzone")
                        .and_then(Value::as_i64)
                        .map(|v| v as i32),
                },
            ),
            "func_config_get" => submit(&state, HidRequest::FuncConfigGet),
            "report_rate_set" => {
                let rate = req.get("rate").and_then(Value::as_u64).unwrap_or(0) as u8;
                let hz = req.get("hz").and_then(Value::as_u64);
                let rate = if rate == 0 {
                    hz.and_then(|h| flydigi_core::func_config::hz_to_rate(h as u16))
                        .unwrap_or(0)
                } else {
                    rate
                };
                submit(&state, HidRequest::ReportRateSet { rate })
            }
            "sleep_time_set" => {
                let minutes = req.get("minutes").and_then(Value::as_u64).unwrap_or(0) as u8;
                submit(&state, HidRequest::SleepTimeSet { minutes })
            }
            "func_flag_set" => {
                let which = req
                    .get("which")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let enabled = req
                    .get("enabled")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                submit(&state, HidRequest::FuncFlagSet { which, enabled })
            }
            "joystick_reset" => submit(&state, HidRequest::JoystickReset),
            "reset_key_mapping" => submit(&state, HidRequest::ResetKeyMapping),
            "actions_get" => {
                let a = actions.lock().expect("actions");
                json!({
                    "ok": true,
                    "actions": a.actions_json(),
                    "path": a.path().display().to_string(),
                    "keys": ActionPlayer::keyboard_choices_json(),
                })
            }
            "actions_set" => {
                let body = req.get("actions").cloned().unwrap_or(json!({}));
                let mut a = actions.lock().expect("actions");
                match a.save(&body) {
                    Ok(()) => json!({"ok": true, "actions": a.actions_json()}),
                    Err(e) => json!({"ok": false, "error": e}),
                }
            }
            "firmware_catalog" => submit(&state, HidRequest::FirmwareCatalog),
            "firmware_preflight" => submit(&state, HidRequest::FirmwarePreflight),
            "firmware_abort" => submit(&state, HidRequest::FirmwareAbort),
            "firmware_flash" => {
                let confirm = req
                    .get("confirm")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let path = req
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                let skip_preflight = req
                    .get("skip_preflight")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                // Full Telink write is ~35–45s on this pad; keep waiter alive.
                submit_timeout(
                    &state,
                    HidRequest::FirmwareFlash {
                        confirm,
                        path,
                        skip_preflight,
                    },
                    Duration::from_secs(120),
                )
            }
            "current_slot" => submit(&state, HidRequest::CurrentSlot),
            "switch_slot" => {
                let config_id = req.get("slot").and_then(Value::as_u64).unwrap_or(0) as u8;
                submit(&state, HidRequest::SwitchSlot { config_id })
            }
            "host_profile_list" => crate::profiles::list_profiles(),
            "host_profile_save" => {
                let name = req
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                submit(&state, HidRequest::HostProfileSave { name })
            }
            "host_profile_load" => {
                let name = req
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                submit(&state, HidRequest::HostProfileLoad { name })
            }
            "subscribe" => {
                let _ = writeln!(writer, "{}", json!({"ok": true}));
                loop {
                    let ev = {
                        let (lock, _) = &*state;
                        let st = lock.lock().expect("state");
                        st.last_report_json()
                    };
                    if let Some(ev) = ev {
                        if writeln!(writer, "{ev}").is_err() {
                            break;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
                return Ok(());
            }
            other => json!({"ok": false, "error": format!("unknown cmd: {other}")}),
        };
        writeln!(writer, "{resp}")?;
    }
    Ok(())
}

#[must_use]
pub fn default_socket_path() -> std::path::PathBuf {
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR") {
        return Path::new(&runtime).join("flydigi-vader4d-rs.sock");
    }
    Path::new("/tmp").join("flydigi-vader4d-rs.sock")
}
