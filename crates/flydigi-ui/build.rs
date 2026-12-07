//! Resolve Slint style `native` with working Qt detection.
//!
//! Slint’s compiler maps `native` → Qt on Linux when it reads
//! `target/.../build/SLINT_DEFAULT_STYLE.txt` from
//! `i-slint-backend-selector`. That file is often missing when *this* crate’s
//! build script runs in the same `cargo build` (race), so `native` becomes
//! Fluent.
//!
//! We cannot use `qttypes` as a build-dep here: it `links = "qt"`, which
//! already exists via `slint`’s `backend-qt`, so `DEP_QT_FOUND` never reaches
//! us. Probe with pkg-config / qmake instead (same tools qttypes uses).

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=SLINT_STYLE");
    println!("cargo:rerun-if-env-changed=SLINT_NO_QT");
    println!("cargo:rerun-if-env-changed=QMAKE");
    println!("cargo:rerun-if-env-changed=QT_INCLUDE_PATH");
    println!("cargo:rerun-if-env-changed=QT_LIBRARY_PATH");
    println!("cargo:rerun-if-changed=ui/app.slint");

    if let Ok(style) = std::env::var("SLINT_STYLE") {
        if !style.is_empty() {
            compile(&style);
            return;
        }
    }

    let has_qt = std::env::var("SLINT_NO_QT").is_err() && qt_available();
    let target = std::env::var("TARGET").unwrap_or_default();
    let mut style = native_style(has_qt, &target);

    // Prefer selector file when it already exists (selector found Qt too).
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let style_file = out.join("../../SLINT_DEFAULT_STYLE.txt");
    println!("cargo:rerun-if-changed={}", style_file.display());
    if let Ok(s) = std::fs::read_to_string(&style_file) {
        let s = s.trim();
        if !s.is_empty() {
            // If the file still says fluent but we see Qt, trust the probe —
            // that is exactly the race (file from an older fluent-only build).
            if !(s == "fluent" && has_qt && (target.contains("linux") || target.contains("bsd"))) {
                style = s.to_string();
            }
        }
    }

    println!("cargo:warning=Slint widgets style={style} (qt_available={has_qt})");
    compile(&style);
}

fn compile(style: &str) {
    let config = slint_build::CompilerConfiguration::new().with_style(style.into());
    slint_build::compile_with_config("ui/app.slint", config).expect("slint compile");
}

/// Mirror `i_slint_common::get_native_style` (Slint 1.19).
fn native_style(has_qt: bool, target: &str) -> String {
    let s = if target.contains("android") {
        "material"
    } else if target.contains("windows") {
        "fluent"
    } else if target.contains("apple") {
        "cupertino"
    } else if target.contains("wasm") {
        "fluent"
    } else if target.contains("linux") || target.contains("bsd") {
        if has_qt {
            "qt"
        } else {
            "fluent"
        }
    } else if has_qt {
        "qt"
    } else {
        "fluent"
    };
    s.into()
}

fn qt_available() -> bool {
    if std::env::var_os("QT_INCLUDE_PATH").is_some() {
        return true;
    }
    if let Ok(qmake) = std::env::var("QMAKE") {
        if Command::new(&qmake).arg("-query").arg("QT_VERSION").output().is_ok_and(|o| o.status.success())
        {
            return true;
        }
    }
    for bin in ["qmake6", "qmake-qt5", "qmake"] {
        if Command::new(bin)
            .arg("-query")
            .arg("QT_VERSION")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return true;
        }
    }
    for pc in ["Qt6Core", "Qt5Core"] {
        if Command::new("pkg-config")
            .args(["--exists", pc])
            .status()
            .is_ok_and(|s| s.success())
        {
            return true;
        }
    }
    false
}
