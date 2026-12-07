//! Firmware catalog + image verification (no flash).
//!
//! Catalog: SS3 `GET https://api.flydigi.com/android/v3/Firmwares/pcNew?type=f4`
//! Image layout: size `@24` LE u32, trailer CRC `@size-4`. CRC16 matches SS3
//! OTA cell checksum (`docs/firmware.md`).

use std::path::Path;

pub const CATALOG_URL: &str = "https://api.flydigi.com/android/v3/Firmwares/pcNew?type=f4";
pub const DEVICE_CODE: &str = "f4";

/// SS3 OTA CRC16 (init `FFFF`, bit-wise table `{0, 0xA001}`).
#[must_use]
pub fn crc16_ss3(data: &[u8]) -> u16 {
    let table = [0u16, 0xA001];
    let mut crc = 0xFFFFu16;
    for &byte in data {
        let mut b = byte;
        for _ in 0..8 {
            crc = (crc >> 1) ^ table[usize::from((crc as u8 ^ b) & 1)];
            b >>= 1;
        }
    }
    crc
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    pub file_len: usize,
    pub payload_size: u32,
    pub trailer_crc: u32,
}

/// Parse and sanity-check a Vader 4 main-chip `.bin` header/trailer.
pub fn inspect_image(raw: &[u8]) -> Result<ImageInfo, String> {
    if raw.len() < 28 {
        return Err("bin too small".into());
    }
    let size = u32::from_le_bytes(raw[24..28].try_into().unwrap());
    if size < 4 || size as usize > raw.len() {
        return Err(format!("bad size @24: {size} (file {})", raw.len()));
    }
    let trailer = u32::from_le_bytes(
        raw[(size as usize) - 4..size as usize]
            .try_into()
            .unwrap(),
    );
    if trailer == 0 || trailer == 0xFFFF_FFFF {
        return Err(format!("illegal trailer CRC {trailer:#x}"));
    }
    Ok(ImageInfo {
        file_len: raw.len(),
        payload_size: size,
        trailer_crc: trailer,
    })
}

pub fn inspect_image_path(path: &Path) -> Result<ImageInfo, String> {
    let raw = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    inspect_image(&raw)
}

/// Catalog entry (subset of SS3 `pcNew` payload).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogEntry {
    pub version: String,
    pub url: Option<String>,
    pub name: Option<String>,
}

/// Parse `a.b.c.d` (or shorter) into up to four numeric components.
#[must_use]
pub fn parse_version_parts(v: &str) -> [u32; 4] {
    let mut out = [0u32; 4];
    for (i, part) in v.split('.').take(4).enumerate() {
        out[i] = part
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .unwrap_or(0);
    }
    out
}

/// True when `catalog` is strictly newer than `pad` (dotted Flydigi versions).
#[must_use]
pub fn version_is_newer(catalog: &str, pad: &str) -> bool {
    parse_version_parts(catalog) > parse_version_parts(pad)
}

/// Parse the JSON body of the f4 firmware catalog endpoint.
pub fn parse_catalog_json(body: &str) -> Result<CatalogEntry, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("catalog json: {e}"))?;
    let data = v.get("data").unwrap_or(&v);
    let obj = if let Some(arr) = data.as_array() {
        arr.first().ok_or_else(|| "empty catalog list".to_string())?
    } else {
        data
    };
    let version = obj
        .get("version")
        .and_then(|x| x.as_str())
        .ok_or_else(|| format!("no version in catalog: {body}"))?
        .to_string();
    Ok(CatalogEntry {
        version,
        url: obj
            .get("url")
            .and_then(|x| x.as_str())
            .map(str::to_string),
        name: obj
            .get("name")
            .or_else(|| obj.get("fileName"))
            .and_then(|x| x.as_str())
            .map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_known_emptyish() {
        // Smoke: deterministic on a short buffer.
        assert_eq!(crc16_ss3(&[0x00, 0x01, 0x02]), crc16_ss3(&[0x00, 0x01, 0x02]));
        assert_ne!(crc16_ss3(&[1]), crc16_ss3(&[2]));
    }

    #[test]
    fn inspect_rejects_tiny() {
        assert!(inspect_image(&[0u8; 10]).is_err());
    }

    #[test]
    fn parse_catalog_object() {
        let body = r#"{"data":{"version":"6.9.3.3","url":"https://example/x.bin","name":"x.bin"}}"#;
        let e = parse_catalog_json(body).unwrap();
        assert_eq!(e.version, "6.9.3.3");
        assert!(e.url.unwrap().contains("example"));
    }

    #[test]
    fn parse_catalog_list() {
        let body = r#"{"data":[{"version":"1.2.3"}]}"#;
        assert_eq!(parse_catalog_json(body).unwrap().version, "1.2.3");
    }

    #[test]
    fn version_compare_dotted() {
        assert!(!version_is_newer("6.9.3.3", "6.9.3.3"));
        assert!(version_is_newer("6.9.3.4", "6.9.3.3"));
        assert!(version_is_newer("7.0.0.0", "6.9.3.3"));
        assert!(!version_is_newer("6.9.2.9", "6.9.3.3"));
    }
}
