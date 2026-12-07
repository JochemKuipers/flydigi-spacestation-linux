//! Vader 4 Pro HID OTA framing — Space Station 3 `FmUpgradeSwViewModel.ota_write`.
//!
//! Channel: USB usage page **FFEF**, report **5**, 64 B OUT (IF3). Daemon IF2
//! (`FFA0`) is a different node. Wire from SS3 decompile + `docs/firmware.md`
//! / `archive/firmware/f4/README.md`.
//!
//! Safety: an OTA **start** puts the pad in firmware-update mode. Always pair
//! start with **finish** (preflight and abort).

use crate::firmware::{crc16_ss3, inspect_image};

pub const REPORT_ID: u8 = 0x05;
pub const OUT_LEN: usize = 64;
pub const CELL: usize = 16;

/// Pad image to `size+16` with `0xFF` (SS3 `source_binchar`).
pub fn prepare_image(raw: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let info = inspect_image(raw)?;
    let size = info.payload_size as usize;
    let mut buf = vec![0xFFu8; size + 16];
    buf[..size].copy_from_slice(&raw[..size]);
    Ok((buf, info.payload_size, info.trailer_crc))
}

/// Report-5 OUT body for OTA start: `[2,2,0,1,0xFF]`.
#[must_use]
pub fn start_body() -> [u8; 5] {
    [2, 2, 0, 1, 0xFF]
}

/// Finish body after report ID. `last_index` is the last **cell** index.
#[must_use]
pub fn finish_body(last_index: u16) -> [u8; 9] {
    let ones = (0x10000u32.wrapping_sub(u32::from(last_index))) as u16;
    [
        2,
        6,
        0,
        2,
        0xFF,
        (last_index & 0xFF) as u8,
        (last_index >> 8) as u8,
        (ones & 0xFF) as u8,
        (ones >> 8) as u8,
    ]
}

/// Pack a short body into a 64 B report-5 OUT.
#[must_use]
pub fn pack_out(body: &[u8]) -> [u8; OUT_LEN] {
    let mut out = [0u8; OUT_LEN];
    out[0] = REPORT_ID;
    let n = body.len().min(OUT_LEN - 1);
    out[1..1 + n].copy_from_slice(&body[..n]);
    out
}

/// One 20-byte OTA data cell (index + 16 payload + crc16).
#[must_use]
pub fn make_cell(index: u16, payload16: &[u8; 16]) -> [u8; 20] {
    let mut cell = [0u8; 20];
    cell[0] = (index & 0xFF) as u8;
    cell[1] = (index >> 8) as u8;
    cell[2..18].copy_from_slice(payload16);
    let crc = crc16_ss3(&cell[..18]);
    cell[18] = (crc & 0xFF) as u8;
    cell[19] = (crc >> 8) as u8;
    cell
}

/// SS3 success IN: `[5,2,3,0,6,0xFF,0]`.
#[must_use]
pub fn is_success_status(data: &[u8]) -> bool {
    data.len() >= 7
        && data[0] == 5
        && data[1] == 2
        && data[2] == 3
        && data[3] == 0
        && data[4] == 6
        && data[5] == 0xFF
        && data[6] == 0
}

/// SS3 fail IN: same shape with `status != 0`.
#[must_use]
pub fn is_fail_status(data: &[u8]) -> bool {
    data.len() >= 7
        && data[0] == 5
        && data[1] == 2
        && data[2] == 3
        && data[3] == 0
        && data[4] == 6
        && data[5] == 0xFF
        && data[6] != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_and_finish_shapes() {
        let s = pack_out(&start_body());
        assert_eq!(&s[..6], &[5, 2, 2, 0, 1, 0xFF]);
        let f = pack_out(&finish_body(1));
        assert_eq!(&f[1..6], &[2, 6, 0, 2, 0xFF]);
        assert_eq!(&f[6..10], &[1, 0, 0xFF, 0xFF]);
    }

    #[test]
    fn prepare_pads_ff() {
        let mut raw = vec![0u8; 64];
        raw[24..28].copy_from_slice(&32u32.to_le_bytes());
        raw[28..32].copy_from_slice(&0xA1B2_C3D4u32.to_le_bytes());
        let (img, size, crc) = prepare_image(&raw).unwrap();
        assert_eq!(size, 32);
        assert_eq!(crc, 0xA1B2_C3D4);
        assert_eq!(img.len(), 48);
        assert!(img[32..].iter().all(|&b| b == 0xFF));
    }

    #[test]
    fn cell_crc_stable() {
        let c = make_cell(0, &[0u8; 16]);
        assert_eq!(c[0], 0);
        assert_ne!(c[18] | c[19], 0); // not both zero for empty usually — just len
        assert_eq!(c.len(), 20);
    }
}
