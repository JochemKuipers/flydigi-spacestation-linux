//! Pure codecs for Flydigi Vader DInput (`05`) and XInput (`A5`) framing.
//!
//! No hidraw / networking — fixtures and unit tests drive every parser.

pub mod config;
pub mod device;
pub mod dinput;
pub mod firmware;
pub mod func_config;
pub mod ota;
pub mod flash;
pub mod led;
pub mod mode;
pub mod parcels;
pub mod report;
pub mod xinput;
