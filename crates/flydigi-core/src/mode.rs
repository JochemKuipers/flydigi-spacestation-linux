//! DInput ↔ XInput mode switching.
//!
//! Evidence: SS3 `DongleCommand` + live pyusb handshake 2026-12-07.

use crate::dinput;

/// DInput→XInput vendor command (`05 ED`).
#[must_use]
pub fn dinput_to_xinput_packet() -> [u8; 12] {
    dinput::cmd12(237, &[])
}

/// Xbox 360 wired rumble OUT report (`[00 08 00 lo hi 00 00 00]`).
///
/// Used for XInput↔DInput handshake (and SS4 while the pad is in XInput).
/// Day-to-day Linux rumble stays on DInput IF2 `05 0F` (32 B).
#[must_use]
pub fn xbox_rumble_packet(low: u8, high: u8) -> [u8; 8] {
    [0x00, 0x08, 0x00, low, high, 0x00, 0x00, 0x00]
}

/// Xbox 360 rumble OUT report that triggers Flydigi XInput→DInput.
///
/// Endpoint interrupt OUT; four steps with ~100–150 ms between them.
#[must_use]
pub fn xinput_to_dinput_rumble_sequence() -> [[u8; 8]; 4] {
    [
        xbox_rumble_packet(0xAA, 0xBB),
        xbox_rumble_packet(0xBB, 0xAA),
        xbox_rumble_packet(0xAA, 0xBB),
        xbox_rumble_packet(0x00, 0x00),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dinput_switch_cmd() {
        let p = dinput_to_xinput_packet();
        assert_eq!(p[0], 5);
        assert_eq!(p[1], 237);
    }

    #[test]
    fn rumble_magic_bytes() {
        let seq = xinput_to_dinput_rumble_sequence();
        assert_eq!(seq[0][3], 0xAA);
        assert_eq!(seq[0][4], 0xBB);
        assert_eq!(seq[1][3], 0xBB);
        assert_eq!(seq[3][3], 0);
    }

    #[test]
    fn xbox_rumble_shape() {
        assert_eq!(
            &xbox_rumble_packet(0x70, 0x70)[..],
            &[0x00, 0x08, 0x00, 0x70, 0x70, 0x00, 0x00, 0x00]
        );
    }
}
