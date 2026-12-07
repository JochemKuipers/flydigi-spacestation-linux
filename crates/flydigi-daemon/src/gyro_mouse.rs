//! Optional gyro → relative mouse via a second uinput device.

use std::io;

use evdev::uinput::VirtualDevice;
use evdev::{
    AttributeSet, BusType, EventType, InputEvent, InputId, RelativeAxisCode,
};

pub struct GyroMouse {
    dev: VirtualDevice,
    sens: f64,
    deadzone: i32,
}

impl GyroMouse {
    pub fn create(vendor: u16, product: u16) -> io::Result<Self> {
        let id = InputId::new(BusType::BUS_USB, vendor, product, 0x0112);
        let mut rel = AttributeSet::<RelativeAxisCode>::new();
        rel.insert(RelativeAxisCode::REL_X);
        rel.insert(RelativeAxisCode::REL_Y);
        let mut keys = AttributeSet::<evdev::KeyCode>::new();
        keys.insert(evdev::KeyCode::BTN_LEFT);
        let dev = VirtualDevice::builder()?
            .name("Flydigi Vader 4 Pro Gyro Mouse")
            .input_id(id)
            .with_relative_axes(&rel)?
            .with_keys(&keys)?
            .build()?;
        Ok(Self {
            dev,
            sens: 0.02,
            // Resting noise is ~0–5; 80 blocked weak tilts. Motion blob `zero` is 0–50.
            deadzone: 40,
        })
    }

    pub fn set_sens(&mut self, sens: f64) {
        self.sens = sens.clamp(0.001, 1.0);
    }

    pub fn set_deadzone(&mut self, deadzone: i32) {
        self.deadzone = deadzone.clamp(0, 2000);
    }

    pub fn publish(&mut self, gyro: (i16, i16, i16)) -> io::Result<()> {
        // yaw → X, pitch → Y (signs match SDL Vader orientation heuristics)
        let gx = i32::from(gyro.2); // yaw-ish
        let gy = i32::from(gyro.0); // pitch-ish
        let dx = if gx.abs() < self.deadzone {
            0
        } else {
            ((f64::from(gx) * self.sens).round() as i32).clamp(-127, 127)
        };
        let dy = if gy.abs() < self.deadzone {
            0
        } else {
            ((f64::from(-gy) * self.sens).round() as i32).clamp(-127, 127)
        };
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        self.dev.emit(&[
            InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, dx),
            InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_Y.0, dy),
        ])
    }
}
