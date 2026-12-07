//! Shared daemon runtime state.

use std::sync::{Arc, Condvar, Mutex};

use serde_json::{json, Value};

use flydigi_core::report::V1Report;

#[derive(Debug, Clone)]
pub enum HidRequest {
    ConfigGet,
    /// Patch config fields (sticks/triggers/motor/motion/keys) then SaveFlash.
    ConfigPatch {
        body: Value,
        save_flash: bool,
    },
    Rumble {
        low: u8,
        high: u8,
        duration_ms: u64,
    },
    ReadRandomId,
    LedGet,
    LedSet {
        mode: u8,
        r: u8,
        g: u8,
        b: u8,
        brightness: u8,
        speed: u8,
    },
    GyroMouse {
        enable: bool,
        sens: Option<f64>,
    },
    FirmwareCatalog,
    CurrentSlot,
    SwitchSlot {
        config_id: u8,
    },
}

#[derive(Debug, Default)]
pub struct DaemonState {
    pub connected: bool,
    pub hid: String,
    pub name: String,
    pub transport: String,
    pub device_id: Option<u8>,
    pub firmware: Option<String>,
    pub battery: Option<u8>,
    pub active_slot: u8,
    pub last_report: Option<V1Report>,
    pub cfg_raw: Option<Vec<u8>>,
    pub gyro_mouse: bool,
    pub gyro_mouse_sens: f64,
    pub rumble_until: Option<std::time::Instant>,
    pub rumble_lo: u8,
    pub rumble_hi: u8,
    /// Set when IPC starts rumble so the pump loop resets its pace clock.
    pub rumble_kick: bool,
    pub pending: Option<HidRequest>,
    pub pending_result: Option<Value>,
}

pub type SharedState = Arc<(Mutex<DaemonState>, Condvar)>;

pub fn new_shared() -> SharedState {
    Arc::new((Mutex::new(DaemonState::default()), Condvar::new()))
}

impl DaemonState {
    #[must_use]
    pub fn info_json(&self) -> Value {
        json!({
            "connected": self.connected,
            "hid": self.hid,
            "name": self.name,
            "transport": self.transport,
            "device_id": self.device_id,
            "firmware": self.firmware,
            "battery": self.battery,
            "slot": self.active_slot,
        })
    }

    #[must_use]
    pub fn last_report_json(&self) -> Option<String> {
        let r = self.last_report.as_ref()?;
        // Always emit every known button as bool so the UI overlay can light
        // pressed + idle states without guessing missing keys.
        let mut buttons = serde_json::Map::new();
        for (k, v) in &r.buttons {
            buttons.insert((*k).to_string(), json!(*v));
        }
        Some(
            json!({
                "event": "report",
                "lx": r.lx,
                "ly": r.ly,
                "rx": r.rx,
                "ry": r.ry,
                "lt": r.lt,
                "rt": r.rt,
                "hat": r.hat,
                "hat_x": r.hat_x,
                "hat_y": r.hat_y,
                "buttons": buttons,
                "accel": [r.accel.0, r.accel.1, r.accel.2],
                "gyro": [r.gyro.0, r.gyro.1, r.gyro.2],
            })
            .to_string(),
        )
    }
}
