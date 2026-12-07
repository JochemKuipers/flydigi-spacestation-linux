//! flydigi-vader4d — Rust daemon (incremental port from Python).

mod button_actions;
mod config_io;
mod enumerate;
mod fw_update;
mod gyro_mouse;
mod hid;
mod ipc;
mod ota_io;
mod profiles;
mod state;
mod uinput_pad;

use std::sync::Arc;
use std::time::{Duration, Instant};

use flydigi_core::dinput;
use flydigi_core::report::{self, PACKET_LEN};
use serde_json::json;
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

use crate::enumerate::find_input_interface;
use crate::gyro_mouse::GyroMouse;
use crate::hid::HidDevice;
use crate::state::{HidRequest, SharedState};
use crate::uinput_pad::PadUInput;

fn fulfill(
    state: &SharedState,
    device: &mut HidDevice,
    pad: &mut PadUInput,
    mouse: &mut Option<GyroMouse>,
) {
    let (lock, cv) = &**state;
    let req = {
        let mut st = lock.lock().expect("state");
        st.pending.take()
    };
    let Some(req) = req else {
        return;
    };
    let result = match req {
        HidRequest::DeviceInfoGet => match config_io::wait_device_info(
            device,
            pad,
            Duration::from_millis(1500),
        ) {
            Ok(info) => {
                let (lock, _) = &**state;
                let mut st = lock.lock().expect("state");
                let fw_changed = st.apply_device_info(&info);
                if fw_changed {
                    fw_update::reevaluate_update(&mut st);
                }
                info!(
                    device_id = info.device_id,
                    firmware = %info.firmware_version(),
                    battery = info.battery_level(),
                    connection = info.connection_type,
                    "device info"
                );
                json!({"ok": true, "info": st.info_json()})
            }
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::ConfigGet => {
            let slot = {
                let st = lock.lock().expect("state");
                st.active_slot
            };
            match config_io::read_config(device, pad, slot) {
                Ok(blob) => {
                    let summary = config_io::config_summary_json(&blob);
                    let mut st = lock.lock().expect("state");
                    st.cfg_raw = Some(blob);
                    json!({"ok": true, "config": summary, "slot": slot})
                }
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::CurrentSlot => match config_io::read_current_slot(device, pad) {
            Ok((slot, switch_slot)) => {
                let mut st = lock.lock().expect("state");
                st.active_slot = slot;
                json!({"ok": true, "slot": slot, "switch_slot": switch_slot})
            }
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::SwitchSlot { config_id } => {
            match config_io::switch_slot(device, pad, config_id) {
                Ok((edit_slot, reported, switch_slot, blob)) => {
                    let summary = config_io::config_summary_json(&blob);
                    let mut st = lock.lock().expect("state");
                    // Subsequent writes target the slot the user selected.
                    st.active_slot = edit_slot;
                    st.cfg_raw = Some(blob);
                    json!({
                        "ok": true,
                        "slot": edit_slot,
                        "reported_active": reported,
                        "switch_slot": switch_slot,
                        "config": summary
                    })
                }
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::ConfigPatch { body, save_flash } => {
            let (cached, slot) = {
                let st = lock.lock().expect("state");
                (st.cfg_raw.clone(), st.active_slot)
            };
            let load = match cached {
                Some(b) => Ok(b),
                None => config_io::read_config(device, pad, slot),
            };
            match load {
                Ok(mut blob) => {
                    match config_io::patch_and_save(device, pad, &mut blob, &body, save_flash, slot)
                    {
                        Ok(summary) => {
                            let mut st = lock.lock().expect("state");
                            st.cfg_raw = Some(blob);
                            json!({"ok": true, "config": summary, "slot": slot})
                        }
                        Err(e) => json!({"ok": false, "error": e}),
                    }
                }
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::Rumble {
            low,
            high,
            duration_ms,
        } => {
            // Write immediately — waiting for the pump loop feels dead on short tests.
            if let Err(e) = device.write_all(&dinput::rumble_packet(low, high)) {
                json!({"ok": false, "error": format!("rumble write: {e}")})
            } else {
                let mut st = lock.lock().expect("state");
                st.rumble_lo = low;
                st.rumble_hi = high;
                if low == 0 && high == 0 {
                    st.rumble_until = None;
                    st.rumble_kick = true;
                } else {
                    // Match Python default feel: motors need sustained OUT refresh.
                    st.rumble_until = Some(
                        std::time::Instant::now()
                            + Duration::from_millis(duration_ms.max(400)),
                    );
                    st.rumble_kick = true;
                }
                json!({"ok": true})
            }
        }
        HidRequest::ReadRandomId => match config_io::read_random_id(device, pad) {
            Ok(id) => json!({"ok": true, "random_id": id}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::LedGet => match config_io::read_led(device, pad, 0) {
            Ok(cfg) => json!({"ok": true, "led": config_io::led_summary_json(&cfg)}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::LedSet {
            mode,
            r,
            g,
            b,
            brightness,
            speed,
            partial,
        } => {
            let cfg = flydigi_core::led::from_simple(mode, r, g, b, brightness, speed);
            let res = if partial {
                config_io::write_led_partial(device, pad, &cfg, 0)
            } else {
                config_io::write_led(device, pad, &cfg, 0)
            };
            match res {
                Ok(()) => json!({
                    "ok": true,
                    "led": config_io::led_summary_json(&cfg),
                    "partial": partial
                }),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::ConfigSetMacros {
            macros,
            save_flash,
        } => {
            let (cached, slot) = {
                let st = lock.lock().expect("state");
                (st.cfg_raw.clone(), st.active_slot)
            };
            let load = match cached {
                Some(b) => Ok(b),
                None => config_io::read_config(device, pad, slot),
            };
            match load {
                Ok(mut blob) => {
                    let list = flydigi_core::config::macros_from_json(&macros);
                    flydigi_core::config::patch_macros(&mut blob, &list);
                    match config_io::write_config(device, pad, &blob, slot, save_flash, None) {
                        Ok(()) => {
                            let summary = config_io::config_summary_json(&blob);
                            let mut st = lock.lock().expect("state");
                            st.cfg_raw = Some(blob);
                            json!({"ok": true, "config": summary, "slot": slot})
                        }
                        Err(e) => json!({"ok": false, "error": e}),
                    }
                }
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::ProbePartialFlash => {
            let (cached, slot) = {
                let st = lock.lock().expect("state");
                (st.cfg_raw.clone(), st.active_slot)
            };
            let load = match cached {
                Some(b) => Ok(b),
                None => config_io::read_config(device, pad, slot),
            };
            match load {
                Ok(blob) => match config_io::probe_partial_flash(device, pad, &blob, slot) {
                    Ok(v) => v,
                    Err(e) => json!({"ok": false, "error": e}),
                },
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::FirmwareCatalog => {
            let pad_fw = {
                let st = lock.lock().expect("state");
                st.firmware.clone()
            };
            let ota = crate::enumerate::find_ota_interface()
                .map(|i| i.hidraw.display().to_string());
            match ureq::get(flydigi_core::firmware::CATALOG_URL)
                .set("User-Agent", "flydigi-spacestation-linux")
                .call()
            {
                Ok(resp) => match resp.into_string() {
                    Ok(body) => match flydigi_core::firmware::parse_catalog_json(&body) {
                        Ok(entry) => json!({
                            "ok": true,
                            "firmware": {
                                "device": flydigi_core::firmware::DEVICE_CODE,
                                "version": entry.version,
                                "url": entry.url,
                                "name": entry.name,
                                "pad_version": pad_fw,
                                "ota_iface": ota,
                                "archive": ota_io::archived_6933_bin().display().to_string(),
                                "flash": "UI: Firmware twice (preflight, then archive flash); IPC confirm=FLASH",
                            }
                        }),
                        Err(e) => json!({"ok": false, "error": e}),
                    },
                    Err(e) => json!({"ok": false, "error": format!("body: {e}")}),
                },
                Err(e) => json!({"ok": false, "error": format!("catalog fetch: {e}")}),
            }
        }
        HidRequest::FuncConfigGet => match config_io::read_func_config(device, pad) {
                Ok(cfg) => json!({
                "ok": true,
                "func": {
                    "return_rate": cfg.return_rate,
                    "hz": flydigi_core::func_config::rate_to_hz(cfg.return_rate),
                    "sleep_time": cfg.sleep_time,
                    "js_resolution": cfg.js_resolution,
                    "js_line_center_sens": cfg.js_line_center_sens,
                    "round_type": cfg.round_type,
                    "map_config": cfg.map_config_status,
                    "trigger_jitter_off": cfg.trigger_eliminate_jitter,
                    "joy_auto_correct": cfg.joy_auto_correct,
                    "js_rebounce": cfg.js_rebounce,
                }
            }),
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::ReportRateSet { rate } => match config_io::set_return_rate(device, pad, rate) {
            Ok(cfg) => json!({
                "ok": true,
                "return_rate": cfg.return_rate,
                "hz": flydigi_core::func_config::rate_to_hz(cfg.return_rate),
            }),
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::SleepTimeSet { minutes } => {
            match config_io::set_sleep_time(device, pad, minutes) {
                Ok(cfg) => json!({"ok": true, "sleep_time": cfg.sleep_time}),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::FuncFlagSet { which, enabled } => {
            let res = match which.as_str() {
                "trigger_jitter" => config_io::set_trigger_jitter(device, pad, enabled),
                "joy_auto_correct" => config_io::set_joy_auto_correct(device, pad, enabled),
                "js_rebounce" => config_io::set_js_rebounce(device, pad, enabled),
                _ => Err(format!("unknown func flag {which}")),
            };
            match res {
                Ok(cfg) => json!({
                    "ok": true,
                    "func": {
                        "return_rate": cfg.return_rate,
                        "hz": flydigi_core::func_config::rate_to_hz(cfg.return_rate),
                        "sleep_time": cfg.sleep_time,
                        "trigger_jitter": cfg.trigger_eliminate_jitter,
                        "joy_auto_correct": cfg.joy_auto_correct,
                        "js_rebounce": cfg.js_rebounce,
                    }
                }),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::JoystickReset => match config_io::joystick_reset(device, pad) {
            Ok(()) => json!({"ok": true}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::ResetKeyMapping => {
            let slot = {
                let st = lock.lock().expect("state");
                st.active_slot
            };
            match config_io::reset_key_mapping(device, pad, slot) {
                Ok((blob, summary)) => {
                    let mut st = lock.lock().expect("state");
                    st.cfg_raw = Some(blob);
                    json!({"ok": true, "config": summary})
                }
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::FirmwarePreflight => match ota_io::preflight() {
            Ok(msg) => json!({"ok": true, "preflight": msg}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::FirmwareAbort => match ota_io::abort_session() {
            Ok(status) => json!({"ok": true, "abort": status}),
            Err(e) => json!({"ok": false, "error": e}),
        },
        HidRequest::FirmwareFlash {
            confirm,
            path,
            skip_preflight,
        } => {
            if confirm != "FLASH" {
                json!({
                    "ok": false,
                    "error": "refusing flash — set confirm to exactly \"FLASH\""
                })
            } else {
                let catalog_url = {
                    let st = lock.lock().expect("state");
                    if st.update_available {
                        st.catalog.as_ref().and_then(|c| c.url.clone())
                    } else {
                        None
                    }
                };
                let result = if let Some(p) = path.filter(|s| !s.is_empty()) {
                    ota_io::flash_path(std::path::Path::new(&p), skip_preflight)
                        .map(|msg| (p, msg))
                } else if let Some(url) = catalog_url {
                    ota_io::download_image(&url).and_then(|raw| {
                        ota_io::flash_bin(&raw, skip_preflight)
                            .map(|msg| (url, msg))
                    })
                } else {
                    ota_io::resolve_image_path(None).and_then(|p| {
                        let disp = p.display().to_string();
                        ota_io::flash_path(&p, skip_preflight).map(|msg| (disp, msg))
                    })
                };
                match result {
                    Ok((src, msg)) => {
                        let mut st = lock.lock().expect("state");
                        st.update_available = false;
                        json!({
                            "ok": true,
                            "flash": msg,
                            "source": src,
                            "note": "pad may reboot; fw string refreshes on reconnect"
                        })
                    }
                    Err(e) => json!({"ok": false, "error": e}),
                }
            }
        }
        HidRequest::HostProfileSave { name } => {
            let (cached, slot) = {
                let st = lock.lock().expect("state");
                (st.cfg_raw.clone(), st.active_slot)
            };
            let blob = match cached {
                Some(b) => Ok(b),
                None => config_io::read_config(device, pad, slot),
            };
            match blob.and_then(|b| {
                let mut st = lock.lock().expect("state");
                st.cfg_raw = Some(b.clone());
                drop(st);
                profiles::save_profile(&name, &b)
            }) {
                Ok(v) => v,
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::HostProfileLoad { name } => {
            let slot = {
                let st = lock.lock().expect("state");
                st.active_slot
            };
            match profiles::load_profile_blob(&name) {
                Ok(blob) => match config_io::write_config(device, pad, &blob, slot, true, None)
                {
                    Ok(()) => {
                        let summary = config_io::config_summary_json(&blob);
                        let mut st = lock.lock().expect("state");
                        st.cfg_raw = Some(blob);
                        json!({"ok": true, "name": name, "config": summary, "slot": slot})
                    }
                    Err(e) => json!({"ok": false, "error": e}),
                },
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::GyroMouse {
            enable,
            sens,
            deadzone,
        } => {
            let (sens_val, dz) = {
                let mut st = lock.lock().expect("state");
                if let Some(s) = sens {
                    st.gyro_mouse_sens = s;
                }
                if st.gyro_mouse_sens <= 0.0 {
                    st.gyro_mouse_sens = 0.02;
                }
                (st.gyro_mouse_sens, deadzone.unwrap_or(40))
            };
            if enable {
                match mouse.as_mut() {
                    Some(m) => {
                        m.set_sens(sens_val);
                        m.set_deadzone(dz);
                    }
                    None => match GyroMouse::create(enumerate::VID, enumerate::PID) {
                        Ok(mut m) => {
                            m.set_sens(sens_val);
                            m.set_deadzone(dz);
                            *mouse = Some(m);
                        }
                        Err(e) => {
                            let mut st = lock.lock().expect("state");
                            st.gyro_mouse = false;
                            let result =
                                json!({"ok": false, "error": format!("gyro mouse: {e}")});
                            st.pending_result = Some(result);
                            cv.notify_all();
                            return;
                        }
                    },
                }
                let mut st = lock.lock().expect("state");
                st.gyro_mouse = true;
                json!({"ok": true, "enable": true, "sens": st.gyro_mouse_sens, "deadzone": dz})
            } else {
                *mouse = None;
                let mut st = lock.lock().expect("state");
                st.gyro_mouse = false;
                json!({"ok": true, "enable": false, "sens": st.gyro_mouse_sens})
            }
        }
    };
    {
        let mut st = lock.lock().expect("state");
        st.pending_result = Some(result);
    }
    cv.notify_all();
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive("info".parse().unwrap()))
        .init();

    let state = state::new_shared();
    let actions = Arc::new(std::sync::Mutex::new(button_actions::ActionPlayer::new()));
    {
        let (lock, _) = &*state;
        let mut st = lock.lock().expect("state");
        st.gyro_mouse_sens = 0.02;
    }
    let sock = ipc::default_socket_path();

    let ipc_state = state.clone();
    let ipc_actions = Arc::clone(&actions);
    let ipc_path = sock.clone();
    std::thread::spawn(move || {
        if let Err(e) = ipc::serve(&ipc_path, ipc_state, ipc_actions) {
            warn!(error = %e, "ipc server exited");
        }
    });

    info!("flydigi-vader4d (rust) starting");
    {
        let (lock, _) = &*state;
        let mut st = lock.lock().expect("state");
        fw_update::fetch_catalog(&mut st);
    }
    loop {
        let Some(iface) = find_input_interface() else {
            {
                let (lock, _) = &*state;
                let mut st = lock.lock().expect("state");
                st.connected = false;
            }
            std::thread::sleep(Duration::from_millis(500));
            continue;
        };

        info!(
            path = %iface.hidraw.display(),
            iface = iface.interface_number,
            bus = %iface.bus,
            "opening hidraw"
        );

        let mut device = match HidDevice::open(&iface.hidraw) {
            Ok(d) => d,
            Err(e) => {
                warn!(error = %e, "open hidraw failed");
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        };

        let mut pad = match PadUInput::create(enumerate::VID, enumerate::PID) {
            Ok(p) => p,
            Err(e) => {
                warn!(error = %e, "uinput create failed");
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
        };
        info!("uinput gamepad + motion ready");
        let mut mouse: Option<GyroMouse> = None;

        {
            let (lock, _) = &*state;
            let mut st = lock.lock().expect("state");
            st.connected = true;
            st.hid = format!("{:04x}:{:04x}", enumerate::VID, enumerate::PID);
            st.name = iface.name.clone();
            st.transport = iface.bus.clone();
            st.cfg_raw = None;
            st.gyro_mouse = false;
        }

        let _ = device.write_all(&dinput::cmd12(dinput::CMD_GET_DEVICE_INFO, &[]));
        let mut last_info_req = Instant::now();
        std::thread::sleep(Duration::from_millis(50));

        let mut buf = [0u8; 64];
        let mut last_rumble = Instant::now() - Duration::from_secs(1);
        let mut rumble = (0u8, 0u8);
        loop {
            fulfill(&state, &mut device, &mut pad, &mut mouse);

            // Dongle: first 236 often races with UI config reads; keep asking.
            {
                let (lock, _) = &*state;
                let need = {
                    let st = lock.lock().expect("state");
                    st.firmware.is_none()
                };
                if need && last_info_req.elapsed() >= Duration::from_millis(400) {
                    let _ = device.write_all(&dinput::cmd12(dinput::CMD_GET_DEVICE_INFO, &[]));
                    last_info_req = Instant::now();
                }
            }

            // IPC rumble owns the motors while active; FF only fills the gaps.
            let mut ipc_active = false;
            {
                let (lock, _) = &*state;
                let mut st = lock.lock().expect("state");
                if st.rumble_kick {
                    st.rumble_kick = false;
                    last_rumble = Instant::now() - Duration::from_secs(1);
                }
                if let Some(until) = st.rumble_until {
                    if Instant::now() >= until {
                        st.rumble_until = None;
                        st.rumble_lo = 0;
                        st.rumble_hi = 0;
                        rumble = (0, 0);
                        let _ = device.write_all(&dinput::rumble_packet(0, 0));
                        last_rumble = Instant::now();
                    } else {
                        rumble = (st.rumble_lo, st.rumble_hi);
                        ipc_active = true;
                    }
                }
            }
            if !ipc_active {
                if let Some(r) = pad.poll_ff() {
                    rumble = r;
                    last_rumble = Instant::now() - Duration::from_secs(1);
                }
            }
            if rumble != (0, 0) && last_rumble.elapsed() >= Duration::from_millis(15) {
                if let Err(e) = device.write_all(&dinput::rumble_packet(rumble.0, rumble.1)) {
                    warn!(error = %e, "rumble write failed");
                    rumble = (0, 0);
                } else {
                    last_rumble = Instant::now();
                }
            }

            match device.read(&mut buf) {
                Ok(0) => {
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(n) => {
                    let data = &buf[..n];
                    if let Some(rep) = report::parse_v1(data) {
                        let suppress = {
                            let mut ap = actions.lock().expect("actions");
                            ap.on_report(
                                &rep.buttons,
                                rep.hat_x,
                                rep.hat_y,
                                rep.lt,
                                rep.rt,
                            );
                            ap.overlay_report_names()
                        };
                        if let Err(e) = pad.publish_with_suppress(&rep, &suppress) {
                            warn!(error = %e, "uinput publish failed");
                        }
                        if let Some(m) = mouse.as_mut() {
                            let _ = m.publish(rep.gyro);
                        }
                        let (lock, _) = &*state;
                        let mut st = lock.lock().expect("state");
                        st.last_report = Some(rep);
                    } else if let Some(info) = dinput::parse_device_info(data) {
                        let (lock, _) = &*state;
                        let mut st = lock.lock().expect("state");
                        let fw_changed = st.apply_device_info(&info);
                        if fw_changed {
                            fw_update::reevaluate_update(&mut st);
                            info!(
                                device_id = info.device_id,
                                firmware = %info.firmware_version(),
                                battery = info.battery_level(),
                                connection = info.connection_type,
                                "device info"
                            );
                        }
                    } else if n >= PACKET_LEN {
                        // ignore other vendor replies
                    }
                }
                Err(e) => {
                    warn!(error = %e, "hid read failed; reconnecting");
                    break;
                }
            }
        }

        {
            let (lock, cv) = &*state;
            let mut st = lock.lock().expect("state");
            st.connected = false;
            st.firmware = None;
            st.battery = None;
            st.device_id = None;
            if st.pending.is_some() {
                st.pending = None;
                st.pending_result = Some(json!({"ok": false, "error": "disconnected"}));
                cv.notify_all();
            }
        }
    }
}
