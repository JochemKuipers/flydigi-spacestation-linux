//! Onboard LED config blob (IF2 cmd 229/231).
//!
//! Layout matches Python `flydigi.dinput_proto.LedConfig` / SS4 NewLedTypeDto.

pub const HEADER_LEN: usize = 20;
pub const GROUP_COUNT: usize = 16;
pub const FRAMES_PER_GROUP: usize = 10;
pub const BLOB_LEN: usize = HEADER_LEN + GROUP_COUNT * FRAMES_PER_GROUP * 3; // 500
pub const MODE_OFF: u8 = 0;
pub const MODE_FLOW: u8 = 1;
pub const MODE_BREATH: u8 = 2;
pub const MODE_GRADIENT: u8 = 3;
pub const MODE_FEEDBACK: u8 = 4;
pub const MODE_STEADY: u8 = 5;
pub const MODE_CLOSE: u8 = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedConfig {
    pub version: [u8; 2],
    pub type_: u8,
    pub loop_start: u8,
    pub loop_end: u8,
    pub loop_time: u8,
    pub light_scale: u8,
    pub rgb_num: u8,
    pub led_mode: u8,
    pub reserve: [u8; 11],
    /// Up to 16 groups × 10 RGB frames.
    pub groups: Vec<Vec<(u8, u8, u8)>>,
}

impl Default for LedConfig {
    fn default() -> Self {
        Self {
            version: [1, 0],
            type_: 0,
            loop_start: 0,
            loop_end: 0,
            loop_time: 15,
            light_scale: 100,
            rgb_num: 5,
            led_mode: MODE_STEADY,
            reserve: [0xFF; 11],
            groups: Vec::new(),
        }
    }
}

fn units3(color: (u8, u8, u8)) -> Vec<(u8, u8, u8)> {
    let mut v = vec![(0, 0, 0); FRAMES_PER_GROUP];
    v[0] = color;
    v
}

fn dim(c: (u8, u8, u8)) -> (u8, u8, u8) {
    (
        ((u16::from(c.0) * 4) / 5) as u8,
        ((u16::from(c.1) * 4) / 5) as u8,
        ((u16::from(c.2) * 4) / 5) as u8,
    )
}

fn breath_units(color: (u8, u8, u8), dimming: bool) -> Vec<(u8, u8, u8)> {
    let mut out = Vec::with_capacity(FRAMES_PER_GROUP);
    for i in 0..FRAMES_PER_GROUP {
        if i % 2 == 0 {
            out.push(if dimming { dim(color) } else { color });
        } else {
            out.push((0, 0, 0));
        }
    }
    out
}

fn loop_time_from_speed(speed: u8) -> u8 {
    // SS: LoopTime≈15 at mid UI speed; higher speed → lower time.
    let t = ((15i32 * (150 - i32::from(speed))) / 100).clamp(5, 40);
    t as u8
}

fn zero_frames() -> Vec<(u8, u8, u8)> {
    vec![(0, 0, 0); FRAMES_PER_GROUP]
}

fn units2(c1: (u8, u8, u8), c2: (u8, u8, u8)) -> Vec<(u8, u8, u8)> {
    let mut v = zero_frames();
    v[0] = c1;
    v[1] = c2;
    v
}

/// Official Dynamic glow / FLOW rainbow chase (`NewLedTypeDto.ledUnits[0]`, 5 LEDs).
const FLOW_TABLE: [[(u8, u8, u8); FRAMES_PER_GROUP]; 5] = [
    [
        (50, 50, 0),
        (0, 100, 0),
        (0, 50, 50),
        (0, 0, 100),
        (50, 0, 50),
        (100, 0, 0),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
    ],
    [
        (24, 76, 0),
        (0, 76, 24),
        (0, 0, 100),
        (24, 0, 76),
        (76, 0, 24),
        (76, 24, 0),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
    ],
    [
        (0, 100, 0),
        (0, 50, 50),
        (0, 50, 50),
        (50, 0, 50),
        (100, 0, 0),
        (50, 50, 0),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
    ],
    [
        (100, 0, 0),
        (50, 50, 0),
        (0, 100, 0),
        (0, 50, 50),
        (0, 0, 100),
        (50, 0, 50),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
    ],
    [
        (76, 24, 0),
        (24, 76, 0),
        (0, 76, 24),
        (0, 76, 24),
        (24, 0, 76),
        (76, 0, 24),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
        (0, 116, 255),
    ],
];

/// Steady ON colour across 5 LEDs.
#[must_use]
pub fn steady(r: u8, g: u8, b: u8, brightness: u8) -> LedConfig {
    let color = (r, g, b);
    let groups = (0..5).map(|_| units3(color)).collect();
    LedConfig {
        led_mode: MODE_STEADY,
        rgb_num: 5,
        loop_end: 0,
        loop_time: 15,
        light_scale: brightness.min(100),
        groups,
        ..LedConfig::default()
    }
}

/// Official Close / off.
#[must_use]
pub fn close() -> LedConfig {
    LedConfig {
        led_mode: MODE_CLOSE,
        rgb_num: 5,
        light_scale: 0,
        groups: (0..5).map(|_| zero_frames()).collect(),
        ..LedConfig::default()
    }
}

/// Dynamic glow (FLOW) — official rainbow chase table, not tinted by RGB.
#[must_use]
pub fn flow(brightness: u8, speed: u8) -> LedConfig {
    let groups = FLOW_TABLE.iter().map(|frames| frames.to_vec()).collect();
    LedConfig {
        led_mode: MODE_FLOW,
        rgb_num: 5,
        loop_end: 5,
        loop_time: loop_time_from_speed(speed),
        light_scale: brightness.min(100),
        groups,
        ..LedConfig::default()
    }
}

/// Simple breath (custom colour).
#[must_use]
pub fn breath(r: u8, g: u8, b: u8, brightness: u8, speed: u8) -> LedConfig {
    let color = (r, g, b);
    let groups = vec![
        breath_units(color, false),
        breath_units(color, true),
        zero_frames(),
        zero_frames(),
        breath_units(color, true),
    ];
    LedConfig {
        led_mode: MODE_BREATH,
        rgb_num: 5,
        loop_end: 9,
        loop_time: loop_time_from_speed(speed),
        light_scale: brightness.min(100),
        groups,
        ..LedConfig::default()
    }
}

/// Two-colour gradient fade.
#[must_use]
pub fn gradient(r: u8, g: u8, b: u8, brightness: u8, speed: u8) -> LedConfig {
    let c1 = (r, g, b);
    let c2 = (255u8.saturating_sub(r), 255u8.saturating_sub(g), 255u8.saturating_sub(b));
    let groups = (0..5).map(|_| units2(c1, c2)).collect();
    LedConfig {
        led_mode: MODE_GRADIENT,
        rgb_num: 5,
        loop_end: 1,
        loop_time: loop_time_from_speed(speed),
        light_scale: brightness.min(100),
        groups,
        ..LedConfig::default()
    }
}

/// Vibration-linked feedback (type=1).
#[must_use]
pub fn feedback(r: u8, g: u8, b: u8, brightness: u8, speed: u8) -> LedConfig {
    let color = (r, g, b);
    let groups = vec![
        units3(color),
        units3(dim(color)),
        zero_frames(),
        zero_frames(),
        units3(dim(color)),
    ];
    LedConfig {
        led_mode: MODE_FEEDBACK,
        type_: 1,
        rgb_num: 5,
        loop_end: 1,
        loop_time: loop_time_from_speed(speed),
        light_scale: brightness.min(100),
        groups,
        ..LedConfig::default()
    }
}

/// Encode to the 500-byte wire blob.
#[must_use]
pub fn encode(cfg: &LedConfig) -> Vec<u8> {
    let mut out = Vec::with_capacity(BLOB_LEN);
    out.extend_from_slice(&cfg.version);
    out.push(cfg.type_);
    out.push(cfg.loop_start);
    out.push(cfg.loop_end);
    out.push(cfg.loop_time);
    out.push(cfg.light_scale);
    out.push(cfg.rgb_num);
    out.push(cfg.led_mode);
    out.extend_from_slice(&cfg.reserve);
    let mut groups = cfg.groups.clone();
    while groups.len() < GROUP_COUNT {
        groups.push(vec![(0, 0, 0); FRAMES_PER_GROUP]);
    }
    for g in groups.iter().take(GROUP_COUNT) {
        let mut units = g.clone();
        while units.len() < FRAMES_PER_GROUP {
            units.push((0, 0, 0));
        }
        for (r, g_, b) in units.iter().take(FRAMES_PER_GROUP) {
            out.extend_from_slice(&[*r, *g_, *b]);
        }
    }
    debug_assert_eq!(out.len(), BLOB_LEN);
    out
}

/// Decode a LED blob (tolerates short tails).
#[must_use]
pub fn decode(data: &[u8]) -> Option<LedConfig> {
    if data.len() < HEADER_LEN {
        return None;
    }
    let mut cfg = LedConfig {
        version: [data[0], data[1]],
        type_: data[2],
        loop_start: data[3],
        loop_end: data[4],
        loop_time: data[5],
        light_scale: data[6],
        rgb_num: data[7],
        led_mode: data[8],
        reserve: [0xFF; 11],
        groups: Vec::new(),
    };
    cfg.reserve.copy_from_slice(&data[9..20]);
    let mut idx = HEADER_LEN;
    for _ in 0..15 {
        let mut units = Vec::with_capacity(FRAMES_PER_GROUP);
        for _ in 0..FRAMES_PER_GROUP {
            if idx + 2 >= data.len() {
                units.push((0, 0, 0));
            } else {
                units.push((data[idx], data[idx + 1], data[idx + 2]));
            }
            idx += 3;
        }
        cfg.groups.push(units);
    }
    Some(cfg)
}

/// Build from a simple IPC-style request (SS4 LED_TYPE_*).
#[must_use]
pub fn from_simple(mode: u8, r: u8, g: u8, b: u8, brightness: u8, speed: u8) -> LedConfig {
    match mode {
        MODE_CLOSE | MODE_OFF => close(),
        MODE_FLOW => flow(brightness, speed),
        MODE_BREATH => breath(r, g, b, brightness, speed),
        MODE_GRADIENT => gradient(r, g, b, brightness, speed),
        MODE_FEEDBACK => feedback(r, g, b, brightness, speed),
        _ => steady(r, g, b, brightness),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode_steady() {
        let cfg = steady(10, 20, 30, 80);
        let blob = encode(&cfg);
        assert_eq!(blob.len(), BLOB_LEN);
        let back = decode(&blob).expect("decode");
        assert_eq!(back.led_mode, MODE_STEADY);
        assert_eq!(back.light_scale, 80);
        assert_eq!(back.groups[0][0], (10, 20, 30));
    }

    #[test]
    fn close_mode() {
        let blob = encode(&close());
        let back = decode(&blob).unwrap();
        assert_eq!(back.led_mode, MODE_CLOSE);
    }

    #[test]
    fn from_simple_flow_not_steady() {
        let cfg = from_simple(MODE_FLOW, 50, 50, 0, 50, 16);
        assert_eq!(cfg.led_mode, MODE_FLOW);
        assert_eq!(cfg.loop_end, 5);
        assert_eq!(cfg.groups[0][0], (50, 50, 0));
    }
}
