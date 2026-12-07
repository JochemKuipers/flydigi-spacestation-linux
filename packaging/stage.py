#!/usr/bin/env python3
"""Stage FHS trees for flydigi-vader4d and flydigi-spacestation (Rust binaries)."""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build"
RELEASE = ROOT / "target" / "release"


def _cargo_build(*, force: bool) -> None:
    daemon = RELEASE / "flydigi-vader4d"
    ui = RELEASE / "flydigi-spacestation"
    if not force and daemon.is_file() and ui.is_file():
        print(f"using existing release binaries in {RELEASE}")
        return
    print("cargo build --release -p flydigi-daemon -p flydigi-ui --locked")
    subprocess.check_call(
        [
            "cargo",
            "build",
            "--release",
            "-p",
            "flydigi-daemon",
            "-p",
            "flydigi-ui",
            "--locked",
        ],
        cwd=ROOT,
    )


def _install_bin(src: Path, dest: Path) -> None:
    if not src.is_file():
        raise SystemExit(f"missing binary: {src} (run cargo build --release first)")
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dest)
    dest.chmod(0o755)


def stage_driver(dest: Path, *, force_build: bool = False) -> None:
    _cargo_build(force=force_build)
    if dest.exists():
        shutil.rmtree(dest)

    _install_bin(RELEASE / "flydigi-vader4d", dest / "usr/bin/flydigi-vader4d")

    unit = dest / "usr/lib/systemd/user/flydigi-vader4d.service"
    unit.parent.mkdir(parents=True)
    shutil.copy2(ROOT / "packaging/systemd/flydigi-vader4d.service", unit)

    rules_dir = dest / "usr/lib/udev/rules.d"
    rules_dir.mkdir(parents=True)
    for name in (
        "69-flydigi-vader4-hide-raw.rules",
        "99-flydigi-vader4.rules",
    ):
        shutil.copy2(ROOT / "udev" / name, rules_dir / name)

    doc = dest / "usr/share/doc/flydigi-vader4d"
    doc.mkdir(parents=True)
    shutil.copy2(ROOT / "README.md", doc / "README.md")
    print(f"staged driver → {dest}")


def stage_companion(dest: Path, *, force_build: bool = False) -> None:
    _cargo_build(force=force_build)
    if dest.exists():
        shutil.rmtree(dest)

    _install_bin(
        RELEASE / "flydigi-spacestation", dest / "usr/bin/flydigi-spacestation"
    )
    # Transitional name used by older packages / muscle memory.
    compat = dest / "usr/bin/vader-companion"
    compat.parent.mkdir(parents=True, exist_ok=True)
    if compat.exists() or compat.is_symlink():
        compat.unlink()
    compat.symlink_to("flydigi-spacestation")

    apps = dest / "usr/share/applications"
    apps.mkdir(parents=True)
    shutil.copy2(
        ROOT / "packaging/desktop/flydigi-spacestation.desktop",
        apps / "flydigi-spacestation.desktop",
    )

    icon_src = ROOT / "crates/flydigi-ui/assets/vader4pro_app_icon.svg"
    icon = dest / "usr/share/icons/hicolor/scalable/apps/flydigi-spacestation.svg"
    icon.parent.mkdir(parents=True)
    shutil.copy2(icon_src, icon)

    fw_src = ROOT / "archive/firmware/f4/6.9.3.3/F4_Telink87_Gamepad_6933_1025.bin"
    fw_dst = dest / "usr/share/flydigi-spacestation/firmware"
    fw_dst.mkdir(parents=True)
    if fw_src.is_file():
        shutil.copy2(fw_src, fw_dst / fw_src.name)

    doc = dest / "usr/share/doc/flydigi-spacestation"
    doc.mkdir(parents=True)
    shutil.copy2(ROOT / "README.md", doc / "README.md")
    print(f"staged companion → {dest}")


def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("what", choices=("driver", "companion", "all"))
    p.add_argument("--out", type=Path, default=None)
    p.add_argument(
        "--force-build",
        action="store_true",
        help="Always cargo build --release before staging.",
    )
    # Kept so older callers do not explode; ignored (Rust packages are arch-native).
    p.add_argument("--layout", choices=("site-packages", "dist-packages"), default=None)
    p.add_argument("--bundle-flydigi", action="store_true", help=argparse.SUPPRESS)
    args = p.parse_args()
    if args.layout is not None:
        print("note: --layout is ignored (Rust packaging has no Python site tree)", file=sys.stderr)
    # Build once up front when staging both packages.
    if args.what == "all":
        _cargo_build(force=args.force_build)
        force = False
    else:
        force = args.force_build
    if args.what in ("driver", "all"):
        stage_driver(args.out or BUILD / "stage-driver", force_build=force)
    if args.what in ("companion", "all"):
        out = BUILD / "stage-companion" if args.what == "all" else args.out
        stage_companion(out or BUILD / "stage-companion", force_build=force)
    return 0


if __name__ == "__main__":
    os.chdir(ROOT)
    raise SystemExit(main())
