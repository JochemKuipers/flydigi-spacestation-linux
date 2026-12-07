//! Space Station device codes and UI capability bits.
//!
//! SS gates chrome with flags like `currentDevice.supportAdaptTrigger` (see
//! `trigger-mode-box` in SS4 renderer). Only enable a feature here when that
//! device is known to expose it — never by shared config-blob layout alone.

/// Map DInput `device_id` byte → SS `deviceCode` when known.
#[must_use]
pub fn code_from_device_id(id: u8) -> Option<&'static str> {
    match id {
        // Vader 4 Pro — `docs/protocol.md` / matrix target `f4`.
        85 => Some("f4"),
        _ => None,
    }
}

/// Adaptive trigger *modes* (General / Racing / Sniper / Recoil / Lock / Vibration).
///
/// SS shows that picker only when `supportAdaptTrigger` is true. Live Vader 4
/// (`f4`) hides it (vibration + stroke/amplitude only). Mode strings are
/// `trigger_mode_K2_*`, so **`k2` is the only allowlisted code until another
/// device is confirmed against SS** (do not assume f5 / “Vader 5”).
#[must_use]
pub fn support_adapt_trigger(device_code: &str) -> bool {
    matches!(device_code, "k2")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f4_has_no_adapt_modes() {
        assert_eq!(code_from_device_id(85), Some("f4"));
        assert!(!support_adapt_trigger("f4"));
        assert!(!support_adapt_trigger("f5"));
        assert!(support_adapt_trigger("k2"));
    }
}
