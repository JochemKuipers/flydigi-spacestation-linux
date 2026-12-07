//! Config / LED parcel framing for DInput IF2.
//!
//! Wire layout matches the working Python `flydigi.dinput_proto` path
//! (header + `[5, inner, 10×data, 0xA0, idx]` chunks of 14 bytes).

use crate::dinput::{
    CMD_READ_CONFIG, CMD_WRITE_CONFIG_FLASH, CMD_WRITE_CONFIG_START, CMD_WRITE_LED_PARTIAL,
    CMD_WRITE_LED_START, REPORT_ID,
};

pub const MAX_PARCEL: usize = 10;
pub const CONFIG_PACKAGES_V13: usize = 84;
pub const LED_PACKAGES: usize = 49;
pub const PARCEL_WIRE_LEN: usize = MAX_PARCEL + 4; // 14

/// Build the write-config start packet (cmd 234), 14 bytes.
#[must_use]
pub fn write_config_start(parcel_count: u8, config_id: u8) -> [u8; PARCEL_WIRE_LEN] {
    let mut pkt = [0u8; PARCEL_WIRE_LEN];
    pkt[0] = REPORT_ID;
    pkt[1] = CMD_WRITE_CONFIG_START;
    pkt[2] = parcel_count;
    pkt[3] = 0xA0;
    pkt[4] = config_id;
    pkt
}

/// One data parcel for config write (inner cmd 34).
#[must_use]
pub fn write_config_parcel(index: u8, data: &[u8]) -> [u8; PARCEL_WIRE_LEN] {
    let mut pkt = [0u8; PARCEL_WIRE_LEN];
    pkt[0] = REPORT_ID;
    pkt[1] = 34;
    let n = data.len().min(MAX_PARCEL);
    pkt[2..2 + n].copy_from_slice(&data[..n]);
    pkt[12] = 0xA0;
    pkt[13] = index;
    pkt
}

/// Full gamepad config write stream: start header + one parcel per 10 bytes.
#[must_use]
pub fn gamepad_config_write_chunks(data: &[u8], config_id: u8) -> Vec<[u8; PARCEL_WIRE_LEN]> {
    let parcel_count = data.len().div_ceil(MAX_PARCEL).max(1) as u8;
    let mut out = Vec::with_capacity(usize::from(parcel_count) + 1);
    out.push(write_config_start(parcel_count, config_id));
    for i in 0..parcel_count {
        let start = usize::from(i) * MAX_PARCEL;
        let end = (start + MAX_PARCEL).min(data.len());
        let mut chunk = [0u8; MAX_PARCEL];
        chunk[..end - start].copy_from_slice(&data[start..end]);
        out.push(write_config_parcel(i, &chunk));
    }
    out
}

/// Stage config for fw 6.9.x: omit the final data parcel, keep the header.
#[must_use]
pub fn gamepad_config_stage_chunks(data: &[u8], config_id: u8) -> Vec<[u8; PARCEL_WIRE_LEN]> {
    let mut chunks = gamepad_config_write_chunks(data, config_id);
    if chunks.len() > 1 {
        chunks.pop();
    }
    chunks
}

/// Partial flash start (`DongleCommand.getStartFlashCommand`): cmd **239**.
///
/// Wire: `[5, 239, startIndex, pkgLength, 0xA0, configId, 0…]`.
#[must_use]
pub fn write_config_flash_start(
    start_index: u8,
    pkg_length: u8,
    config_id: u8,
) -> [u8; PARCEL_WIRE_LEN] {
    let mut pkt = [0u8; PARCEL_WIRE_LEN];
    pkt[0] = REPORT_ID;
    pkt[1] = CMD_WRITE_CONFIG_FLASH;
    pkt[2] = start_index;
    pkt[3] = pkg_length;
    pkt[4] = 0xA0;
    pkt[5] = config_id;
    pkt
}

/// Contiguous changed-parcel range between `old` and `new` config blobs.
///
/// Returns `(start_index, parcel_count)` or `None` if identical.
#[must_use]
pub fn changed_parcel_span(old: &[u8], new: &[u8]) -> Option<(u8, u8)> {
    let n = old.len().min(new.len());
    let parcels = n.div_ceil(MAX_PARCEL);
    let mut first = None;
    let mut last = 0u8;
    for i in 0..parcels {
        let start = i * MAX_PARCEL;
        let end = (start + MAX_PARCEL).min(n);
        if old[start..end] != new[start..end] {
            if first.is_none() {
                first = Some(i as u8);
            }
            last = i as u8;
        }
    }
    // Trailing bytes only in `new`.
    if new.len() > old.len() {
        let start_p = old.len() / MAX_PARCEL;
        let end_p = new.len().div_ceil(MAX_PARCEL).saturating_sub(1);
        if first.is_none() {
            first = Some(start_p as u8);
        }
        last = last.max(end_p as u8);
    }
    let first = first?;
    Some((first, last - first + 1))
}

/// Differential flash stream used by SS `ApplyFlashConfigInfo`.
///
/// Falls back to `None` when more than half the parcels changed (caller should
/// full-stage instead).
#[must_use]
pub fn gamepad_config_partial_chunks(
    data: &[u8],
    previous: &[u8],
    config_id: u8,
) -> Option<Vec<[u8; PARCEL_WIRE_LEN]>> {
    let (start, count) = changed_parcel_span(previous, data)?;
    let total = data.len().div_ceil(MAX_PARCEL).max(1) as u8;
    if count == 0 || count > total / 2 {
        return None;
    }
    let mut out = Vec::with_capacity(usize::from(count) + 1);
    out.push(write_config_flash_start(start, count, config_id));
    for i in 0..count {
        let idx = start + i;
        let off = usize::from(idx) * MAX_PARCEL;
        let end = (off + MAX_PARCEL).min(data.len());
        let mut chunk = [0u8; MAX_PARCEL];
        if off < data.len() {
            chunk[..end - off].copy_from_slice(&data[off..end]);
        }
        out.push(write_config_parcel(idx, &chunk));
    }
    Some(out)
}

/// LED write start (cmd 231) — full rewrite.
#[must_use]
pub fn write_led_start(config_id: u8, parcel_count: u8) -> [u8; PARCEL_WIRE_LEN] {
    let mut pkt = [0u8; PARCEL_WIRE_LEN];
    pkt[0] = REPORT_ID;
    pkt[1] = CMD_WRITE_LED_START;
    pkt[2] = config_id;
    pkt[3] = parcel_count;
    pkt
}

/// LED partial write start (cmd 230): `configId, startIndex, pkgLength`.
#[must_use]
pub fn write_led_partial_start(
    config_id: u8,
    start_index: u8,
    pkg_length: u8,
) -> [u8; PARCEL_WIRE_LEN] {
    let mut pkt = [0u8; PARCEL_WIRE_LEN];
    pkt[0] = REPORT_ID;
    pkt[1] = CMD_WRITE_LED_PARTIAL;
    pkt[2] = config_id;
    pkt[3] = start_index;
    pkt[4] = pkg_length;
    pkt
}

/// LED data parcel (inner cmd 51).
#[must_use]
pub fn write_led_parcel(index: u8, data: &[u8]) -> [u8; PARCEL_WIRE_LEN] {
    let mut pkt = [0u8; PARCEL_WIRE_LEN];
    pkt[0] = REPORT_ID;
    pkt[1] = 51;
    let n = data.len().min(MAX_PARCEL);
    pkt[2..2 + n].copy_from_slice(&data[..n]);
    pkt[12] = 0xA0;
    pkt[13] = index;
    pkt
}

/// Full LED write stream: start header + data parcels.
#[must_use]
pub fn led_config_write_chunks(data: &[u8], config_id: u8) -> Vec<[u8; PARCEL_WIRE_LEN]> {
    let parcel_count = data.len().div_ceil(MAX_PARCEL).max(1) as u8;
    let mut out = Vec::with_capacity(usize::from(parcel_count) + 1);
    out.push(write_led_start(config_id, parcel_count));
    for i in 0..parcel_count {
        let start = usize::from(i) * MAX_PARCEL;
        let end = (start + MAX_PARCEL).min(data.len());
        let mut chunk = [0u8; MAX_PARCEL];
        chunk[..end - start].copy_from_slice(&data[start..end]);
        out.push(write_led_parcel(i, &chunk));
    }
    out
}

/// Partial LED write stream (cmd 230): rewrite from `start_index` for `pkg_length` parcels.
#[must_use]
pub fn led_config_partial_chunks(
    data: &[u8],
    config_id: u8,
    start_index: u8,
    pkg_length: u8,
) -> Vec<[u8; PARCEL_WIRE_LEN]> {
    let total = data.len().div_ceil(MAX_PARCEL).max(1) as u8;
    let start = start_index.min(total.saturating_sub(1));
    let count = pkg_length.max(1).min(total.saturating_sub(start));
    let mut out = Vec::with_capacity(usize::from(count) + 1);
    out.push(write_led_partial_start(config_id, start, count));
    for i in 0..count {
        let idx = start + i;
        let off = usize::from(idx) * MAX_PARCEL;
        let end = (off + MAX_PARCEL).min(data.len());
        let mut chunk = [0u8; MAX_PARCEL];
        if off < data.len() {
            chunk[..end - off].copy_from_slice(&data[off..end]);
        }
        out.push(write_led_parcel(idx, &chunk));
    }
    out
}

/// Read-LED request (cmd 229) — short 12 B OUT.
#[must_use]
pub fn read_led_cmd(config_id: u8) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = REPORT_ID;
    pkt[1] = crate::dinput::CMD_READ_LED;
    pkt[2] = config_id;
    pkt
}

/// Parse an LED-read parcel reply (`data[15]==229`).
#[must_use]
pub fn parse_led_parcel(data: &[u8]) -> Option<(u8, [u8; MAX_PARCEL])> {
    if data.len() < 16 || data[15] != crate::dinput::CMD_READ_LED {
        return None;
    }
    let idx = data[3];
    let mut chunk = [0u8; MAX_PARCEL];
    chunk.copy_from_slice(&data[5..15]);
    Some((idx, chunk))
}

/// Read-config request (cmd 235) — short 12 B OUT.
#[must_use]
pub fn read_config_cmd(config_id: u8) -> [u8; 12] {
    let mut pkt = [0u8; 12];
    pkt[0] = REPORT_ID;
    pkt[1] = CMD_READ_CONFIG;
    pkt[2] = config_id;
    pkt
}

/// Parse a config-read parcel reply.
///
/// Observed: byte[15]==235, chunk idx in [3], 10 data bytes at [5..15].
#[must_use]
pub fn parse_config_parcel(data: &[u8]) -> Option<(u8, [u8; MAX_PARCEL])> {
    if data.len() < 16 || data[15] != CMD_READ_CONFIG {
        return None;
    }
    let idx = data[3];
    let mut chunk = [0u8; MAX_PARCEL];
    chunk.copy_from_slice(&data[5..15]);
    Some((idx, chunk))
}

/// Parse a write ACK (`data[15]` in {234, 239, 231, 230, 51, 34}); returns `data[3]` index.
#[must_use]
pub fn parse_write_ack(data: &[u8]) -> Option<(u8, u8)> {
    if data.len() < 16 {
        return None;
    }
    let cmd = data[15];
    if cmd == CMD_WRITE_CONFIG_START
        || cmd == CMD_WRITE_CONFIG_FLASH
        || cmd == CMD_WRITE_LED_START
        || cmd == CMD_WRITE_LED_PARTIAL
        || cmd == 51
        || cmd == 34
    {
        return Some((cmd, data[3]));
    }
    None
}

/// Assemble ordered parcels into a contiguous blob (missing slots = 0).
#[must_use]
pub fn assemble_parcels(chunks: &[(u8, [u8; MAX_PARCEL])], expected: usize) -> Vec<u8> {
    let mut map = std::collections::BTreeMap::new();
    for (idx, data) in chunks {
        map.insert(*idx, *data);
    }
    let mut out = Vec::with_capacity(expected * MAX_PARCEL);
    for i in 0..expected as u8 {
        out.extend_from_slice(&map.get(&i).copied().unwrap_or([0; MAX_PARCEL]));
    }
    out
}

/// Expected parcel count from parcel-0 payload (v1.3+: byte[2] = max index).
///
/// Cap at `CONFIG_PACKAGES_V13` (840 B). Some empty slots report max-index 84
/// which would wait forever for a 85th parcel that never completes the blob.
#[must_use]
pub fn expected_from_parcel0(payload: &[u8], fallback: usize) -> usize {
    if payload.len() >= 3 && payload[0] == 1 && payload[1] >= 3 {
        fallback
            .max(usize::from(payload[2]) + 1)
            .min(CONFIG_PACKAGES_V13)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assemble_two_parcels() {
        let a = [1u8; 10];
        let b = [2u8; 10];
        let blob = assemble_parcels(&[(0, a), (1, b)], 2);
        assert_eq!(blob.len(), 20);
        assert_eq!(&blob[..10], &a);
        assert_eq!(&blob[10..], &b);
    }

    #[test]
    fn parse_parcel_shape() {
        let mut d = [0u8; 32];
        d[3] = 7;
        d[5..15].fill(0xAB);
        d[15] = 235;
        let (idx, chunk) = parse_config_parcel(&d).expect("parcel");
        assert_eq!(idx, 7);
        assert!(chunk.iter().all(|&b| b == 0xAB));
    }

    #[test]
    fn write_start_matches_python() {
        let pkt = write_config_start(84, 0);
        assert_eq!(&pkt[..5], &[5, 234, 84, 0xA0, 0]);
        assert_eq!(pkt.len(), 14);
    }

    #[test]
    fn write_data_parcel_layout() {
        let data = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        let pkt = write_config_parcel(3, &data);
        assert_eq!(pkt[0], 5);
        assert_eq!(pkt[1], 34);
        assert_eq!(&pkt[2..12], &data);
        assert_eq!(pkt[12], 0xA0);
        assert_eq!(pkt[13], 3);
    }

    #[test]
    fn stage_omits_last_data_parcel() {
        let data = vec![0u8; 840];
        let full = gamepad_config_write_chunks(&data, 0);
        let staged = gamepad_config_stage_chunks(&data, 0);
        assert_eq!(full.len(), 85); // header + 84
        assert_eq!(staged.len(), 84); // header + 83
        assert_eq!(staged[..83], full[..83]);
    }

    #[test]
    fn flash_start_matches_ss3() {
        let pkt = write_config_flash_start(10, 3, 1);
        assert_eq!(&pkt[..6], &[5, 239, 10, 3, 0xA0, 1]);
    }

    #[test]
    fn partial_span_and_chunks() {
        let mut old = vec![0u8; 840];
        let mut new = old.clone();
        // Parcel 11 (offset 110) covers stick curve start @109 — flip a few bytes.
        new[110] = 7;
        new[111] = 8;
        assert_eq!(changed_parcel_span(&old, &new), Some((11, 1)));
        let chunks = gamepad_config_partial_chunks(&new, &old, 0).expect("partial");
        assert_eq!(chunks[0][1], 239);
        assert_eq!(chunks[0][2], 11);
        assert_eq!(chunks[0][3], 1);
        assert_eq!(chunks.len(), 2); // start + 1 data
        assert_eq!(chunks[1][13], 11);
        // Identical → None
        assert!(gamepad_config_partial_chunks(&old, &old, 0).is_none());
        let _ = (&mut old, &mut new);
    }
}
