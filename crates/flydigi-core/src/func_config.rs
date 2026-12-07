//! DInput function-set config — SS3 `DongleCommand` / `GamepadFuncConfigService`.
//!
//! Report rate (joystick polling) lives here, not in the 840 B profile blob.
//! Values match FuncSettingView: 1=1000Hz, 2=500Hz, 4=250Hz, 8=125Hz.

/// SS3 `getAllFuncSetConfigCmd`: `[5, 80, 6, sum]` padded to 12 B (live IF2).
#[must_use]
pub fn read_all_func_set_cmd() -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = 5;
    pkt[1] = 80;
    pkt[2] = 6;
    pkt[3] = pkt[0].wrapping_add(pkt[1]).wrapping_add(pkt[2]);
    pkt
}

/// DInput set return rate — `SetReturnRate` → `GetSetFuncConfigCmd(9, rate)`.
///
/// Body `[5, 80, 9, rate, sum]` padded to 12 B. CommandDic labels sub 10 as
/// `JSReturnRate`, but the live DInput path uses setType **9**.
#[must_use]
pub fn set_return_rate_cmd(rate: u8) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = 5;
    pkt[1] = 80;
    pkt[2] = 9;
    pkt[3] = rate;
    pkt[4] = pkt[0]
        .wrapping_add(pkt[1])
        .wrapping_add(pkt[2])
        .wrapping_add(pkt[3]);
    pkt
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FuncSetConfig {
    pub map_config_status: bool,
    pub trigger_eliminate_jitter: bool,
    pub joy_auto_correct: bool,
    pub sleep_time: u8,
    pub shift_config_switch: bool,
    /// 1=1000, 2=500, 4=250, 8=125 Hz (SS3 FuncSettingView).
    pub return_rate: u8,
    pub js_resolution: u8,
    pub js_line_center_sens: u8,
    pub js_rebounce: bool,
    pub round_type: u8,
}

/// Parse DInput reply when `[3]==80 && [4]==6` (SS3 `HandlerAllFuncSetConfigCB`).
#[must_use]
pub fn parse_func_set_reply(data: &[u8]) -> Option<FuncSetConfig> {
    let base = find_80_06(data)?;
    // Payload starts at byte after `80 06`.
    let i = base + 2;
    if data.len() < i + 10 {
        return None;
    }
    Some(FuncSetConfig {
        map_config_status: data[i] == 1,
        trigger_eliminate_jitter: data[i + 1] == 0,
        joy_auto_correct: data[i + 2] == 0,
        sleep_time: data[i + 3],
        shift_config_switch: data[i + 4] == 1,
        return_rate: data[i + 5],
        js_resolution: data[i + 6],
        js_line_center_sens: data[i + 7],
        js_rebounce: data[i + 8] == 0,
        round_type: data[i + 9],
    })
}

fn find_80_06(data: &[u8]) -> Option<usize> {
    if data.len() >= 5 && data[3] == 80 && data[4] == 6 {
        return Some(3);
    }
    data.windows(2)
        .position(|w| w == [80, 6])
}

/// Map SS rate byte → Hz label.
#[must_use]
pub fn rate_to_hz(rate: u8) -> Option<u16> {
    match rate {
        1 => Some(1000),
        2 => Some(500),
        4 => Some(250),
        8 => Some(125),
        _ => None,
    }
}

/// Map Hz → SS rate byte.
#[must_use]
pub fn hz_to_rate(hz: u16) -> Option<u8> {
    match hz {
        1000 => Some(1),
        500 => Some(2),
        250 => Some(4),
        125 => Some(8),
        _ => None,
    }
}

/// DInput sleep minutes — `getLedStandbyCommand`: `[5, 242, 2, mins, sum]` → 12 B.
///
/// UI options: 1 / 5 / 15 / 60 / 180 (SS FuncSettingView). `0` = never (SS maps ≥255 → 0).
#[must_use]
pub fn set_sleep_time_cmd(minutes: u8) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = 5;
    pkt[1] = 242;
    pkt[2] = 2;
    pkt[3] = minutes;
    pkt[4] = pkt[0]
        .wrapping_add(pkt[1])
        .wrapping_add(pkt[2])
        .wrapping_add(pkt[3]);
    pkt
}

#[must_use]
pub fn valid_sleep_minutes(m: u8) -> bool {
    matches!(m, 0 | 1 | 5 | 15 | 60 | 180)
}

/// Generic DInput `GetSetFuncConfigCmd` padded to 12 B: `[5, 80, setType, value, sum]`.
#[must_use]
pub fn set_func_byte_cmd(set_type: u8, value: u8) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = 5;
    pkt[1] = 80;
    pkt[2] = set_type;
    pkt[3] = value;
    pkt[4] = pkt[0]
        .wrapping_add(pkt[1])
        .wrapping_add(pkt[2])
        .wrapping_add(pkt[3]);
    pkt
}

/// Trigger debounce — `GetSetTriggerEliminateJitterCmd`: type **7**, 0=on 1=off.
#[must_use]
pub fn set_trigger_jitter_cmd(enabled: bool) -> [u8; 12] {
    set_func_byte_cmd(7, u8::from(!enabled))
}

/// Stick auto-calib — `GetSetJoyAutoCorrectCmd`: type **8**, 0=on 1=off.
#[must_use]
pub fn set_joy_auto_correct_cmd(enabled: bool) -> [u8; 12] {
    set_func_byte_cmd(8, u8::from(!enabled))
}

/// Stick rebound — DInput `GetSetFuncConfigCmd(13, …)`, 0=on 1=off.
#[must_use]
pub fn set_js_rebounce_cmd(enabled: bool) -> [u8; 12] {
    set_func_byte_cmd(13, u8::from(!enabled))
}

/// Stick calibration pulse — `getTestJoystickResetCommand` / cmd **226**.
#[must_use]
pub fn joystick_reset_cmd() -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = 5;
    pkt[1] = 226;
    pkt
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_cmd_checksum() {
        // 5+80+6 = 91, padded to 12
        let pkt = read_all_func_set_cmd();
        assert_eq!(&pkt[..4], &[5, 80, 6, 91]);
        assert_eq!(pkt.len(), 12);
    }

    #[test]
    fn set_rate_1000() {
        // 5+80+9+1 = 95
        let pkt = set_return_rate_cmd(1);
        assert_eq!(&pkt[..5], &[5, 80, 9, 1, 95]);
    }

    #[test]
    fn parse_synthetic() {
        let mut reply = [0u8; 32];
        reply[0] = 5;
        reply[3] = 80;
        reply[4] = 6;
        reply[5] = 0;
        reply[6] = 1;
        reply[7] = 1;
        reply[8] = 10;
        reply[9] = 0;
        reply[10] = 2; // 500 Hz
        reply[11] = 0;
        reply[12] = 14;
        reply[13] = 1;
        reply[14] = 0;
        let cfg = parse_func_set_reply(&reply).unwrap();
        assert_eq!(cfg.return_rate, 2);
        assert_eq!(rate_to_hz(cfg.return_rate), Some(500));
    }
}
