#!/usr/bin/env python3
"""MCP GUI tools for the libvirt Windows guest ``ss-oracle``.

Uses ``virsh qemu-monitor-command`` (QMP) for input and ``virsh screenshot``
for captures — no extra ``-qmp`` socket required. Guest already has
``usb-tablet`` + SPICE; absolute clicks map to screenshot pixels.

Env overrides:
  QEMU_MCP_URI      libvirt URI (default qemu:///system)
  QEMU_MCP_DOMAIN   domain name (default ss-oracle)
  QEMU_MCP_SHOT     screenshot path (default vendor/vm/qemu_mcp_shot.png)
"""

from __future__ import annotations

import json
import os
import struct
import subprocess
import tempfile
import time
from pathlib import Path

from mcp.server.fastmcp import FastMCP, Image

URI = os.environ.get("QEMU_MCP_URI", "qemu:///system")
DOMAIN = os.environ.get("QEMU_MCP_DOMAIN", "ss-oracle")
ROOT = Path(__file__).resolve().parents[1]
SHOT = Path(
    os.environ.get(
        "QEMU_MCP_SHOT",
        str(ROOT / "vendor" / "vm" / "qemu_mcp_shot.png"),
    )
)

mcp = FastMCP("qemu-gui")


def _virsh(*args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
    cmd = ["virsh", "-c", URI, *args]
    return subprocess.run(cmd, check=check, capture_output=True, text=True)


def qmp(cmd: str, **args) -> dict:
    payload: dict = {"execute": cmd}
    if args:
        payload["arguments"] = args
    proc = _virsh("qemu-monitor-command", DOMAIN, "--pretty", json.dumps(payload))
    data = json.loads(proc.stdout)
    if "error" in data:
        raise RuntimeError(data["error"].get("desc", data["error"]))
    return data


def screenshot_file() -> Path:
    """Capture guest framebuffer to SHOT (PNG)."""
    SHOT.parent.mkdir(parents=True, exist_ok=True)
    # virsh may write PNG even with a .ppm suffix; use a temp then normalize.
    with tempfile.NamedTemporaryFile(suffix=".png", delete=False, dir=SHOT.parent) as tmp:
        tmp_path = Path(tmp.name)
    try:
        _virsh("screenshot", DOMAIN, str(tmp_path))
        # Ensure PNG for MCP Image (virsh on this host already emits PNG).
        raw = tmp_path.read_bytes()
        if raw[:8] == b"\x89PNG\r\n\x1a\n":
            SHOT.write_bytes(raw)
        else:
            from PIL import Image as PILImage

            PILImage.open(tmp_path).save(SHOT, format="PNG")
    finally:
        tmp_path.unlink(missing_ok=True)
    return SHOT


def size() -> tuple[int, int]:
    data = SHOT.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise RuntimeError("screenshot is not PNG")
    w, h = struct.unpack(">II", data[16:24])
    return int(w), int(h)


def move(x: int, y: int) -> None:
    w, h = size()
    # usb-tablet absolute axis is 0..32767
    ax = max(0, min(32767, int(x / max(w, 1) * 32767)))
    ay = max(0, min(32767, int(y / max(h, 1) * 32767)))
    qmp(
        "input-send-event",
        events=[
            {"type": "abs", "data": {"axis": "x", "value": ax}},
            {"type": "abs", "data": {"axis": "y", "value": ay}},
        ],
    )


def btn(name: str, down: bool) -> None:
    qmp(
        "input-send-event",
        events=[{"type": "btn", "data": {"down": down, "button": name}}],
    )


@mcp.tool()
def screenshot() -> Image:
    """Capture the Windows guest (ss-oracle) screen."""
    path = screenshot_file()
    time.sleep(0.05)
    return Image(data=path.read_bytes(), format="png")


@mcp.tool()
def click(x: int, y: int, button: str = "left", double: bool = False) -> str:
    """Click at pixel (x, y) of the latest screenshot. button: left|right|middle."""
    screenshot_file()
    time.sleep(0.05)
    move(x, y)
    time.sleep(0.05)
    for _ in range(2 if double else 1):
        btn(button, True)
        btn(button, False)
        time.sleep(0.08)
    return "ok"


@mcp.tool()
def scroll(x: int, y: int, clicks: int = 3, direction: str = "down") -> str:
    """Scroll at (x, y). direction: up|down."""
    screenshot_file()
    time.sleep(0.05)
    move(x, y)
    b = "wheel-down" if direction == "down" else "wheel-up"
    for _ in range(max(1, clicks)):
        btn(b, True)
        btn(b, False)
    return "ok"


PLAIN = {
    " ": "spc",
    "\n": "ret",
    "\t": "tab",
    ".": "dot",
    ",": "comma",
    "-": "minus",
    "=": "equal",
    "/": "slash",
    "\\": "backslash",
    ";": "semicolon",
    "'": "apostrophe",
    "[": "bracket_left",
    "]": "bracket_right",
    "`": "grave_accent",
}
SHIFTED = {
    "!": "1",
    "@": "2",
    "#": "3",
    "$": "4",
    "%": "5",
    "^": "6",
    "&": "7",
    "*": "8",
    "(": "9",
    ")": "0",
    "_": "minus",
    "+": "equal",
    ":": "semicolon",
    '"': "apostrophe",
    "<": "comma",
    ">": "dot",
    "?": "slash",
    "{": "bracket_left",
    "}": "bracket_right",
    "|": "backslash",
    "~": "grave_accent",
}


def keys(*codes: str) -> None:
    qmp(
        "send-key",
        keys=[{"type": "qcode", "data": c} for c in codes],
        **{"hold-time": 40},
    )


@mcp.tool()
def type_text(text: str) -> str:
    """Type text (assumes US keyboard layout in the guest)."""
    for ch in text:
        if ch in PLAIN:
            keys(PLAIN[ch])
        elif ch in SHIFTED:
            keys("shift", SHIFTED[ch])
        elif ch.isupper():
            keys("shift", ch.lower())
        else:
            keys(ch)
        time.sleep(0.01)
    return "ok"


@mcp.tool()
def key(combo: str) -> str:
    """Press a key combo, e.g. 'ctrl+c', 'alt+tab', 'meta_l+r', 'ret', 'esc'."""
    keys(*combo.split("+"))
    return "ok"


@mcp.tool()
def guest_info() -> str:
    """Return domain URI, name, and last screenshot size if present."""
    info = {"uri": URI, "domain": DOMAIN, "shot": str(SHOT)}
    if SHOT.exists():
        try:
            info["size"] = list(size())
        except Exception as e:  # noqa: BLE001
            info["size_error"] = str(e)
    state = _virsh("domstate", DOMAIN, check=False)
    info["state"] = (state.stdout or state.stderr or "").strip()
    return json.dumps(info)


if __name__ == "__main__":
    mcp.run()
