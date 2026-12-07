//! Local (host) profile files — SS share/cloud excluded; disk only.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use flydigi_core::config::BLOB_LEN_V13;
use serde_json::{json, Value};

fn encode_hex(data: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(data.len() * 2);
    for &b in data {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    if !s.len().is_multiple_of(2) {
        return Err("odd hex length".into());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let hi = (bytes[i] as char)
            .to_digit(16)
            .ok_or_else(|| format!("bad hex at {i}"))?;
        let lo = (bytes[i + 1] as char)
            .to_digit(16)
            .ok_or_else(|| format!("bad hex at {}", i + 1))?;
        out.push(((hi << 4) | lo) as u8);
        i += 2;
    }
    Ok(out)
}

fn profiles_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        return Path::new(&xdg).join("flydigi-spacestation/profiles");
    }
    if let Ok(home) = std::env::var("HOME") {
        return Path::new(&home).join(".local/share/flydigi-spacestation/profiles");
    }
    PathBuf::from("/tmp/flydigi-spacestation/profiles")
}

fn ensure_dir() -> Result<PathBuf, String> {
    let dir = profiles_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("profiles dir: {e}"))?;
    Ok(dir)
}

fn safe_stem(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("host-{t}")
    } else {
        s
    }
}

/// List saved host profiles (newest first).
#[must_use]
pub fn list_profiles() -> Value {
    let dir = match ensure_dir() {
        Ok(d) => d,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    let mut entries: Vec<(String, u64)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for ent in rd.flatten() {
            let path = ent.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("?")
                .to_string();
            let mtime = ent
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            entries.push((name, mtime));
        }
    }
    entries.sort_by_key(|a| std::cmp::Reverse(a.1));
    let names: Vec<String> = entries.into_iter().map(|(n, _)| n).collect();
    json!({"ok": true, "profiles": names, "dir": dir.to_string_lossy()})
}

/// Save an 840 B config blob under `name`.
pub fn save_profile(name: &str, blob: &[u8]) -> Result<Value, String> {
    if blob.len() != BLOB_LEN_V13 {
        return Err(format!("expected {BLOB_LEN_V13} bytes, got {}", blob.len()));
    }
    let dir = ensure_dir()?;
    let stem = safe_stem(name);
    let path = dir.join(format!("{stem}.json"));
    let body = json!({
        "name": stem,
        "blob_len": blob.len(),
        "blob_hex": encode_hex(blob),
        "saved_at": SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    });
    fs::write(&path, serde_json::to_vec_pretty(&body).map_err(|e| e.to_string())?)
        .map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(json!({"ok": true, "name": stem, "path": path.to_string_lossy()}))
}

/// Load blob bytes for a host profile name.
pub fn load_profile_blob(name: &str) -> Result<Vec<u8>, String> {
    let dir = ensure_dir()?;
    let stem = safe_stem(name);
    let path = dir.join(format!("{stem}.json"));
    let raw = fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let v: Value = serde_json::from_str(&raw).map_err(|e| format!("json: {e}"))?;
    let hex = v
        .get("blob_hex")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing blob_hex".to_string())?;
    let blob = decode_hex(hex)?;
    if blob.len() != BLOB_LEN_V13 {
        return Err(format!("blob len {}", blob.len()));
    }
    Ok(blob)
}
