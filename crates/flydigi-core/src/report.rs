//! IF2 V1 input report (`04 FE…`).
//!
//! Layout: SDL `SDL_hidapi_flydigi.c` HandleStatePacketV1 + live captures.

use std::collections::BTreeMap;

pub const REPORT_ID: u8 = 0x04;
pub const MAGIC: u8 = 0xFE;
pub const PACKET_LEN: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V1Report {
    pub buttons: BTreeMap<&'static str, bool>,
    pub hat: u8,
    pub hat_x: i8,
    pub hat_y: i8,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
    pub accel: (i16, i16, i16),
    pub gyro: (i16, i16, i16),
}

fn i16_le(lo: u8, hi: u8) -> i16 {
    i16::from_le_bytes([lo, hi])
}

fn stick(u8v: u8) -> i16 {
    if u8v == 0x7F {
        0
    } else {
        let v = (i32::from(u8v) - 0x7F) * 32767 / 0x7F;
        i16::try_from(v.clamp(i32::from(i16::MIN), i32::from(i16::MAX))).unwrap_or(0)
    }
}

fn hat_xy(hat: u8) -> (i8, i8) {
    match hat {
        0x01 => (0, -1),
        0x03 => (1, -1),
        0x02 => (1, 0),
        0x06 => (1, 1),
        0x04 => (0, 1),
        0x0C => (-1, 1),
        0x08 => (-1, 0),
        0x09 => (-1, -1),
        _ => (0, 0),
    }
}

/// Parse a 32-byte IF2 V1 state packet.
#[must_use]
pub fn parse_v1(data: &[u8]) -> Option<V1Report> {
    if data.len() < PACKET_LEN || data[0] != REPORT_ID || data[1] != MAGIC {
        return None;
    }
    let b7 = data[7];
    let b8 = data[8];
    let b9 = data[9];
    let b10 = data[10];
    let hat = b9 & 0x0F;
    let (hat_x, hat_y) = hat_xy(hat);

    let mut buttons = BTreeMap::new();
    buttons.insert("a", b9 & 0x10 != 0);
    buttons.insert("b", b9 & 0x20 != 0);
    buttons.insert("select", b9 & 0x40 != 0);
    buttons.insert("x", b9 & 0x80 != 0);
    buttons.insert("y", b10 & 0x01 != 0);
    buttons.insert("start", b10 & 0x02 != 0);
    buttons.insert("lb", b10 & 0x04 != 0);
    buttons.insert("rb", b10 & 0x08 != 0);
    buttons.insert("ls", b10 & 0x40 != 0);
    buttons.insert("rs", b10 & 0x80 != 0);
    buttons.insert("guide", b8 & 0x08 != 0);
    buttons.insert("fn", b8 & 0x01 != 0);
    buttons.insert("c", b7 & 0x01 != 0);
    buttons.insert("z", b7 & 0x02 != 0);
    buttons.insert("m1", b7 & 0x04 != 0);
    buttons.insert("m2", b7 & 0x08 != 0);
    buttons.insert("m3", b7 & 0x10 != 0);
    buttons.insert("m4", b7 & 0x20 != 0);

    Some(V1Report {
        buttons,
        hat,
        hat_x,
        hat_y,
        lx: stick(data[17]),
        ly: stick(data[19]),
        rx: stick(data[21]),
        ry: stick(data[22]),
        lt: data[23],
        rt: data[24],
        accel: (
            i16_le(data[11], data[12]),
            i16_le(data[15], data[16]),
            i16_le(data[13], data[14]),
        ),
        gyro: (
            i16_le(data[26], data[27]),
            i16_le(data[18], data[20]),
            i16_le(data[29], data[30]),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn neutral() -> [u8; 32] {
        let mut d = [0u8; 32];
        d[0] = REPORT_ID;
        d[1] = MAGIC;
        d[17] = 0x7F;
        d[19] = 0x7F;
        d[21] = 0x7F;
        d[22] = 0x7F;
        d
    }

    #[test]
    fn rejects_wrong_magic() {
        let mut d = neutral();
        d[1] = 0x00;
        assert!(parse_v1(&d).is_none());
    }

    #[test]
    fn neutral_sticks_zero() {
        let r = parse_v1(&neutral()).expect("parse");
        assert_eq!((r.lx, r.ly, r.rx, r.ry), (0, 0, 0, 0));
        assert_eq!((r.lt, r.rt), (0, 0));
        assert!(!r.buttons.values().any(|&v| v));
    }

    #[test]
    fn face_buttons_and_hat() {
        let mut d = neutral();
        d[9] = 0x10 | 0x02; // A + hat east
        d[10] = 0x01; // Y
        d[7] = 0x04 | 0x20; // M1 + M4
        let r = parse_v1(&d).expect("parse");
        assert!(r.buttons["a"]);
        assert!(r.buttons["y"]);
        assert!(r.buttons["m1"]);
        assert!(r.buttons["m4"]);
        assert_eq!((r.hat_x, r.hat_y), (1, 0));
    }

    #[test]
    fn stick_full_right() {
        let mut d = neutral();
        d[17] = 0xFF;
        let r = parse_v1(&d).expect("parse");
        assert_eq!(r.lx, 32767);
    }
}
