//! flydigi-vader4d — Rust daemon (incremental port from Python).

mod config_io;
mod enumerate;
mod gyro_mouse;
mod hid;
mod ipc;
mod state;
mod uinput_pad;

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
                Ok((slot, switch_slot, blob)) => {
                    let summary = config_io::config_summary_json(&blob);
                    let mut st = lock.lock().expect("state");
                    st.active_slot = slot;
                    st.cfg_raw = Some(blob);
                    json!({
                        "ok": true,
                        "slot": slot,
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
        } => {
            let cfg = flydigi_core::led::from_simple(mode, r, g, b, brightness, speed);
            match config_io::write_led(device, pad, &cfg, 0) {
                Ok(()) => json!({"ok": true, "led": config_io::led_summary_json(&cfg)}),
                Err(e) => json!({"ok": false, "error": e}),
            }
        }
        HidRequest::FirmwareCatalog => {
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
                                "flash": "gated — catalog/download only; no write path yet",
                            }
                        }),
                        Err(e) => json!({"ok": false, "error": e}),
                    },
                    Err(e) => json!({"ok": false, "error": format!("body: {e}")}),
                },
                Err(e) => json!({"ok": false, "error": format!("catalog fetch: {e}")}),
            }
        }
        HidRequest::GyroMouse { enable, sens } => {
            let sens_val = {
                let mut st = lock.lock().expect("state");
                if let Some(s) = sens {
                    st.gyro_mouse_sens = s;
                }
                if st.gyro_mouse_sens <= 0.0 {
                    st.gyro_mouse_sens = 0.02;
                }
                st.gyro_mouse_sens
            };
            if enable {
                match mouse.as_mut() {
                    Some(m) => m.set_sens(sens_val),
                    None => match GyroMouse::create(enumerate::VID, enumerate::PID) {
                        Ok(mut m) => {
                            m.set_sens(sens_val);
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
                json!({"ok": true, "enable": true, "sens": st.gyro_mouse_sens})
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
    {
        let (lock, _) = &*state;
        let mut st = lock.lock().expect("state");
        st.gyro_mouse_sens = 0.02;
    }
    let sock = ipc::default_socket_path();

    let ipc_state = state.clone();
    let ipc_path = sock.clone();
    std::thread::spawn(move || {
        if let Err(e) = ipc::serve(&ipc_path, ipc_state) {
            warn!(error = %e, "ipc server exited");
        }
    });

    info!("flydigi-vader4d (rust) starting");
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

        let _ = device.write_all(&dinput::cmd12(236, &[]));
        std::thread::sleep(Duration::from_millis(50));

        let mut buf = [0u8; 64];
        let mut last_rumble = Instant::now() - Duration::from_secs(1);
        let mut rumble = (0u8, 0u8);
        loop {
            fulfill(&state, &mut device, &mut pad, &mut mouse);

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
                        if let Err(e) = pad.publish(&rep) {
                            warn!(error = %e, "uinput publish failed");
                        }
                        if let Some(m) = mouse.as_mut() {
                            let _ = m.publish(rep.gyro);
                        }
                        let (lock, _) = &*state;
                        let mut st = lock.lock().expect("state");
                        st.last_report = Some(rep);
                    } else if n >= 16 && data.get(15) == Some(&236) {
                        let (lock, _) = &*state;
                        let mut st = lock.lock().expect("state");
                        st.device_id = Some(data[3]);
                        let fw_l = data[9];
                        let fw_h = data[10];
                        st.firmware = Some(format!(
                            "{}.{}.{}.{}",
                            (fw_h >> 4) & 0xF,
                            fw_h & 0xF,
                            (fw_l >> 4) & 0xF,
                            fw_l & 0xF
                        ));
                        st.battery = Some(match data[11] {
                            4 => 100,
                            3 => 75,
                            2 => 50,
                            1 => 25,
                            _ => 0,
                        });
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
            if st.pending.is_some() {
                st.pending = None;
                st.pending_result = Some(json!({"ok": false, "error": "disconnected"}));
                cv.notify_all();
            }
        }
    }
}
