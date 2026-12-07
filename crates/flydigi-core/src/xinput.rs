//! XInput (`045e:028e`) Flydigi payload framing (`A5` at offset 14).
//!
//! Evidence: `docs/re/xinput-framing.md`, SS4 service log.

/// Magic prefix for Flydigi commands inside the Xbox HID report.
pub const MAGIC: u8 = 0xA5;

/// Byte offset of `A5` inside the logged Xbox reports.
pub const MAGIC_OFFSET: usize = 14;

/// XInput command ids (second byte after `A5`).
pub mod cmd {
    pub const HEARTBEAT: u8 = 0x10;
    pub const CURRENT_CFG: u8 = 0x20;
    pub const READ_MAPPING: u8 = 0x21;
    pub const WRITE_START: u8 = 0x23;
    pub const WRITE_PACK: u8 = 0x24;
    pub const READ_RGB: u8 = 0x26;
    pub const SUBCMD_50: u8 = 0x50;
    pub const UID: u8 = 0xA0;
}

/// Subcommands under `0x50`.
pub mod sub {
    pub const SAVE_FLASH: u8 = 0x03;
    pub const ALL_RANDOM: u8 = 0x04;
    pub const APPLY_CFG: u8 = 0x05;
}

/// Extract the `A5 …` payload from a full Xbox HID report, if present.
#[must_use]
pub fn payload_from_report(report: &[u8]) -> Option<&[u8]> {
    if report.len() > MAGIC_OFFSET && report[MAGIC_OFFSET] == MAGIC {
        return Some(&report[MAGIC_OFFSET..]);
    }
    report.iter().position(|&b| b == MAGIC).map(|i| &report[i..])
}

/// Build SaveFlash payload bytes starting at `A5` (not a full Xbox report).
#[must_use]
pub fn saveflash_payload(random_id: u16) -> [u8; 6] {
    let (tag0, tag1) = crate::flash::tags_from_random_id(random_id);
    [
        MAGIC,
        cmd::SUBCMD_50,
        sub::SAVE_FLASH,
        tag0,
        tag1,
        crate::flash::ss3_saveflash_checksum(tag0, tag1),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_payload_at_offset_14() {
        let mut report = [0u8; 32];
        report[MAGIC_OFFSET] = MAGIC;
        report[MAGIC_OFFSET + 1] = 0x50;
        report[MAGIC_OFFSET + 2] = 0x03;
        report[MAGIC_OFFSET + 3] = 0x0C;
        report[MAGIC_OFFSET + 4] = 0x97;
        let p = payload_from_report(&report).expect("payload");
        assert_eq!(&p[..5], &[0xA5, 0x50, 0x03, 0x0C, 0x97]);
    }

    #[test]
    fn saveflash_payload_matches_usbmon_capture() {
        // captures/ss-remap-save: A5 50 03 0C 97 …
        let p = saveflash_payload(0x0C97);
        assert_eq!(&p[..5], &[0xA5, 0x50, 0x03, 0x0C, 0x97]);
        assert_eq!(p[5], 0xF6);
    }
}
