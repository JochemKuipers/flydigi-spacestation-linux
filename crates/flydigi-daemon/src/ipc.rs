//! Newline-delimited JSON control plane (Rust daemon only).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tracing::{info, warn};

use crate::state::{HidRequest, SharedState};

pub fn serve(path: &Path, state: SharedState) -> std::io::Result<()> {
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
                std::thread::spawn(move || {
                    if let Err(e) = handle_client(stream, state) {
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
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    while st.pending_result.is_none() {
        let now = std::time::Instant::now();
        if now >= deadline {
            st.pending = None;
            return json!({"ok": false, "error": "hid op timeout"});
        }
        let (guard, wait) = cv
            .wait_timeout(st, deadline.saturating_duration_since(now))
            .expect("cv");
        st = guard;
        if wait.timed_out() && st.pending_result.is_none() {
            st.pending = None;
            return json!({"ok": false, "error": "hid op timeout"});
        }
    }
    st.pending_result
        .take()
        .unwrap_or_else(|| json!({"ok": false, "error": "no result"}))
}

fn handle_client(stream: UnixStream, state: SharedState) -> std::io::Result<()> {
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
                },
            ),
            "gyro_mouse" => submit(
                &state,
                HidRequest::GyroMouse {
                    enable: req.get("enable").and_then(Value::as_bool).unwrap_or(false),
                    sens: req.get("sens").and_then(Value::as_f64),
                },
            ),
            "firmware_catalog" => submit(&state, HidRequest::FirmwareCatalog),
            "current_slot" => submit(&state, HidRequest::CurrentSlot),
            "switch_slot" => {
                let config_id = req.get("slot").and_then(Value::as_u64).unwrap_or(0) as u8;
                submit(&state, HidRequest::SwitchSlot { config_id })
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
