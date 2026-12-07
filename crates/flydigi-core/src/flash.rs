//! SaveFlash / random-id helpers shared by DInput and XInput paths.
//!
//! Evidence: `docs/re/flash-commit.md`, SS3 `DongleCommand.GetFlashSaveConfigCmd`.

/// Build the SS3 SaveFlash checksum for a 15-byte command buffer.
///
/// The official loop is `for i in 0..len-1 { a[5] += a[i] }`. Because `i`
/// reaches index 5, byte 5 is added to itself → equivalent to
/// `2 * sum(bytes[0..5])` before the self-add, i.e. `2 * sum(bytes[0..=4])`.
#[must_use]
pub fn ss3_saveflash_checksum(tag0: u8, tag1: u8) -> u8 {
    let sum = u16::from(5u8) + 80 + 3 + u16::from(tag0) + u16::from(tag1);
    ((sum * 2) & 0xFF) as u8
}

/// Split a 16-bit random id into the SaveFlash tag bytes (big-endian on wire).
#[must_use]
pub fn tags_from_random_id(random_id: u16) -> (u8, u8) {
    (((random_id >> 8) & 0xFF) as u8, (random_id & 0xFF) as u8)
}

/// DInput SaveFlash OUT report: `[5, 80, 3, tag0, tag1, sum, 0…]` (15 bytes).
#[must_use]
pub fn dinput_saveflash_packet(random_id: u16) -> [u8; 15] {
    let (tag0, tag1) = tags_from_random_id(random_id);
    let mut pkt = [0u8; 15];
    pkt[0] = 5;
    pkt[1] = 80;
    pkt[2] = 3;
    pkt[3] = tag0;
    pkt[4] = tag1;
    pkt[5] = ss3_saveflash_checksum(tag0, tag1);
    pkt
}

/// DInput SwitchConfig (`DongleCommand.GetSwitchConfigCmd`): plain sum into byte 4.
///
/// Wire is **exactly 5 bytes** in SS3: `[5, 80, 5, cfgId, sum]` — do not pad;
/// unlike SaveFlash, the checksum loop does not double.
#[must_use]
pub fn dinput_switch_config_packet(config_id: u8) -> [u8; 5] {
    let mut pkt = [5u8, 80, 5, config_id, 0];
    pkt[4] = pkt[0]
        .wrapping_add(pkt[1])
        .wrapping_add(pkt[2])
        .wrapping_add(pkt[3]);
    pkt
}

/// Parse DInput SwitchConfig ack — success when status byte after `50 05` is 0.
///
/// Do **not** treat arbitrary input reports as ACKs (old fallback matched
/// `reply[5]==0` on every V1 packet and skipped waiting for a real switch).
#[must_use]
pub fn parse_dinput_switch_ack(reply: &[u8]) -> Option<bool> {
    for i in 0..reply.len().saturating_sub(3) {
        if reply[i] == 0x50 && reply[i + 1] == 0x05 {
            return Some(*reply.get(i + 2)? == 0);
        }
    }
    None
}

/// Parse random id from a DInput ReadRandomId reply (`05` report).
///
/// SS3 `HandlerReadRandomIdCB` (DInput): `(buf[5]<<8)|buf[6]`.
#[must_use]
pub fn parse_dinput_random_id(reply: &[u8]) -> Option<(u16, u8)> {
    if reply.len() < 8 {
        return None;
    }
    // Prefer scanning for `50 02` then tags (live probe / IF2 framing).
    for i in 0..reply.len().saturating_sub(4) {
        if reply[i] == 0x50 && reply[i + 1] == 0x02 {
            let tag0 = *reply.get(i + 2)?;
            let tag1 = *reply.get(i + 3)?;
            let cfg = *reply.get(i + 4).unwrap_or(&0);
            return Some((u16::from(tag0) << 8 | u16::from(tag1), cfg));
        }
    }
    // Fallback: SS3 UsbDataManager absolute indices [5],[6],[7].
    Some((u16::from(reply[5]) << 8 | u16::from(reply[6]), reply[7]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_ss3_for_live_tags() {
        // Live pad random 0x0C97 → tags 0C 97 → sum 0xF6 (docs/re/flash-commit.md)
        assert_eq!(ss3_saveflash_checksum(0x0C, 0x97), 0xF6);
    }

    #[test]
    fn checksum_zero_tags() {
        // 2 * (5+80+3+0+0) = 176 = 0xB0
        assert_eq!(ss3_saveflash_checksum(0, 0), 0xB0);
    }

    #[test]
    fn tags_big_endian() {
        assert_eq!(tags_from_random_id(0x0C97), (0x0C, 0x97));
    }

    #[test]
    fn dinput_packet_matches_capture_shape() {
        let pkt = dinput_saveflash_packet(0x0C97);
        assert_eq!(&pkt[..6], &[5, 80, 3, 0x0C, 0x97, 0xF6]);
        assert_eq!(pkt.len(), 15);
    }

    #[test]
    fn parse_random_from_probe_shape() {
        // Synthetic reply shaped like the live probe (cmd 50/2 + tags).
        let mut reply = [0u8; 32];
        reply[0] = 4;
        reply[3] = 0x50;
        reply[4] = 0x02;
        reply[5] = 0x0C;
        reply[6] = 0x97;
        reply[7] = 0x00;
        let (id, cfg) = parse_dinput_random_id(&reply).expect("parse");
        assert_eq!(id, 0x0C97);
        assert_eq!(cfg, 0);
    }

    #[test]
    fn switch_config_checksum_plain() {
        // 5+80+5+1 = 91 = 0x5B; length matches SS3 (5 B, not padded).
        let pkt = dinput_switch_config_packet(1);
        assert_eq!(pkt, [5, 80, 5, 1, 0x5B]);
    }

    #[test]
    fn switch_ack_ignores_input_reports() {
        let mut report = [0u8; 32];
        report[0] = 4;
        report[5] = 0;
        assert!(parse_dinput_switch_ack(&report).is_none());
        report[3] = 0x50;
        report[4] = 0x05;
        report[5] = 0;
        assert_eq!(parse_dinput_switch_ack(&report), Some(true));
    }
}
