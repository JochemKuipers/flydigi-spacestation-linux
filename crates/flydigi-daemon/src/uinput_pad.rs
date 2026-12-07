//! Republish V1 reports as a Linux gamepad (+ motion) via uinput.
//!
//! Note: `evdev` 0.13 `with_phys` uses a broken `UI_SET_PHYS` ioctl size
//! (`sizeof(c_char)` instead of `sizeof(*const c_char)`), so we omit phys
//! until that is fixed upstream. Pad + FF still work without it.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::os::fd::{AsRawFd, RawFd};

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventSummary, EventType, FFEffectCode,
    FFEffectKind, InputEvent, InputId, KeyCode, PropType, UInputCode, UinputAbsSetup,
};
use flydigi_core::report::V1Report;
use nix::fcntl::{fcntl, FcntlArg, OFlag};
use tracing::{debug, warn};

fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = fcntl(fd, FcntlArg::F_GETFL).map_err(io::Error::from)?;
    let mut oflags = OFlag::from_bits_truncate(flags);
    oflags.insert(OFlag::O_NONBLOCK);
    fcntl(fd, FcntlArg::F_SETFL(oflags)).map_err(io::Error::from)?;
    Ok(())
}

const FF_MAX: u32 = 8;
const ACCEL_RES: i32 = 256;
const GYRO_RES: i32 = 1024;
const GYRO_DPS: [f64; 3] = [-72000.0, -72000.0, -1200.0];
const GYRO_ABS_MAX: i32 = 72000 * GYRO_RES;

fn stick_abs() -> AbsInfo {
    AbsInfo::new(0, -32767, 32767, 16, 128, 0)
}

fn trigger_abs() -> AbsInfo {
    AbsInfo::new(0, 0, 255, 0, 0, 0)
}

fn hat_abs() -> AbsInfo {
    AbsInfo::new(0, -1, 1, 0, 0, 0)
}

fn accel_abs() -> AbsInfo {
    AbsInfo::new(0, -32768, 32767, 16, 0, ACCEL_RES)
}

fn gyro_abs() -> AbsInfo {
    AbsInfo::new(0, -GYRO_ABS_MAX, GYRO_ABS_MAX, 16, 0, GYRO_RES)
}

fn btn_map() -> Vec<(&'static str, KeyCode)> {
    vec![
        ("a", KeyCode::BTN_SOUTH),
        ("b", KeyCode::BTN_EAST),
        ("x", KeyCode::BTN_NORTH),
        ("y", KeyCode::BTN_WEST),
        ("lb", KeyCode::BTN_TL),
        ("rb", KeyCode::BTN_TR),
        ("select", KeyCode::BTN_SELECT),
        ("start", KeyCode::BTN_START),
        ("guide", KeyCode::BTN_MODE),
        ("ls", KeyCode::BTN_THUMBL),
        ("rs", KeyCode::BTN_THUMBR),
        ("c", KeyCode::BTN_C),
        ("z", KeyCode::BTN_Z),
        ("m1", KeyCode::BTN_TRIGGER_HAPPY1),
        ("m2", KeyCode::BTN_TRIGGER_HAPPY2),
        ("m3", KeyCode::BTN_TRIGGER_HAPPY3),
        ("m4", KeyCode::BTN_TRIGGER_HAPPY4),
        ("fn", KeyCode::BTN_TRIGGER_HAPPY5),
    ]
}

fn motion_axes(accel: (i16, i16, i16), gyro: (i16, i16, i16)) -> ((i32, i32, i32), (i32, i32, i32)) {
    let ax = -i32::from(accel.0);
    let ay = i32::from(accel.1);
    let az = i32::from(accel.2);
    let scale = |raw: i16, dps: f64| -> i32 {
        ((f64::from(raw) * dps / 32767.0) * f64::from(GYRO_RES)).round() as i32
    };
    let gx = scale(gyro.0, GYRO_DPS[0]);
    let gy = scale(gyro.1, GYRO_DPS[1]);
    let gz = scale(gyro.2, GYRO_DPS[2]);
    ((ax, ay, az), (gx, gy, gz))
}

pub struct PadUInput {
    pad: VirtualDevice,
    motion: VirtualDevice,
    last: BTreeMap<&'static str, i32>,
    motion_last: BTreeMap<&'static str, i32>,
    ff_effects: BTreeMap<i16, (u8, u8)>,
    ff_playing: BTreeSet<i16>,
}

impl PadUInput {
    pub fn create(vendor: u16, product: u16) -> io::Result<Self> {
        let id = InputId::new(BusType::BUS_USB, vendor, product, 0x0111);

        let mut keys = AttributeSet::<KeyCode>::new();
        for (_, code) in btn_map() {
            keys.insert(code);
        }
        let mut ff = AttributeSet::<FFEffectCode>::new();
        ff.insert(FFEffectCode::FF_RUMBLE);

        let pad = VirtualDevice::builder()?
            .name("Flydigi Vader 4 Pro")
            .input_id(id.clone())
            .with_keys(&keys)?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, stick_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, stick_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RX, stick_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RY, stick_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Z, trigger_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RZ, trigger_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_HAT0X, hat_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_HAT0Y, hat_abs()))?
            .with_ff(&ff)?
            .with_ff_effects_max(FF_MAX)
            .build()?;
        set_nonblocking(pad.as_raw_fd())?;

        let mut props = AttributeSet::<PropType>::new();
        props.insert(PropType::ACCELEROMETER);
        let motion = VirtualDevice::builder()?
            .name("Flydigi Vader 4 Pro Motion")
            .input_id(id)
            .with_properties(&props)?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_X, accel_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Y, accel_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_Z, accel_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RX, gyro_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RY, gyro_abs()))?
            .with_absolute_axis(&UinputAbsSetup::new(AbsoluteAxisCode::ABS_RZ, gyro_abs()))?
            .build()?;

        Ok(Self {
            pad,
            motion,
            last: BTreeMap::new(),
            motion_last: BTreeMap::new(),
            ff_effects: BTreeMap::new(),
            ff_playing: BTreeSet::new(),
        })
    }

    pub fn publish(&mut self, report: &V1Report) -> io::Result<()> {
        self.publish_with_suppress(report, &std::collections::HashSet::new())
    }

    pub fn publish_with_suppress(
        &mut self,
        report: &V1Report,
        suppress: &std::collections::HashSet<&str>,
    ) -> io::Result<()> {
        let mut events = Vec::new();
        for (name, code) in btn_map() {
            let val = if suppress.contains(name) {
                0
            } else {
                i32::from(report.buttons.get(name).copied().unwrap_or(false))
            };
            let key = name;
            if self.last.get(key).copied() != Some(val) {
                events.push(InputEvent::new(EventType::KEY.0, code.code(), val));
                self.last.insert(key, val);
            }
        }
        let mut hat_x = i32::from(report.hat_x);
        let mut hat_y = i32::from(report.hat_y);
        if suppress.contains("hat_left") && hat_x < 0 {
            hat_x = 0;
        }
        if suppress.contains("hat_right") && hat_x > 0 {
            hat_x = 0;
        }
        if suppress.contains("hat_up") && hat_y < 0 {
            hat_y = 0;
        }
        if suppress.contains("hat_down") && hat_y > 0 {
            hat_y = 0;
        }
        let lt = if suppress.contains("lt") {
            0
        } else {
            i32::from(report.lt)
        };
        let rt = if suppress.contains("rt") {
            0
        } else {
            i32::from(report.rt)
        };
        for (axis, value, key) in [
            (AbsoluteAxisCode::ABS_X, i32::from(report.lx), "lx"),
            (AbsoluteAxisCode::ABS_Y, i32::from(report.ly), "ly"),
            (AbsoluteAxisCode::ABS_RX, i32::from(report.rx), "rx"),
            (AbsoluteAxisCode::ABS_RY, i32::from(report.ry), "ry"),
            (AbsoluteAxisCode::ABS_Z, lt, "lt"),
            (AbsoluteAxisCode::ABS_RZ, rt, "rt"),
            (AbsoluteAxisCode::ABS_HAT0X, hat_x, "hx"),
            (AbsoluteAxisCode::ABS_HAT0Y, hat_y, "hy"),
        ] {
            if self.last.get(key).copied() != Some(value) {
                events.push(InputEvent::new(EventType::ABSOLUTE.0, axis.0, value));
                self.last.insert(key, value);
            }
        }
        if !events.is_empty() {
            self.pad.emit(&events)?;
        }

        let (accel, gyro) = motion_axes(report.accel, report.gyro);
        let mut mevents = Vec::new();
        for (axis, value, key) in [
            (AbsoluteAxisCode::ABS_X, accel.0, "ax"),
            (AbsoluteAxisCode::ABS_Y, accel.1, "ay"),
            (AbsoluteAxisCode::ABS_Z, accel.2, "az"),
            (AbsoluteAxisCode::ABS_RX, gyro.0, "gx"),
            (AbsoluteAxisCode::ABS_RY, gyro.1, "gy"),
            (AbsoluteAxisCode::ABS_RZ, gyro.2, "gz"),
        ] {
            if self.motion_last.get(key).copied() != Some(value) {
                mevents.push(InputEvent::new(EventType::ABSOLUTE.0, axis.0, value));
                self.motion_last.insert(key, value);
            }
        }
        if !mevents.is_empty() {
            self.motion.emit(&mevents)?;
        }
        Ok(())
    }

    /// Service FF upload/erase/play. Returns current merged rumble `(lo, hi)` if changed.
    pub fn poll_ff(&mut self) -> Option<(u8, u8)> {
        let events = match self.pad.fetch_events() {
            Ok(it) => it.collect::<Vec<_>>(),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return None,
            Err(e) => {
                warn!(error = %e, "uinput ff fetch failed");
                return None;
            }
        };
        let mut changed = false;
        for ev in events {
            let raw_code = ev.code();
            match ev.destructure() {
                EventSummary::UInput(uinput_ev, code, _) => match code {
                    UInputCode::UI_FF_UPLOAD => match self.pad.process_ff_upload(uinput_ev) {
                        Ok(upload) => {
                            let id = upload.effect_id();
                            let effect = upload.effect();
                            if let FFEffectKind::Rumble {
                                strong_magnitude,
                                weak_magnitude,
                            } = effect.kind
                            {
                                let lo = (strong_magnitude >> 8) as u8;
                                let hi = (weak_magnitude >> 8) as u8;
                                self.ff_effects.insert(id, (lo, hi));
                                debug!(id, lo, hi, "ff upload");
                                if self.ff_playing.contains(&id) {
                                    changed = true;
                                }
                            }
                        }
                        Err(e) => warn!(error = %e, "ff upload failed"),
                    },
                    UInputCode::UI_FF_ERASE => match self.pad.process_ff_erase(uinput_ev) {
                        Ok(erase) => {
                            let id = erase.effect_id() as i16;
                            self.ff_effects.remove(&id);
                            self.ff_playing.remove(&id);
                            changed = true;
                        }
                        Err(e) => warn!(error = %e, "ff erase failed"),
                    },
                    _ => {}
                },
                // EV_FF: kernel puts the effect id in `code`.
                EventSummary::ForceFeedback(_, _, value) => {
                    let id = raw_code as i16;
                    if value != 0 {
                        if self.ff_effects.contains_key(&id) {
                            self.ff_playing.insert(id);
                            changed = true;
                        }
                    } else if self.ff_playing.remove(&id) {
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if changed {
            Some(self.merged_rumble())
        } else {
            None
        }
    }

    #[must_use]
    pub fn merged_rumble(&self) -> (u8, u8) {
        let mut lo = 0u8;
        let mut hi = 0u8;
        for id in &self.ff_playing {
            if let Some((a, b)) = self.ff_effects.get(id) {
                lo = lo.max(*a);
                hi = hi.max(*b);
            }
        }
        (lo, hi)
    }
}
