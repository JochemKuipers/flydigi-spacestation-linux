//! DInput IF2 report `0x05` command helpers.

/// Report ID for Flydigi vendor commands on IF2.
pub const REPORT_ID: u8 = 0x05;

pub const CMD_HAPTIC: u8 = 0x0F;
pub const CMD_READ_LED: u8 = 229;
pub const CMD_WRITE_LED_START: u8 = 231;
/// Partial LED write start (`DongleCommand.getStartFlashLEDCommand`).
pub const CMD_WRITE_LED_PARTIAL: u8 = 230;
pub const CMD_WRITE_CONFIG_START: u8 = 234;
pub const CMD_WRITE_CONFIG_FLASH: u8 = 239; // partial / differential flash
pub const CMD_READ_CONFIG: u8 = 235;
pub const CMD_GET_DEVICE_INFO: u8 = 236;
pub const CMD_SWITCH_XINPUT: u8 = 237;
pub const CMD_SUBFUNC: u8 = 80;

/// Build a short DInput command report (12 bytes typical).
#[must_use]
pub fn cmd12(cmd: u8, args: &[u8]) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = REPORT_ID;
    pkt[1] = cmd;
    let n = args.len().min(10);
    pkt[2..2 + n].copy_from_slice(&args[..n]);
    pkt
}

/// `DongleCommand.getCurrentConfigIdCommand` — `05 EB A0`.
#[must_use]
pub fn current_config_id_cmd() -> [u8; 12] {
    cmd12(CMD_READ_CONFIG, &[0xA0])
}

/// Parse current onboard slot from a `05 EB A0` reply.
///
/// SS3 `HandleGamepadConfigId`: `SelCfgId = buf[5]`; if `buf[6] == 0xA0`
/// then `SelSwitchCfgId = buf[7]` (else default 4).
#[must_use]
pub fn parse_current_config_id(data: &[u8]) -> Option<(u8, u8)> {
    if data.len() < 8 {
        return None;
    }
    // Live probe shape: `[3]=AA [4]=AC [5]=slot [6]=A0 [7]=switch`
    if data[6] == 0xA0 {
        return Some((data[5], data[7]));
    }
    // Scan for `AA AC` marker then slot bytes.
    for i in 0..data.len().saturating_sub(4) {
        if data[i] == 0xAA && data[i + 1] == 0xAC {
            let slot = *data.get(i + 2)?;
            let switch = if *data.get(i + 3)? == 0xA0 {
                *data.get(i + 4).unwrap_or(&4)
            } else {
                4
            };
            return Some((slot, switch));
        }
    }
    None
}

/// V1 haptic OUT — IF2 report 5, full HID length (**32 B**).
///
/// Bytes match SDL / working Python daemon: `[5, 0x0F, lo, hi]` then zeros.
/// Config cmds stay short (12 B); rumble alone needs the full report size
/// (`60b6c88`). Refresh ~10–25 ms while active.
#[must_use]
pub fn rumble_packet(low: u8, high: u8) -> [u8; 32] {
    let mut pkt = [0u8; 32];
    pkt[0] = REPORT_ID;
    pkt[1] = CMD_HAPTIC;
    pkt[2] = low;
    pkt[3] = high;
    pkt
}

/// Parsed GetDeviceInfo (cmd 236) reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub device_id: u8,
    pub mac: [u8; 4],
    pub fw_l: u8,
    pub fw_h: u8,
    pub battery: u8,
    pub cpu_type: u8,
    pub connection_type: u8,
    pub motion_sensor_type: u8,
}

impl DeviceInfo {
    #[must_use]
    pub fn firmware_version(&self) -> String {
        let fl = self.fw_l & 15;
        let fl2 = self.fw_l >> 4;
        let fh = self.fw_h & 15;
        let fh2 = self.fw_h >> 4;
        format!("{fh2}.{fh}.{fl2}.{fl}")
    }

    #[must_use]
    pub fn battery_level(&self) -> u8 {
        if self.battery <= 4 {
            self.battery * 25
        } else if self.battery <= 100 {
            self.battery
        } else {
            0
        }
    }
}

/// Parse a GetDeviceInfo reply (byte[15] == 236).
#[must_use]
pub fn parse_device_info(data: &[u8]) -> Option<DeviceInfo> {
    if data.len() < 16 || data[15] != CMD_GET_DEVICE_INFO {
        return None;
    }
    Some(DeviceInfo {
        device_id: data[3],
        mac: [data[5], data[6], data[7], data[8]],
        fw_l: data[9],
        fw_h: data[10],
        battery: data[11],
        cpu_type: data[12],
        connection_type: data[13],
        motion_sensor_type: data[14],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rumble_is_full_hid_report() {
        let p = rumble_packet(0x10, 0x20);
        assert_eq!(p.len(), 32);
        assert_eq!(&p[..4], &[5, 0x0F, 0x10, 0x20]);
        assert!(p[4..].iter().all(|&b| b == 0));
    }

    #[test]
    fn device_info_from_synthetic() {
        let mut d = [0u8; 32];
        d[3] = 85;
        d[9] = 0x33; // 3.3 in low nibble packing with high
        d[10] = 0x69; // 6.9
        // firmware_version: fh2=6 fh=9 fl2=3 fl=3 → 6.9.3.3
        d[11] = 4;
        d[15] = 236;
        let info = parse_device_info(&d).expect("info");
        assert_eq!(info.device_id, 85);
        assert_eq!(info.firmware_version(), "6.9.3.3");
        assert_eq!(info.battery_level(), 100);
    }

    #[test]
    fn current_config_id_cmd_shape() {
        assert_eq!(&current_config_id_cmd()[..3], &[5, 235, 0xA0]);
    }

    #[test]
    fn parse_current_slot_live_probe_shape() {
        let mut reply = [0u8; 16];
        reply[3] = 0xAA;
        reply[4] = 0xAC;
        reply[5] = 0;
        reply[6] = 0xA0;
        reply[7] = 4;
        assert_eq!(parse_current_config_id(&reply), Some((0, 4)));
    }
}
