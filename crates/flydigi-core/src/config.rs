//! Onboard config blob (v1.3 / 840 bytes) — decode/encode for IPC.
//!
//! Offsets from SS3 `GamepadConfigUtilsV2` / Python `flydigi.gamepad_config`.

use serde_json::{json, Value};

pub const BLOB_LEN_V13: usize = 840;
pub const RANDOM_OFFSET: usize = 225;
pub const KEYS_OFFSET: usize = 13;
pub const KEYS_LEN: usize = 96; // 32 × 3
pub const STICK_OFFSET: usize = 109;
pub const STICK_LEN: usize = 14; // 2 × 7
pub const TRIG_OFFSET: usize = 123;
pub const MOTION_OFFSET: usize = 137;
pub const MOTION_LEN: usize = 8;
pub const MOTOR_OFFSET: usize = 145;
pub const MOTOR_LEN: usize = 9;
pub const TRIGGER_MOTOR_OFFSET: usize = 154;
pub const TRIGGER_MOTOR_LEN: usize = 29;
pub const AUTO_TRIGGER_OFFSET: usize = 185;
pub const AUTO_TRIGGER_LEN: usize = 40;
pub const MACRO_OFFSET: usize = 230;
pub const MACRO_END: usize = 770; // exclusive — SS3 copies `[230, 770)`

pub const KEY_NAMES: [&str; 32] = [
    "UP", "RIGHT", "DOWN", "LEFT", "A", "B", "SELECT", "X", "Y", "START", "LB", "RB",
    "LT", "RT", "THUMBL", "THUMBR", "C", "Z", "M1", "M2", "M3", "M4", "M5", "M6",
    "MENU", "?", "?", "HOME", "BACK", "?", "?", "?",
];

/// One stick/trigger curve: type, zero/deadzone, two control points, end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StickCurve {
    pub curve_type: u8,
    pub deadzone: u8,
    pub p0x: u8,
    pub p0y: u8,
    pub p1x: u8,
    pub p1y: u8,
    pub end: u8,
}

impl StickCurve {
    #[must_use]
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < 7 {
            return None;
        }
        Some(Self {
            curve_type: b[0],
            deadzone: b[1],
            p0x: b[2],
            p0y: b[3],
            p1x: b[4],
            p1y: b[5],
            end: b[6],
        })
    }

    #[must_use]
    pub fn to_bytes(self) -> [u8; 7] {
        [
            self.curve_type,
            self.deadzone,
            self.p0x,
            self.p0y,
            self.p1x,
            self.p1y,
            self.end,
        ]
    }

    #[must_use]
    pub fn to_json(self) -> Value {
        json!({
            "type": self.curve_type,
            "zero": self.deadzone,
            "p0x": self.p0x, "p0y": self.p0y,
            "p1x": self.p1x, "p1y": self.p1y,
            "end": self.end,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyMap {
    pub key_id: u8,
    pub map_id: u8,
    pub turbo_type: u8,
    pub turbo: u8,
}

impl KeyMap {
    #[must_use]
    pub fn name(self) -> &'static str {
        KEY_NAMES
            .get(usize::from(self.key_id))
            .copied()
            .unwrap_or("?")
    }

    #[must_use]
    pub fn remapped(self) -> bool {
        if self.map_id == 255 || self.map_id == self.key_id {
            return false;
        }
        self.map_id == 254 || self.map_id == 32 || self.map_id < 32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotionBlock {
    pub map_type: u8,
    pub open_key_id: u8,
    pub open_map_method: u8,
    pub zero: u8,
    pub sens_x: u8,
    pub sens_y: u8,
    pub mode: u8,
    pub open_key_ext_id: u8,
}

impl MotionBlock {
    #[must_use]
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < MOTION_LEN {
            return None;
        }
        Some(Self {
            map_type: b[0],
            open_key_id: b[1],
            open_map_method: b[2],
            zero: b[3],
            sens_x: b[4],
            sens_y: b[5],
            mode: b[6],
            open_key_ext_id: b[7],
        })
    }

    #[must_use]
    pub fn to_bytes(self) -> [u8; MOTION_LEN] {
        [
            self.map_type,
            self.open_key_id,
            self.open_map_method,
            self.zero,
            self.sens_x,
            self.sens_y,
            self.mode,
            self.open_key_ext_id,
        ]
    }

    #[must_use]
    pub fn to_json(self) -> Value {
        json!({
            "map_type": self.map_type,
            "open_key_id": self.open_key_id,
            "open_map_method": self.open_map_method,
            "zero": self.zero,
            "sens_x": self.sens_x,
            "sens_y": self.sens_y,
            "mode": self.mode,
            "open_key_ext_id": self.open_key_ext_id,
        })
    }
}

/// Grip motor block (main_switch + L/R type/min/max/scale) — 9 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MotorBlock {
    pub main_switch: u8,
    pub left_type: u8,
    pub left_min: u8,
    pub left_max: u8,
    pub left_scale: u8,
    pub right_type: u8,
    pub right_min: u8,
    pub right_max: u8,
    pub right_scale: u8,
}

impl MotorBlock {
    #[must_use]
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < MOTOR_LEN {
            return None;
        }
        Some(Self {
            main_switch: b[0],
            left_type: b[1],
            left_min: b[2],
            left_max: b[3],
            left_scale: b[4],
            right_type: b[5],
            right_min: b[6],
            right_max: b[7],
            right_scale: b[8],
        })
    }

    /// Python IPC: `main_switch` bool where wire 0 = on.
    #[must_use]
    pub fn main_on(self) -> bool {
        self.main_switch == 0
    }

    #[must_use]
    pub fn to_json(self) -> Value {
        json!({
            "main_switch": self.main_on(),
            "left": {
                "type": self.left_type,
                "min": self.left_min,
                "max": self.left_max,
                "scale": self.left_scale,
            },
            "right": {
                "type": self.right_type,
                "min": self.right_min,
                "max": self.right_max,
                "scale": self.right_scale,
            },
        })
    }
}

/// One adaptive-trigger gear set (7 B) — SS3 `TriggerMotorSet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerGear {
    pub gear_type: u8,
    pub min: u8,
    pub max: u8,
    pub filter: u8,
    pub vibr_limit: u8,
    pub scale: u8,
    pub time_limit: u8,
}

impl TriggerGear {
    #[must_use]
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < 7 {
            return None;
        }
        Some(Self {
            gear_type: b[0],
            min: b[1],
            max: b[2],
            filter: b[3],
            vibr_limit: b[4],
            scale: b[5],
            time_limit: b[6],
        })
    }

    #[must_use]
    pub fn to_json(self) -> Value {
        json!({
            "type": self.gear_type,
            "min": self.min,
            "max": self.max,
            "filter": self.filter,
            "vibr_limit": self.vibr_limit,
            "scale": self.scale,
            "time_limit": self.time_limit,
        })
    }
}

/// Trigger motor block (29 B @ 154) — SS3 `listTriggerMotor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerMotorBlock {
    pub main_switch: u8,
    pub left_line: TriggerGear,
    pub left_micr: TriggerGear,
    pub right_line: TriggerGear,
    pub right_micr: TriggerGear,
}

impl TriggerMotorBlock {
    #[must_use]
    pub fn from_blob(blob: &[u8]) -> Option<Self> {
        if blob.len() < TRIGGER_MOTOR_OFFSET + TRIGGER_MOTOR_LEN {
            return None;
        }
        let b = &blob[TRIGGER_MOTOR_OFFSET..TRIGGER_MOTOR_OFFSET + TRIGGER_MOTOR_LEN];
        Some(Self {
            main_switch: b[0],
            left_line: TriggerGear::from_bytes(&b[1..8])?,
            left_micr: TriggerGear::from_bytes(&b[8..15])?,
            right_line: TriggerGear::from_bytes(&b[15..22])?,
            right_micr: TriggerGear::from_bytes(&b[22..29])?,
        })
    }

    #[must_use]
    pub fn main_on(self) -> bool {
        self.main_switch == 0
    }

    #[must_use]
    pub fn to_json(self) -> Value {
        json!({
            "main_switch": self.main_on(),
            "left": {
                "line": self.left_line.to_json(),
                "micr": self.left_micr.to_json(),
            },
            "right": {
                "line": self.right_line.to_json(),
                "micr": self.right_micr.to_json(),
            },
        })
    }
}

#[must_use]
pub fn trigger_motors(blob: &[u8]) -> Option<TriggerMotorBlock> {
    TriggerMotorBlock::from_blob(blob)
}

/// Auto / adaptive trigger side (20 B half of the 40 B block @ 185).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoTriggerSide {
    pub mode: u8,
    pub vib_type: u8,
    pub vib_min_filter: u8,
    pub vib_scale: u8,
    pub vib_params: [u8; 5],
    pub mixed_border: u8,
    pub mixed_params: [u8; 10],
}

impl AutoTriggerSide {
    #[must_use]
    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < 20 {
            return None;
        }
        let mut vib_params = [0u8; 5];
        vib_params.copy_from_slice(&b[4..9]);
        let mut mixed_params = [0u8; 10];
        mixed_params.copy_from_slice(&b[10..20]);
        Some(Self {
            mode: b[0],
            vib_type: b[1],
            vib_min_filter: b[2],
            vib_scale: b[3],
            vib_params,
            mixed_border: b[9],
            mixed_params,
        })
    }

    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "mode": self.mode,
            "vib_type": self.vib_type,
            "vib_min_filter": self.vib_min_filter,
            "vib_scale": self.vib_scale,
            "vib_params": self.vib_params,
            "mixed_border": self.mixed_border,
            "mixed_params": self.mixed_params,
        })
    }
}

#[must_use]
pub fn auto_triggers(blob: &[u8]) -> Option<(AutoTriggerSide, AutoTriggerSide)> {
    if blob.len() < AUTO_TRIGGER_OFFSET + AUTO_TRIGGER_LEN {
        return None;
    }
    let b = &blob[AUTO_TRIGGER_OFFSET..AUTO_TRIGGER_OFFSET + AUTO_TRIGGER_LEN];
    Some((
        AutoTriggerSide::from_bytes(&b[..20])?,
        AutoTriggerSide::from_bytes(&b[20..40])?,
    ))
}

#[must_use]
pub fn random_id_from_blob(blob: &[u8]) -> Option<u16> {
    if blob.len() < RANDOM_OFFSET + 2 {
        return None;
    }
    Some(u16::from(blob[RANDOM_OFFSET]) << 8 | u16::from(blob[RANDOM_OFFSET + 1]))
}

/// One onboard macro step (SS3 `MacroActionBeanGP`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacroStep {
    pub trigger_time_ms: u32,
    pub btn: u8,
    pub state: u8,
}

/// One onboard macro bound to a pad button (SS3 `OneMacroBeanGP`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardMacro {
    pub btn: u8,
    pub trigger_type: u8,
    pub steps: Vec<MacroStep>,
}

impl OnboardMacro {
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "btn": self.btn,
            "btn_name": KEY_NAMES.get(usize::from(self.btn)).copied().unwrap_or("?"),
            "trigger_type": self.trigger_type,
            "steps": self.steps.iter().map(|s| json!({
                "time_ms": s.trigger_time_ms,
                "btn": s.btn,
                "btn_name": KEY_NAMES.get(usize::from(s.btn)).copied().unwrap_or("?"),
                "state": s.state,
            })).collect::<Vec<_>>(),
        })
    }
}

/// Decode onboard macros from blob `[230, 770)` — SS3 `GetMacroByListByte`.
#[must_use]
pub fn onboard_macros(blob: &[u8]) -> Vec<OnboardMacro> {
    if blob.len() < MACRO_END {
        return Vec::new();
    }
    let data = &blob[MACRO_OFFSET..MACRO_END];
    if data.len() <= 3 {
        return Vec::new();
    }
    let nums = usize::from(data[0]);
    if !(1..=5).contains(&nums) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..nums {
        let off_i = data.get(i + 1).copied().unwrap_or(0);
        let front = 6usize;
        let start = front + usize::from(off_i) * 4;
        let end = if i + 1 == nums {
            data.len()
        } else {
            let next = data.get(i + 2).copied().unwrap_or(0);
            front + usize::from(next) * 4
        };
        if start >= data.len() || start >= end {
            continue;
        }
        let slice = &data[start..end.min(data.len())];
        if let Some(m) = decode_one_macro(slice) {
            if !m.steps.is_empty() {
                out.push(m);
            }
        }
    }
    out
}

fn decode_one_macro(data: &[u8]) -> Option<OnboardMacro> {
    if data.len() < 4 {
        return None;
    }
    let mut step_count = usize::from(data[1]);
    if data.len() < step_count * 4 {
        step_count = data.len().saturating_sub(4) / 4;
    }
    let mut steps = Vec::with_capacity(step_count);
    for i in 0..step_count {
        let base = 4 + 4 * i;
        if base + 3 >= data.len() {
            break;
        }
        let ticks = u16::from_le_bytes([data[base], data[base + 1]]);
        steps.push(MacroStep {
            trigger_time_ms: u32::from(ticks) * 8,
            btn: data[base + 2],
            state: data[base + 3],
        });
    }
    Some(OnboardMacro {
        btn: data[0],
        trigger_type: data[3],
        steps,
    })
}

/// Encode onboard macros into the 540-byte `[230, 770)` region — SS3 `getMacroByteArray`.
#[must_use]
pub fn encode_macros(macros: &[OnboardMacro]) -> Vec<u8> {
    let macros: Vec<&OnboardMacro> = macros.iter().take(5).filter(|m| !m.steps.is_empty()).collect();
    let mut out = vec![0u8; 6];
    out[0] = macros.len() as u8;
    // Offsets: first stays 0 at out[1]; subsequent at out[j+2] = cumulative (steps+1).
    let mut units: u8 = 0;
    for (j, m) in macros.iter().enumerate() {
        if j + 1 < macros.len() {
            units = units.saturating_add((m.steps.len() as u8).saturating_add(1));
            out[j + 2] = units;
        }
    }
    for m in &macros {
        let count = m.steps.len().min(u16::MAX as usize) as u16;
        let [count_l, count_h] = count.to_le_bytes();
        out.push(m.btn);
        out.push(count_l);
        out.push(count_h);
        out.push(m.trigger_type);
        for s in &m.steps {
            let ticks = (s.trigger_time_ms / 8).min(u32::from(u16::MAX)) as u16;
            let [lo, hi] = ticks.to_le_bytes();
            out.push(lo);
            out.push(hi);
            out.push(s.btn);
            out.push(s.state);
        }
    }
    out
}

/// Write encoded macros into blob `[230, 770)`, zero-filling the rest of the region.
pub fn patch_macros(blob: &mut [u8], macros: &[OnboardMacro]) {
    if blob.len() < MACRO_END {
        return;
    }
    let enc = encode_macros(macros);
    let region = &mut blob[MACRO_OFFSET..MACRO_END];
    region.fill(0);
    let n = enc.len().min(region.len());
    region[..n].copy_from_slice(&enc[..n]);
}

/// Parse macros from IPC JSON (`[{btn, trigger_type, steps:[{time_ms,btn,state}]}]`).
#[must_use]
pub fn macros_from_json(v: &Value) -> Vec<OnboardMacro> {
    let Some(arr) = v.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for m in arr {
        let btn = m.get("btn").and_then(Value::as_u64).unwrap_or(0) as u8;
        let trigger_type = m.get("trigger_type").and_then(Value::as_u64).unwrap_or(0) as u8;
        let steps = m
            .get("steps")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|s| MacroStep {
                        trigger_time_ms: s
                            .get("time_ms")
                            .or_else(|| s.get("trigger_time_ms"))
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as u32,
                        btn: s.get("btn").and_then(Value::as_u64).unwrap_or(0) as u8,
                        state: s.get("state").and_then(Value::as_u64).unwrap_or(1) as u8,
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !steps.is_empty() {
            out.push(OnboardMacro {
                btn,
                trigger_type,
                steps,
            });
        }
    }
    out
}

#[must_use]
pub fn version(blob: &[u8]) -> Option<(u8, u8)> {
    if blob.len() < 2 {
        return None;
    }
    Some((blob[0], blob[1]))
}

#[must_use]
pub fn stick_curves(blob: &[u8]) -> Option<(StickCurve, StickCurve)> {
    if blob.len() < STICK_OFFSET + STICK_LEN {
        return None;
    }
    let l = StickCurve::from_bytes(&blob[STICK_OFFSET..STICK_OFFSET + 7])?;
    let r = StickCurve::from_bytes(&blob[STICK_OFFSET + 7..STICK_OFFSET + 14])?;
    Some((l, r))
}

#[must_use]
pub fn trigger_curves(blob: &[u8]) -> Option<(StickCurve, StickCurve)> {
    if blob.len() < TRIG_OFFSET + 14 {
        return None;
    }
    let l = StickCurve::from_bytes(&blob[TRIG_OFFSET..TRIG_OFFSET + 7])?;
    let r = StickCurve::from_bytes(&blob[TRIG_OFFSET + 7..TRIG_OFFSET + 14])?;
    Some((l, r))
}

#[must_use]
pub fn motion(blob: &[u8]) -> Option<MotionBlock> {
    if blob.len() < MOTION_OFFSET + MOTION_LEN {
        return None;
    }
    MotionBlock::from_bytes(&blob[MOTION_OFFSET..MOTION_OFFSET + MOTION_LEN])
}

#[must_use]
pub fn motors(blob: &[u8]) -> Option<MotorBlock> {
    if blob.len() < MOTOR_OFFSET + MOTOR_LEN {
        return None;
    }
    MotorBlock::from_bytes(&blob[MOTOR_OFFSET..MOTOR_OFFSET + MOTOR_LEN])
}

#[must_use]
pub fn keys(blob: &[u8]) -> Vec<KeyMap> {
    let mut out = Vec::new();
    if blob.len() < KEYS_OFFSET + KEYS_LEN {
        return out;
    }
    for i in 0..32u8 {
        let base = KEYS_OFFSET + usize::from(i) * 3;
        out.push(KeyMap {
            key_id: i,
            map_id: blob[base],
            turbo_type: blob[base + 1],
            turbo: blob[base + 2],
        });
    }
    out
}

/// Full IPC `config` object (Python-compatible shape).
#[must_use]
pub fn to_ipc_json(blob: &[u8]) -> Value {
    let (ver_a, ver_b) = version(blob).unwrap_or((0, 0));
    let pkg = blob.get(2).map_or(0, |p| p.saturating_sub(1));
    let (ls, rs) = stick_curves(blob).unwrap_or((
        StickCurve {
            curve_type: 0,
            deadzone: 0,
            p0x: 0,
            p0y: 0,
            p1x: 0,
            p1y: 0,
            end: 100,
        },
        StickCurve {
            curve_type: 0,
            deadzone: 0,
            p0x: 0,
            p0y: 0,
            p1x: 0,
            p1y: 0,
            end: 100,
        },
    ));
    let (lt, rt) = trigger_curves(blob).unwrap_or((ls, rs));
    let keys_json: Vec<Value> = keys(blob)
        .into_iter()
        .filter(|k| k.name() != "?")
        .map(|k| {
            json!({
                "id": k.key_id,
                "name": k.name(),
                "ss4_name": k.name(),
                "map_id": k.map_id,
                "map_name": KEY_NAMES.get(usize::from(k.map_id)).copied().unwrap_or("?"),
                "turbo": k.turbo,
                "turbo_type": k.turbo_type,
                "remapped": k.remapped(),
            })
        })
        .collect();
    json!({
        "version": format!("{ver_a}.{ver_b}"),
        "package_length": pkg,
        "profile_slot": 0,
        "random_id": random_id_from_blob(blob),
        "blob_len": blob.len(),
        "keys": keys_json,
        "left_stick": ls.to_json(),
        "right_stick": rs.to_json(),
        "left_trigger": lt.to_json(),
        "right_trigger": rt.to_json(),
        "motion": motion(blob).map_or(json!(null), MotionBlock::to_json),
        "motor": motors(blob).map_or(json!(null), MotorBlock::to_json),
        "trigger_motor": trigger_motors(blob).map_or(json!(null), TriggerMotorBlock::to_json),
        "auto_trigger": auto_triggers(blob).map_or(json!(null), |(l, r)| json!({
            "left": l.to_json(),
            "right": r.to_json(),
        })),
        "macros": onboard_macros(blob).iter().map(OnboardMacro::to_json).collect::<Vec<_>>(),
    })
}

fn patch_curve(blob: &mut [u8], off: usize, patch: &Value) {
    if blob.len() < off + 7 {
        return;
    }
    for (field, idx) in [
        ("type", 0),
        ("zero", 1),
        ("p0x", 2),
        ("p0y", 3),
        ("p1x", 4),
        ("p1y", 5),
        ("end", 6),
    ] {
        if let Some(v) = patch.get(field).and_then(Value::as_u64) {
            blob[off + idx] = v as u8;
        }
    }
}

/// Apply Feel-page style patches (sticks/triggers/motor/motion) in-place.
pub fn patch_feel(blob: &mut [u8], msg: &Value) {
    if let Some(p) = msg.get("left_stick") {
        patch_curve(blob, STICK_OFFSET, p);
    }
    if let Some(p) = msg.get("right_stick") {
        patch_curve(blob, STICK_OFFSET + 7, p);
    }
    if let Some(p) = msg.get("left_trigger") {
        patch_curve(blob, TRIG_OFFSET, p);
    }
    if let Some(p) = msg.get("right_trigger") {
        patch_curve(blob, TRIG_OFFSET + 7, p);
    }
    if blob.len() >= MOTOR_OFFSET + MOTOR_LEN {
        if let Some(ms) = msg.get("main_switch").and_then(Value::as_bool) {
            blob[MOTOR_OFFSET] = u8::from(!ms); // wire: 0=on
        }
        for (side, base) in [("left", MOTOR_OFFSET + 1), ("right", MOTOR_OFFSET + 5)] {
            if let Some(p) = msg.get(side) {
                for (field, idx) in [("type", 0), ("min", 1), ("max", 2), ("scale", 3)] {
                    if let Some(v) = p.get(field).and_then(Value::as_u64) {
                        blob[base + idx] = v as u8;
                    }
                }
            }
        }
    }
    if let Some(p) = msg.get("motion") {
        if blob.len() >= MOTION_OFFSET + MOTION_LEN {
            for (field, idx) in [
                ("map_type", 0),
                ("open_key_id", 1),
                ("open_map_method", 2),
                ("zero", 3),
                ("sens_x", 4),
                ("sens_y", 5),
                ("mode", 6),
                ("open_key_ext_id", 7),
            ] {
                if let Some(v) = p.get(field).and_then(Value::as_u64) {
                    blob[MOTION_OFFSET + idx] = v as u8;
                }
            }
        }
    }
    if blob.len() >= TRIGGER_MOTOR_OFFSET + TRIGGER_MOTOR_LEN {
        if let Some(tm) = msg.get("trigger_motor") {
            if let Some(ms) = tm.get("main_switch").and_then(Value::as_bool) {
                blob[TRIGGER_MOTOR_OFFSET] = u8::from(!ms);
            }
            // Line-gear shortcuts (SS Trigger Amplitude / Intensity). Paths:
            // trigger_motor.left|right.scale|min|max or …/line/….
            for (side, scale_off, min_off, max_off) in [
                ("left", 6usize, 2usize, 3usize),
                ("right", 20usize, 16usize, 17usize),
            ] {
                if let Some(scale) = tm
                    .pointer(&format!("/{side}/scale"))
                    .or_else(|| tm.pointer(&format!("/{side}/line/scale")))
                    .and_then(Value::as_u64)
                {
                    blob[TRIGGER_MOTOR_OFFSET + scale_off] = scale as u8;
                }
                if let Some(min) = tm
                    .pointer(&format!("/{side}/min"))
                    .or_else(|| tm.pointer(&format!("/{side}/line/min")))
                    .and_then(Value::as_u64)
                {
                    blob[TRIGGER_MOTOR_OFFSET + min_off] = min as u8;
                }
                if let Some(max) = tm
                    .pointer(&format!("/{side}/max"))
                    .or_else(|| tm.pointer(&format!("/{side}/line/max")))
                    .and_then(Value::as_u64)
                {
                    blob[TRIGGER_MOTOR_OFFSET + max_off] = max as u8;
                }
            }
        }
        if let Some(at) = msg.get("auto_trigger") {
            if let Some(mode) = at.pointer("/left/mode").and_then(Value::as_u64) {
                blob[AUTO_TRIGGER_OFFSET] = mode as u8;
            }
            if let Some(mode) = at.pointer("/right/mode").and_then(Value::as_u64) {
                blob[AUTO_TRIGGER_OFFSET + 20] = mode as u8;
            }
        }
    }
}

/// Patch key remaps: `keys: [{id, map_id?, turbo?, turbo_type?}, …]`.
pub fn patch_keys(blob: &mut [u8], keys_arr: &[Value]) {
    for item in keys_arr {
        let Some(id) = item.get("id").and_then(Value::as_u64) else {
            continue;
        };
        if id >= 32 {
            continue;
        }
        let base = KEYS_OFFSET + (id as usize) * 3;
        if blob.len() < base + 3 {
            continue;
        }
        if let Some(v) = item.get("map_id").and_then(Value::as_u64) {
            blob[base] = v as u8;
        }
        if let Some(v) = item.get("turbo_type").and_then(Value::as_u64) {
            blob[base + 1] = v as u8;
        }
        if let Some(v) = item.get("turbo").and_then(Value::as_u64) {
            blob[base + 2] = v as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_slot0_fixture() -> Vec<u8> {
        [
            "tests/fixtures/pad-config-slot0.bin",
            "crates/flydigi-core/tests/fixtures/pad-config-slot0.bin",
            "../../vendor/pad-config-slot0.bin",
            "vendor/pad-config-slot0.bin",
        ]
        .into_iter()
        .find_map(|p| std::fs::read(p).ok())
        .expect("pad-config-slot0.bin fixture from live probe")
    }

    #[test]
    fn random_from_slot0_fixture() {
        let blob = load_slot0_fixture();
        assert_eq!(blob.len(), BLOB_LEN_V13);
        assert_eq!(version(&blob), Some((1, 3)));
        assert_eq!(random_id_from_blob(&blob), Some(0x0C97));
    }

    #[test]
    fn stick_curves_from_fixture() {
        let blob = load_slot0_fixture();
        let (l, r) = stick_curves(&blob).expect("sticks");
        assert_eq!(l.curve_type, 0);
        assert_eq!(l.deadzone, 0);
        assert_eq!(l.p0x, 0x3F);
        assert_eq!(l.end, 0x7F);
        assert_eq!(r.p1x, 0x00);
        assert_eq!(r.p1y, 0xFF);
    }

    #[test]
    fn motors_from_fixture() {
        let blob = load_slot0_fixture();
        let m = motors(&blob).expect("motors");
        assert_eq!(m.left_max, 0xFF);
        assert_eq!(m.left_scale, 100);
        assert_eq!(m.right_max, 0xFF);
        assert_eq!(m.right_scale, 100);
    }

    #[test]
    fn ipc_json_has_keys() {
        let blob = load_slot0_fixture();
        let j = to_ipc_json(&blob);
        assert!(j["keys"].as_array().unwrap().len() >= 20);
        assert!(j["motion"].is_object());
        assert!(j["motor"]["left"]["scale"].as_u64().unwrap() == 100);
    }

    #[test]
    fn macros_decode_empty_or_valid() {
        let blob = load_slot0_fixture();
        // Fixture may have zero macros (nums out of 1..=5) — must not panic.
        let _ = onboard_macros(&blob);
        let mut synth = vec![0u8; BLOB_LEN_V13];
        synth[0] = 1;
        synth[1] = 3;
        // nums=1, offset0=0 → macro at front=6
        synth[MACRO_OFFSET] = 1;
        synth[MACRO_OFFSET + 1] = 0;
        // one macro: btn=4 (A), count_l=1, count_h=0, trigger=0, step time=1, btn=5, state=1
        let m = MACRO_OFFSET + 6;
        synth[m] = 4;
        synth[m + 1] = 1;
        synth[m + 2] = 0;
        synth[m + 3] = 0;
        synth[m + 4] = 1;
        synth[m + 5] = 0;
        synth[m + 6] = 5;
        synth[m + 7] = 1;
        let macros = onboard_macros(&synth);
        assert_eq!(macros.len(), 1);
        assert_eq!(macros[0].btn, 4);
        assert_eq!(macros[0].steps.len(), 1);
        assert_eq!(macros[0].steps[0].trigger_time_ms, 8);
        assert_eq!(macros[0].steps[0].btn, 5);
    }

    #[test]
    fn macros_encode_roundtrip() {
        let macros = vec![OnboardMacro {
            btn: 18, // M1
            trigger_type: 0,
            steps: vec![
                MacroStep {
                    trigger_time_ms: 0,
                    btn: 4,
                    state: 1,
                },
                MacroStep {
                    trigger_time_ms: 80,
                    btn: 4,
                    state: 0,
                },
            ],
        }];
        let mut blob = vec![0u8; BLOB_LEN_V13];
        blob[0] = 1;
        blob[1] = 3;
        patch_macros(&mut blob, &macros);
        let back = onboard_macros(&blob);
        assert_eq!(back, macros);
        // Two macros: offsets use cumulative (steps+1) units.
        let macros2 = vec![
            macros[0].clone(),
            OnboardMacro {
                btn: 19,
                trigger_type: 0,
                steps: vec![MacroStep {
                    trigger_time_ms: 16,
                    btn: 5,
                    state: 1,
                }],
            },
        ];
        patch_macros(&mut blob, &macros2);
        assert_eq!(onboard_macros(&blob), macros2);
    }

    #[test]
    fn patch_feel_deadzone() {
        let mut blob = load_slot0_fixture();
        patch_feel(&mut blob, &json!({"left_stick": {"zero": 7}}));
        assert_eq!(stick_curves(&blob).unwrap().0.deadzone, 7);
    }

    #[test]
    fn patch_feel_trigger_amplitude() {
        let mut blob = load_slot0_fixture();
        patch_feel(
            &mut blob,
            &json!({
                "trigger_motor": {
                    "main_switch": true,
                    "left": {"min": 12, "max": 32, "scale": 60},
                    "right": {"min": 12, "max": 32, "scale": 60},
                }
            }),
        );
        let tm = trigger_motors(&blob).unwrap();
        assert!(tm.main_on());
        assert_eq!(tm.left_line.min, 12);
        assert_eq!(tm.left_line.max, 32);
        assert_eq!(tm.left_line.scale, 60);
        assert_eq!(tm.right_line.min, 12);
        assert_eq!(tm.right_line.max, 32);
        assert_eq!(tm.right_line.scale, 60);
    }
}
