//! HID OTA on USB IF3 (FFEF) — SS3 wire, separate from IF2 daemon session.
//!
//! Framing from SS3 `FmUpgradeSwViewModel.ota_write` + `archive/firmware/f4/README.md`.
//! Not the old SoftUpgrade / Python driver path.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use flydigi_core::ota::{
    finish_body, is_fail_status, is_success_status, make_cell, pack_out, prepare_image, start_body,
    CELL, OUT_LEN, REPORT_ID,
};
use tracing::{info, warn};

use crate::enumerate;
use crate::hid::HidDevice;

const ACK_TIMEOUT: Duration = Duration::from_secs(5);
const PREFLIGHT_TIMEOUT: Duration = Duration::from_millis(2500);

/// In-repo same-version image used for gated flash / verify.
pub fn archived_6933_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../archive/firmware/f4/6.9.3.3/F4_Telink87_Gamepad_6933_1025.bin")
}

fn wait_report5(dev: &mut HidDevice, timeout: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut buf = [0u8; OUT_LEN];
    while Instant::now() < deadline {
        match dev.read(&mut buf) {
            Ok(0) => std::thread::sleep(Duration::from_millis(5)),
            Ok(n) if n > 0 && buf[0] == REPORT_ID => return Some(buf[..n].to_vec()),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

fn drain(dev: &mut HidDevice, window: Duration) {
    let deadline = Instant::now() + window;
    let mut buf = [0u8; OUT_LEN];
    while Instant::now() < deadline {
        match dev.read(&mut buf) {
            Ok(0) => std::thread::sleep(Duration::from_millis(5)),
            Ok(_) => {}
            Err(_) => break,
        }
    }
}

fn send_finish(dev: &mut HidDevice, last_index: u16) -> Option<Vec<u8>> {
    let _ = dev.write_all(&pack_out(&finish_body(last_index)));
    wait_report5(dev, Duration::from_millis(1500))
}

fn open_ota() -> Result<(HidDevice, PathBuf), String> {
    let iface = enumerate::find_ota_interface()
        .ok_or_else(|| "USB IF3 (FFEF) not found — use wired DInput".to_string())?;
    let path = iface.hidraw.clone();
    let dev = HidDevice::open(&path).map_err(|e| format!("open OTA {}: {e}", path.display()))?;
    Ok((dev, path))
}

/// Preflight/finish can bounce USB; poll until FFEF is openable again.
fn open_ota_retry(timeout: Duration) -> Result<(HidDevice, PathBuf), String> {
    let deadline = Instant::now() + timeout;
    let mut last = "USB IF3 (FFEF) not found — use wired DInput".to_string();
    while Instant::now() < deadline {
        match open_ota() {
            Ok(pair) => return Ok(pair),
            Err(e) => {
                last = e;
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }
    Err(format!("IF3 not ready after bounce: {last}"))
}

/// Start → require report-5 → **finish**. No image bytes.
pub fn preflight() -> Result<String, String> {
    let (mut dev, path) = open_ota_retry(Duration::from_secs(5))?;
    info!(path = %path.display(), "OTA preflight on IF3");
    drain(&mut dev, Duration::from_millis(150));
    dev.write_all(&pack_out(&start_body()))
        .map_err(|e| format!("OTA start write: {e}"))?;
    let ack = wait_report5(&mut dev, PREFLIGHT_TIMEOUT);
    let result = match &ack {
        None => Err("no report-5 ACK to OTA start — aborting before data".into()),
        Some(a) if is_fail_status(a) => Err(format!(
            "OTA fail status on start ({})",
            a.get(6).copied().unwrap_or(0)
        )),
        Some(_) => Ok("preflight OK (start ACK + finish)".to_string()),
    };
    if let Err(e) = &result {
        warn!(error = %e, "OTA preflight failed; sending finish");
    }
    let _ = send_finish(&mut dev, 0);
    // Drop IF3 handle before caller reopens — pad may re-enumerate.
    drop(dev);
    result
}

/// Best-effort leave firmware-update mode (finish frame on IF3).
pub fn abort_session() -> Result<&'static str, String> {
    let (mut dev, _) = open_ota()?;
    drain(&mut dev, Duration::from_millis(100));
    match send_finish(&mut dev, 0) {
        None => Ok("no_reply"),
        Some(a) if is_success_status(&a) || is_fail_status(&a) => Ok("cleared"),
        Some(_) => Ok("replied"),
    }
}

/// Full OTA write. Runs preflight first unless skipped.
pub fn flash_bin(raw: &[u8], skip_preflight: bool) -> Result<String, String> {
    let (image, bin_size, trailer) = prepare_image(raw)?;

    if !skip_preflight {
        preflight()?;
        // Finish often rebinds hidraw; match SS script wait + re-resolve.
        std::thread::sleep(Duration::from_millis(500));
    }

    let (mut dev, path) = open_ota_retry(Duration::from_secs(8))?;
    info!(path = %path.display(), bin_size, "OTA full write");
    drain(&mut dev, Duration::from_millis(150));
    if let Err(e) = dev.write_all(&pack_out(&start_body())) {
        // One more reopen if the node died between open and first OUT.
        warn!(error = %e, "OTA start write failed; reopening IF3");
        drop(dev);
        std::thread::sleep(Duration::from_millis(400));
        let (mut dev2, path2) = open_ota_retry(Duration::from_secs(8))?;
        info!(path = %path2.display(), "OTA full write (retry open)");
        drain(&mut dev2, Duration::from_millis(150));
        dev2
            .write_all(&pack_out(&start_body()))
            .map_err(|err| format!("OTA start: {err}"))?;
        return flash_fd(dev2, &image, bin_size, trailer);
    }

    flash_fd(dev, &image, bin_size, trailer)
}

fn flash_fd(
    mut dev: HidDevice,
    image: &[u8],
    bin_size: u32,
    trailer: u32,
) -> Result<String, String> {

    let mut ota_index: u16 = 0;
    let t0 = Instant::now();
    let mut last_pct = -1i32;

    loop {
        let ack = wait_report5(&mut dev, ACK_TIMEOUT).ok_or_else(|| {
            format!(
                "no ACK after index={ota_index} ({:.1}s)",
                t0.elapsed().as_secs_f32()
            )
        })?;
        if is_fail_status(&ack) {
            let _ = send_finish(&mut dev, ota_index.saturating_sub(1));
            return Err(format!("OTA Fail status={}", ack[6]));
        }
        if is_success_status(&ack) {
            return Ok(format!(
                "OTA success in {:.1}s (trailer {trailer:#x})",
                t0.elapsed().as_secs_f32()
            ));
        }

        let mut sendbuf = [0u8; 60];
        let mut length = 0usize;
        for col in 0..3 {
            let base = usize::from(ota_index) * CELL;
            let mut payload = [0xFFu8; 16];
            if base < image.len() {
                let n = (image.len() - base).min(16);
                payload[..n].copy_from_slice(&image[base..base + n]);
            }
            let cell = make_cell(ota_index, &payload);
            sendbuf[20 * col..20 * col + 20].copy_from_slice(&cell);
            ota_index = ota_index.wrapping_add(1);
            if usize::from(ota_index) * CELL >= bin_size as usize + 16 {
                ota_index = ota_index.wrapping_sub(1);
                break;
            }
            length = 20 * col + 20;
        }

        if length == 0 {
            let last = ota_index.wrapping_sub(1);
            let _ = send_finish(&mut dev, last);
            for _ in 0..40 {
                if let Some(a2) = wait_report5(&mut dev, Duration::from_secs(1)) {
                    if is_success_status(&a2) {
                        return Ok(format!(
                            "OTA success in {:.1}s (trailer {trailer:#x})",
                            t0.elapsed().as_secs_f32()
                        ));
                    }
                    if is_fail_status(&a2) {
                        return Err(format!("OTA Fail on finish status={}", a2[6]));
                    }
                }
            }
            return Ok(format!(
                "OTA finish sent ({:.1}s); no explicit success status — verify pad fw",
                t0.elapsed().as_secs_f32()
            ));
        }

        let mut body = vec![0u8; 3 + length];
        body[0] = 2;
        body[1] = length as u8;
        body[2] = 0;
        body[3..].copy_from_slice(&sendbuf[..length]);
        if let Err(e) = dev.write_all(&pack_out(&body)) {
            let _ = send_finish(&mut dev, ota_index.saturating_sub(1));
            return Err(format!("OTA data write: {e}"));
        }

        let pct = ((u32::from(ota_index) * 16 * 100) / bin_size.max(1)).min(100) as i32;
        if pct != last_pct && (pct % 5 == 0 || pct >= 99) {
            info!(pct, index = ota_index, "OTA progress");
            last_pct = pct;
        }
    }
}

pub fn flash_path(path: &Path, skip_preflight: bool) -> Result<String, String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    flash_bin(&raw, skip_preflight)
}

/// Resolve flash source: explicit path, else archived 6.9.3.3 bin.
pub fn resolve_image_path(path: Option<&str>) -> Result<PathBuf, String> {
    if let Some(p) = path.filter(|s| !s.is_empty()) {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Ok(pb);
        }
        return Err(format!("image not found: {p}"));
    }
    let archived = archived_6933_bin();
    if archived.is_file() {
        return Ok(archived);
    }
    Err(format!(
        "no image path and archive missing at {}",
        archived.display()
    ))
}

/// Download CDN package to bytes; unzip if ZIP.
pub fn download_image(url: &str) -> Result<Vec<u8>, String> {
    let resp = ureq::get(url)
        .set("User-Agent", "flydigi-spacestation-linux")
        .call()
        .map_err(|e| format!("download: {e}"))?;
    let mut bytes = Vec::new();
    resp.into_reader()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("download body: {e}"))?;
    if bytes.len() >= 2 && bytes[0] == b'P' && bytes[1] == b'K' {
        return extract_bin_from_zip(&bytes);
    }
    flydigi_core::firmware::inspect_image(&bytes)?;
    Ok(bytes)
}

fn extract_bin_from_zip(zip_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive =
        zip::ZipArchive::new(cursor).map_err(|e| format!("zip open: {e}"))?;
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("zip entry: {e}"))?;
        let name = file.name().to_string();
        if !name.to_ascii_lowercase().ends_with(".bin") {
            continue;
        }
        let mut out = Vec::new();
        file.read_to_end(&mut out)
            .map_err(|e| format!("zip read {name}: {e}"))?;
        flydigi_core::firmware::inspect_image(&out)?;
        return Ok(out);
    }
    Err("zip has no .bin entry".into())
}
