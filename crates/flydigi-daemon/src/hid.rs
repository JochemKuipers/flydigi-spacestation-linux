//! Raw hidraw open/read/write for IF2.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use nix::fcntl::{Flock, FlockArg};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HidError {
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("hidraw busy (another daemon has it open)")]
    Busy,
}

pub struct HidDevice {
    /// Held locked for the lifetime of the device (unlocks on drop).
    file: Flock<File>,
}

impl HidDevice {
    pub fn open(path: &Path) -> Result<Self, HidError> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)?;
        // Exclusive flock so Python + Rust can't both drive IF2 (rumble dies).
        let file = match Flock::lock(file, FlockArg::LockExclusiveNonblock) {
            Ok(locked) => locked,
            Err((_, nix::errno::Errno::EWOULDBLOCK)) => return Err(HidError::Busy),
            Err((_, e)) => {
                return Err(HidError::Io(io::Error::from_raw_os_error(e as i32)));
            }
        };
        Ok(Self { file })
    }

    pub fn write_all(&mut self, buf: &[u8]) -> Result<(), HidError> {
        // Retry WouldBlock — O_NONBLOCK hidraw can briefly stall under load.
        let mut off = 0usize;
        while off < buf.len() {
            match self.file.write(&buf[off..]) {
                Ok(0) => {
                    return Err(HidError::Io(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "hidraw write returned 0",
                    )));
                }
                Ok(n) => off += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Err(e) => return Err(HidError::Io(e)),
            }
        }
        Ok(())
    }

    /// Blocking-ish read with a short poll via nonblocking retries.
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize, HidError> {
        match self.file.read(buf) {
            Ok(n) => Ok(n),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(0),
            Err(e) => Err(e.into()),
        }
    }
}
