//! Shared daemon runtime state.

use std::sync::{Arc, Condvar, Mutex};

use serde_json::{json, Value};

use flydigi_core::dinput::DeviceInfo;
use flydigi_core::firmware::CatalogEntry;
use flydigi_core::report::V1Report;

#[derive(Debug, Clone)]
pub enum HidRequest {
    /// Probe GetDeviceInfo (cmd 236) until reply or timeout.
    DeviceInfoGet,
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
        /// Use cmd 230 partial framing instead of full 231.
        partial: bool,
    },
    /// Replace onboard macros (blob 230–769) then SaveFlash.
    ConfigSetMacros {
        macros: Value,
        save_flash: bool,
    },
    /// Live probe of 239 partial flash ACK behavior (non-persisting).
    ProbePartialFlash,
    GyroMouse {
        enable: bool,
        sens: Option<f64>,
        deadzone: Option<i32>,
    },
    FirmwareCatalog,
    /// IF3 start+finish dry-run (no image bytes).
    FirmwarePreflight,
    /// Leave firmware-update mode via finish frame.
    FirmwareAbort,
    /// Full IF3 flash. Requires `confirm == "FLASH"`.
    FirmwareFlash {
        confirm: String,
        path: Option<String>,
        skip_preflight: bool,
    },
    FuncConfigGet,
    ReportRateSet {
        rate: u8,
    },
    SleepTimeSet {
        minutes: u8,
    },
    FuncFlagSet {
        which: String,
        enabled: bool,
    },
    JoystickReset,
    ResetKeyMapping,
    CurrentSlot,
    SwitchSlot {
        config_id: u8,
    },
    /// Write a saved host profile blob to the active onboard slot.
    HostProfileLoad {
        name: String,
    },
    /// Persist current onboard blob to a host file (reads device if uncached).
    HostProfileSave {
        name: String,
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
    /// Last SS3 f4 catalog fetch (startup / reconnect).
    pub catalog: Option<CatalogEntry>,
    /// True when catalog version is strictly newer than pad firmware.
    pub update_available: bool,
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
    /// Apply a parsed GetDeviceInfo reply (cmd 236). Returns whether firmware changed.
    pub fn apply_device_info(&mut self, info: &DeviceInfo) -> bool {
        self.device_id = Some(info.device_id);
        let fw = info.firmware_version();
        let fw_changed = self.firmware.as_deref() != Some(fw.as_str());
        self.firmware = Some(fw);
        self.battery = Some(info.battery_level());
        // Pad reports connection_type: 0 dongle, 1 wired USB, 2 BT (SS / live).
        self.transport = match info.connection_type {
            0 => "dongle".into(),
            1 => "usb".into(),
            2 => "bluetooth".into(),
            _ => self.transport.clone(),
        };
        fw_changed
    }

    #[must_use]
    pub fn info_json(&self) -> Value {
        let fw_update = if self.update_available {
            self.catalog.as_ref().map(|c| {
                json!({
                    "available": true,
                    "version": c.version,
                    "name": c.name,
                    "url": c.url,
                    "pad_version": self.firmware,
                })
            })
        } else {
            None
        };
        let device_code = self
            .device_id
            .and_then(flydigi_core::device::code_from_device_id)
            // This daemon/UI build targets Vader 4 until multi-device lands.
            .unwrap_or("f4");
        json!({
            "connected": self.connected,
            "hid": self.hid,
            "name": self.name,
            "transport": self.transport,
            "device_id": self.device_id,
            "device_code": device_code,
            "support_adapt_trigger": flydigi_core::device::support_adapt_trigger(device_code),
            "firmware": self.firmware,
            "battery": self.battery,
            "slot": self.active_slot,
            "fw_update": fw_update,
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
