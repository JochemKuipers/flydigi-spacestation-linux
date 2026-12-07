//! Locate Vader 4 Pro hidraw nodes (USB DInput + BT by name).

use std::fs;
use std::path::{Path, PathBuf};

pub const VID: u16 = 0x04B4;
pub const PID: u16 = 0x2412;
pub const BT_VID: u16 = 0xD7D7;
pub const BT_PID: u16 = 0x0041;

#[derive(Debug, Clone)]
pub struct HidInterface {
    pub hidraw: PathBuf,
    pub interface_number: i32,
    #[allow(dead_code)]
    pub phys: String,
    pub name: String,
    pub bus: String,
}

fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default().trim().to_string()
}

/// USB interface dirs look like `1-1.4:1.2` — not HID ids like `0003:04B4:2412.0033`.
fn iface_number(device: &Path) -> i32 {
    for parent in device.ancestors() {
        let Some(name) = parent.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        // Python: ^[0-9]+-[0-9._-]+:[0-9]+\.([0-9]+)$
        let Some((left, iface)) = name.rsplit_once('.') else {
            continue;
        };
        let Some((busport, config)) = left.rsplit_once(':') else {
            continue;
        };
        if !busport.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        if !busport.contains('-') {
            continue;
        }
        if !config.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(n) = iface.parse::<i32>() {
            return n;
        }
    }
    -1
}

fn bus_from(uevent: &str, phys: &str) -> String {
    for line in uevent.lines() {
        if let Some(rest) = line.strip_prefix("HID_ID=") {
            let bus_n = rest.split(':').next().unwrap_or("");
            if bus_n == "0005" {
                return "bluetooth".into();
            }
            if bus_n == "0003" {
                return "usb".into();
            }
        }
    }
    let p = phys.to_ascii_lowercase();
    if p.starts_with("usb-") || p.contains("/usb") {
        "usb".into()
    } else if p.contains("bluetooth") || p.contains("bluez") {
        "bluetooth".into()
    } else {
        "other".into()
    }
}

/// List matching hidraw nodes.
#[must_use]
pub fn list_vader4_interfaces() -> Vec<HidInterface> {
    let root = Path::new("/sys/class/hidraw");
    if !root.is_dir() {
        return Vec::new();
    }
    let needles = [
        (format!("{VID:04X}"), format!("{PID:04X}")),
        (format!("{BT_VID:04X}"), format!("{BT_PID:04X}")),
    ];
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let Ok(entries) = fs::read_dir(root) else {
        return out;
    };
    for entry in entries.flatten() {
        let uevent = read_text(&entry.path().join("device/uevent"));
        let up = uevent.to_ascii_uppercase();
        let mut phys = String::new();
        let mut name = String::new();
        for line in uevent.lines() {
            if let Some(v) = line.strip_prefix("HID_PHYS=") {
                phys = v.to_string();
            } else if let Some(v) = line.strip_prefix("HID_NAME=") {
                name = v.to_string();
            }
        }
        let id_hit = needles.iter().any(|(v, p)| up.contains(v) && up.contains(p));
        let name_u = name.to_ascii_uppercase();
        let name_hit = name_u.contains("FLYDIGI") && name_u.contains("VADER");
        if !id_hit && !name_hit {
            continue;
        }
        let node = PathBuf::from("/dev").join(entry.file_name());
        if !node.exists() || !seen.insert(node.clone()) {
            continue;
        }
        let device = fs::canonicalize(entry.path().join("device")).unwrap_or(entry.path());
        let bus = bus_from(&uevent, &phys);
        out.push(HidInterface {
            hidraw: node,
            interface_number: iface_number(&device),
            phys,
            name,
            bus,
        });
    }
    out.sort_by(|a, b| a.hidraw.cmp(&b.hidraw));
    out
}

/// Prefer USB IF2; else any BT DInput hidraw.
#[must_use]
pub fn find_input_interface() -> Option<HidInterface> {
    let ifaces = list_vader4_interfaces();
    ifaces
        .iter()
        .find(|i| i.bus == "usb" && i.interface_number == 2)
        .cloned()
        .or_else(|| {
            // Fallback: usage page FFA0 (config/input), not FFEF (OTA).
            ifaces.iter().find(|i| hid_usage_page(&i.hidraw) == Some(0xFFA0)).cloned()
        })
        .or_else(|| ifaces.iter().find(|i| i.bus == "bluetooth").cloned())
        .or_else(|| ifaces.into_iter().next())
}

fn hid_usage_page(hidraw: &Path) -> Option<u16> {
    // /dev/hidrawN → /sys/class/hidraw/hidrawN/device/report_descriptor
    let name = hidraw.file_name()?.to_str()?;
    let rd = Path::new("/sys/class/hidraw").join(name).join("device/report_descriptor");
    let bytes = fs::read(rd).ok()?;
    // Look for Usage Page (2-byte) item: 0x06, lo, hi
    bytes.windows(3).find_map(|w| {
        if w[0] == 0x06 {
            Some(u16::from(w[1]) | (u16::from(w[2]) << 8))
        } else {
            None
        }
    })
}

/// USB OTA channel — usage page **FFEF** (IF3). Never the IF2/FFA0 daemon node.
#[must_use]
pub fn find_ota_interface() -> Option<HidInterface> {
    list_vader4_interfaces()
        .into_iter()
        .find(|i| i.bus == "usb" && hid_usage_page(&i.hidraw) == Some(0xFFEF))
        .or_else(|| {
            list_vader4_interfaces()
                .into_iter()
                .find(|i| i.bus == "usb" && i.interface_number == 3)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerate_does_not_panic() {
        let _ = list_vader4_interfaces();
        let _ = find_input_interface();
    }

    #[test]
    fn finds_live_pad_if_present() {
        // Soft assert: when the pad is plugged in IF2 should exist.
        if let Some(iface) = find_input_interface() {
            assert!(iface.hidraw.exists());
            eprintln!("found {} if={} bus={}", iface.hidraw.display(), iface.interface_number, iface.bus);
        }
    }
}
