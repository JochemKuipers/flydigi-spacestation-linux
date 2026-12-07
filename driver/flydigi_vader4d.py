#!/usr/bin/env python3
"""Userspace DInput driver for Flydigi Vader 4 Pro.

Reads hidraw interface 2 (report 0x04 / magic 0xFE), republishes a uinput
gamepad (Flydigi VID/PID — no Xbox spoofing), and exposes a Unix-socket
control plane so the companion app can send IF2 commands without fighting
for exclusive hidraw access.
"""

from __future__ import annotations

import argparse
import json
import os
import select
import signal
import socket
import sys
import threading
import time
from pathlib import Path
from typing import Any

_ROOT = Path(__file__).resolve().parents[1]
if str(_ROOT) not in sys.path:
    sys.path.insert(0, str(_ROOT))

from evdev import AbsInfo, UInput, ecodes

from flydigi.bt_evdev import BtEvdevReader, find_bt_evdev
from flydigi.bt_hid_report import BtHidReport, parse_bt_hid_report
from flydigi.button_actions import ActionPlayer
from flydigi.dinput_proto import (
    DeviceInfo,
    DInputDevice,
    LedConfig,
    build_led,
    encode_led_config,
)
from flydigi.enumerate import (
    BT_PID,
    BT_VID,
    PID,
    VID,
    find_input_interface,
    list_vader4_interfaces,
)
from flydigi.gamepad_config import decode_gamepad_config, encode_gamepad_config
from flydigi.ipc import default_socket_path
from flydigi.v1_report import V1Report

BTN_MAP = {
    "a": ecodes.BTN_SOUTH,
    "b": ecodes.BTN_EAST,
    "x": ecodes.BTN_NORTH,
    "y": ecodes.BTN_WEST,
    "lb": ecodes.BTN_TL,
    "rb": ecodes.BTN_TR,
    "select": ecodes.BTN_SELECT,
    "start": ecodes.BTN_START,
    "guide": ecodes.BTN_MODE,
    "ls": ecodes.BTN_THUMBL,
    "rs": ecodes.BTN_THUMBR,
    "c": ecodes.BTN_C,
    "z": ecodes.BTN_Z,
    "m1": ecodes.BTN_TRIGGER_HAPPY1,
    "m2": ecodes.BTN_TRIGGER_HAPPY2,
    "m3": ecodes.BTN_TRIGGER_HAPPY3,
    "m4": ecodes.BTN_TRIGGER_HAPPY4,
    "fn": ecodes.BTN_TRIGGER_HAPPY5,
}

CAP = {
    ecodes.EV_KEY: list(BTN_MAP.values()),
    ecodes.EV_ABS: [
        (
            ecodes.ABS_X,
            AbsInfo(value=0, min=-32767, max=32767, fuzz=16, flat=128, resolution=0),
        ),
        (
            ecodes.ABS_Y,
            AbsInfo(value=0, min=-32767, max=32767, fuzz=16, flat=128, resolution=0),
        ),
        (
            ecodes.ABS_RX,
            AbsInfo(value=0, min=-32767, max=32767, fuzz=16, flat=128, resolution=0),
        ),
        (
            ecodes.ABS_RY,
            AbsInfo(value=0, min=-32767, max=32767, fuzz=16, flat=128, resolution=0),
        ),
        (ecodes.ABS_Z, AbsInfo(value=0, min=0, max=255, fuzz=0, flat=0, resolution=0)),
        (ecodes.ABS_RZ, AbsInfo(value=0, min=0, max=255, fuzz=0, flat=0, resolution=0)),
        (
            ecodes.ABS_HAT0X,
            AbsInfo(value=0, min=-1, max=1, fuzz=0, flat=0, resolution=0),
        ),
        (
            ecodes.ABS_HAT0Y,
            AbsInfo(value=0, min=-1, max=1, fuzz=0, flat=0, resolution=0),
        ),
    ],
    # Dolphin (and SDL) probe EV_FF/FF_RUMBLE before exposing rumble motors.
    ecodes.EV_FF: [ecodes.FF_RUMBLE],
}

# Dolphin uploads Strong + Weak as separate effects; keep a few spare slots.
FF_MAX_EFFECTS = 8

# Shared phys so Dolphin can relate pad + motion nodes (combine also needs uniq,
# which uinput cannot set — motion still appears as its own evdev device).
UINPUT_PHYS = "flydigi-vader4d"

# Linux INPUT_PROP_ACCELEROMETER device: ABS_X/Y/Z = accel (res = units/g),
# ABS_RX/RY/RZ = gyro (res = units per deg/s). Scales match SDL hidapi_flydigi
# for Vader 4 Pro (incl. axis sign flips).
ACCEL_RES_PER_G = 256
GYRO_RES_PER_DPS = 1024
# deg/s at raw ±32767 — SDL gyroScale magnitudes before rad conversion.
_GYRO_DPS_FULLSCALE = (-72000.0, -72000.0, -1200.0)
_GYRO_ABS_MAX = int(72000 * GYRO_RES_PER_DPS)

MOTION_CAP = {
    ecodes.EV_ABS: [
        (
            ecodes.ABS_X,
            AbsInfo(
                value=0,
                min=-32768,
                max=32767,
                fuzz=16,
                flat=0,
                resolution=ACCEL_RES_PER_G,
            ),
        ),
        (
            ecodes.ABS_Y,
            AbsInfo(
                value=0,
                min=-32768,
                max=32767,
                fuzz=16,
                flat=0,
                resolution=ACCEL_RES_PER_G,
            ),
        ),
        (
            ecodes.ABS_Z,
            AbsInfo(
                value=0,
                min=-32768,
                max=32767,
                fuzz=16,
                flat=0,
                resolution=ACCEL_RES_PER_G,
            ),
        ),
        (
            ecodes.ABS_RX,
            AbsInfo(
                value=0,
                min=-_GYRO_ABS_MAX,
                max=_GYRO_ABS_MAX,
                fuzz=16,
                flat=0,
                resolution=GYRO_RES_PER_DPS,
            ),
        ),
        (
            ecodes.ABS_RY,
            AbsInfo(
                value=0,
                min=-_GYRO_ABS_MAX,
                max=_GYRO_ABS_MAX,
                fuzz=16,
                flat=0,
                resolution=GYRO_RES_PER_DPS,
            ),
        ),
        (
            ecodes.ABS_RZ,
            AbsInfo(
                value=0,
                min=-_GYRO_ABS_MAX,
                max=_GYRO_ABS_MAX,
                fuzz=16,
                flat=0,
                resolution=GYRO_RES_PER_DPS,
            ),
        ),
    ],
}


def _ff_mag_to_byte(magnitude: int) -> int:
    """Map Linux FF 0..0xffff rumble magnitude → Flydigi motor byte 0..255."""
    return max(0, min(255, int(magnitude) >> 8))


def _motion_axes(accel: tuple[int, int, int], gyro: tuple[int, int, int]) -> tuple[tuple[int, int, int], tuple[int, int, int]]:
    """Map V1 raw IMU → Linux accelerometer-prop axes (SDL Vader 4 orientation)."""
    ax = -int(accel[0])
    ay = int(accel[1])
    az = int(accel[2])
    gx = int(round(gyro[0] * _GYRO_DPS_FULLSCALE[0] / 32767.0 * GYRO_RES_PER_DPS))
    gy = int(round(gyro[1] * _GYRO_DPS_FULLSCALE[1] / 32767.0 * GYRO_RES_PER_DPS))
    gz = int(round(gyro[2] * _GYRO_DPS_FULLSCALE[2] / 32767.0 * GYRO_RES_PER_DPS))
    return (ax, ay, az), (gx, gy, gz)


def poll_device():
    """Non-blocking. Return ('usb', HidInterface), ('bt', InputDevice), or None."""
    iface = find_input_interface()
    if iface is not None and iface.bus != "bluetooth":
        return ("usb", iface)
    ev = find_bt_evdev()
    if ev is not None:
        return ("bt", ev)
    return None


def detect_xinput_vader() -> bool:
    """True if a Flydigi pad is enumerating as Xbox 360 (045e:028e) — wrong mode."""
    root = Path("/sys/bus/usb/devices")
    if not root.is_dir():
        return False
    for d in root.iterdir():
        try:
            vid = (d / "idVendor").read_text(encoding="utf-8").strip()
            pid = (d / "idProduct").read_text(encoding="utf-8").strip()
        except OSError:
            continue
        if vid != "045e" or pid != "028e":
            continue
        mfg = ""
        product = ""
        try:
            mfg = (d / "manufacturer").read_text(encoding="utf-8").strip()
        except OSError:
            pass
        try:
            product = (d / "product").read_text(encoding="utf-8").strip()
        except OSError:
            pass
        blob = f"{mfg} {product}".lower()
        if "flydigi" in blob or "vader" in blob:
            return True
    return False


def wait_for_device(timeout: float | None = None):
    """Return ('usb', HidInterface) or ('bt', InputDevice)."""
    deadline = None if timeout is None else time.monotonic() + timeout
    while True:
        found = poll_device()
        if found is not None:
            return found
        if deadline is not None and time.monotonic() >= deadline:
            raise TimeoutError("Vader 4 Pro not found (USB IF2 or BT DInput)")
        time.sleep(0.5)


def _info_dict(info: DeviceInfo) -> dict[str, Any]:
    return {
        "device_id": info.device_id,
        "firmware": info.firmware_version,
        "battery": info.battery_level,
        "battery_raw": info.battery,
        "cpu_type": info.cpu_type,
        "connection_type": info.connection_type,
        "motion_sensor_type": info.motion_sensor_type,
        "mac": info.device_mac.hex(),
        "transport": "usb",
        "hid": "04b4:2412",
        "name": "Vader 4 Pro",
    }


def _report_dict(rep: V1Report | BtHidReport) -> dict[str, Any]:
    out: dict[str, Any] = {
        "event": "report",
        "lx": rep.lx,
        "ly": rep.ly,
        "rx": rep.rx,
        "ry": rep.ry,
        "lt": rep.lt,
        "rt": rep.rt,
        "hat_x": rep.hat_x,
        "hat_y": rep.hat_y,
        "hat": rep.hat,
        "buttons": {k: v for k, v in rep.buttons.items() if v},
    }
    if isinstance(rep, V1Report):
        out["accel"] = list(rep.accel)
        out["gyro"] = list(rep.gyro)
    return out


def _led_dict(cfg: LedConfig) -> dict[str, Any]:
    colors = []
    groups = []
    for g in (cfg.groups or [])[: max(1, int(cfg.rgb_num) or 5)]:
        units = [list(u) for u in (g or [])[:10]]
        groups.append(units)
        colors.append(list(g[0]) if g else [0, 0, 0])
    color = colors[0] if colors else [0, 0, 0]
    return {
        "mode": cfg.led_mode,
        "brightness": cfg.light_scale,
        "loop_start": cfg.loop_start,
        "loop_end": cfg.loop_end,
        "loop_time": cfg.loop_time,
        "rgb_num": cfg.rgb_num,
        "color": list(color),
        "colors": colors,
        "groups": groups,
    }


class Daemon:
    def __init__(self, sock_path: Path) -> None:
        self.sock_path = sock_path
        self.stop = False
        self.mode: str = "usb"  # "usb" | "bt"
        self.dev: DInputDevice | None = None
        self.bt: BtEvdevReader | None = None
        self.ui: UInput | None = None
        self.motion: UInput | None = None
        self._last: dict[str, object] = {}
        self._motion_last: dict[str, int] = {}
        self._info: DeviceInfo | None = None
        self._xinput_warned = False
        self._clients: list[socket.socket] = []
        self._subscribers: set[socket.socket] = set()
        self._client_bufs: dict[socket.socket, bytearray] = {}
        self._lock = threading.Lock()
        self._listen: socket.socket | None = None
        self._cfg_raw: bytes | None = None
        self._led_raw: bytes | None = None
        self._rumble_lo = 0
        self._rumble_hi = 0
        self._rumble_until = 0.0
        self._rumble_last = 0.0
        # uinput force-feedback (Dolphin evdev Strong/Weak, SDL, etc.)
        self._ff_effects: dict[int, tuple[int, int]] = {}
        self._ff_playing: set[int] = set()
        self.actions = ActionPlayer()

    def _make_uinput(
        self,
        *,
        vendor: int,
        product: int,
        version: int,
        bustype: int,
    ) -> UInput:
        return UInput(
            CAP,
            name="Flydigi Vader 4 Pro",
            vendor=vendor,
            product=product,
            version=version,
            bustype=bustype,
            phys=UINPUT_PHYS,
            max_effects=FF_MAX_EFFECTS,
        )

    def _make_motion_uinput(
        self,
        *,
        vendor: int,
        product: int,
        version: int,
        bustype: int,
    ) -> UInput:
        return UInput(
            MOTION_CAP,
            name="Flydigi Vader 4 Pro Motion",
            vendor=vendor,
            product=product,
            version=version,
            bustype=bustype,
            phys=UINPUT_PHYS,
            input_props=[ecodes.INPUT_PROP_ACCELEROMETER],
        )

    def _close_uinput(self) -> None:
        if self.motion is not None:
            try:
                self.motion.close()
            except OSError:
                pass
            self.motion = None
        self._motion_last.clear()
        if self.ui is not None:
            try:
                self.ui.close()
            except OSError:
                pass
            self.ui = None
        self._clear_ff()

    def _clear_ff(self) -> None:
        self._ff_effects.clear()
        self._ff_playing.clear()

    def _recompute_ff_rumble(self) -> None:
        """Merge active FF effects into the USB rumble pump."""
        lo = 0
        hi = 0
        for eid in self._ff_playing:
            elo, ehi = self._ff_effects.get(eid, (0, 0))
            lo = max(lo, elo)
            hi = max(hi, ehi)
        self._rumble_lo = lo
        self._rumble_hi = hi
        if lo or hi:
            # Keep refreshing until EV_FF stop / erase (no wall-clock end).
            self._rumble_until = float("inf")
            self._rumble_last = 0.0
            self._pump_rumble(force=True)
        else:
            self._rumble_until = 0.0
            self._rumble_lo = 0
            self._rumble_hi = 0
            if self.mode == "usb" and self.dev is not None:
                try:
                    self.dev.rumble(0, 0)
                except OSError as exc:
                    print(f"flydigi-vader4d: rumble stop failed: {exc}", flush=True)

    def _handle_uinput_ff(self) -> None:
        """Service EV_UINPUT upload/erase + EV_FF play/stop on the uinput fd."""
        ui = self.ui
        if ui is None:
            return
        try:
            events = list(ui.read())
        except BlockingIOError:
            return
        except OSError as exc:
            print(f"flydigi-vader4d: uinput ff read failed: {exc}", flush=True)
            return
        for ev in events:
            if ev.type == ecodes.EV_UINPUT:
                if ev.code == ecodes.UI_FF_UPLOAD:
                    try:
                        upload = ui.begin_upload(ev.value)
                    except OSError as exc:
                        print(
                            f"flydigi-vader4d: FF upload begin failed: {exc}",
                            flush=True,
                        )
                        continue
                    effect = upload.effect
                    if effect.type == ecodes.FF_RUMBLE:
                        rumble = effect.u.ff_rumble_effect
                        self._ff_effects[effect.id] = (
                            _ff_mag_to_byte(rumble.strong_magnitude),
                            _ff_mag_to_byte(rumble.weak_magnitude),
                        )
                        # Live parameter update while already playing (Dolphin).
                        if effect.id in self._ff_playing:
                            self._recompute_ff_rumble()
                    upload.retval = 0
                    try:
                        ui.end_upload(upload)
                    except OSError as exc:
                        print(
                            f"flydigi-vader4d: FF upload end failed: {exc}",
                            flush=True,
                        )
                elif ev.code == ecodes.UI_FF_ERASE:
                    try:
                        erase = ui.begin_erase(ev.value)
                    except OSError as exc:
                        print(
                            f"flydigi-vader4d: FF erase begin failed: {exc}",
                            flush=True,
                        )
                        continue
                    eid = int(erase.effect_id)
                    self._ff_effects.pop(eid, None)
                    self._ff_playing.discard(eid)
                    erase.retval = 0
                    try:
                        ui.end_erase(erase)
                    except OSError as exc:
                        print(
                            f"flydigi-vader4d: FF erase end failed: {exc}",
                            flush=True,
                        )
                    self._recompute_ff_rumble()
            elif ev.type == ecodes.EV_FF:
                eid = int(ev.code)
                if ev.value:
                    if eid in self._ff_effects:
                        self._ff_playing.add(eid)
                        self._recompute_ff_rumble()
                else:
                    if eid in self._ff_playing:
                        self._ff_playing.discard(eid)
                        self._recompute_ff_rumble()

    def _publish_uinput(self, report: V1Report | BtHidReport) -> None:
        ui = self.ui
        if ui is None:
            return
        # Host-side keyboard / combo / macro (SS FeizVKB equivalent).
        try:
            self.actions.on_report(
                report.buttons,
                hat_x=report.hat_x,
                hat_y=report.hat_y,
                lt=report.lt,
                rt=report.rt,
            )
        except OSError:
            pass
        suppress = self.actions.overlay_report_names()
        last = self._last
        for name, code in BTN_MAP.items():
            if name in suppress:
                val = 0
            else:
                val = 1 if report.buttons.get(name) else 0
            key = f"b:{name}"
            if last.get(key) != val:
                ui.write(ecodes.EV_KEY, code, val)
                last[key] = val
        hat_x, hat_y = report.hat_x, report.hat_y
        if "hat_left" in suppress and hat_x < 0:
            hat_x = 0
        if "hat_right" in suppress and hat_x > 0:
            hat_x = 0
        if "hat_up" in suppress and hat_y < 0:
            hat_y = 0
        if "hat_down" in suppress and hat_y > 0:
            hat_y = 0
        for abs_code, value, key in (
            (ecodes.ABS_X, report.lx, "lx"),
            (ecodes.ABS_Y, report.ly, "ly"),
            (ecodes.ABS_RX, report.rx, "rx"),
            (ecodes.ABS_RY, report.ry, "ry"),
            (ecodes.ABS_Z, 0 if "lt" in suppress else report.lt, "lt"),
            (ecodes.ABS_RZ, 0 if "rt" in suppress else report.rt, "rt"),
            (ecodes.ABS_HAT0X, hat_x, "hx"),
            (ecodes.ABS_HAT0Y, hat_y, "hy"),
        ):
            if last.get(key) != value:
                ui.write(ecodes.EV_ABS, abs_code, value)
                last[key] = value
        ui.syn()
        if isinstance(report, V1Report):
            self._publish_motion(report)

    def _publish_motion(self, report: V1Report) -> None:
        motion = self.motion
        if motion is None:
            return
        accel, gyro = _motion_axes(report.accel, report.gyro)
        last = self._motion_last
        changed = False
        for abs_code, value, key in (
            (ecodes.ABS_X, accel[0], "ax"),
            (ecodes.ABS_Y, accel[1], "ay"),
            (ecodes.ABS_Z, accel[2], "az"),
            (ecodes.ABS_RX, gyro[0], "gx"),
            (ecodes.ABS_RY, gyro[1], "gy"),
            (ecodes.ABS_RZ, gyro[2], "gz"),
        ):
            if last.get(key) != value:
                motion.write(ecodes.EV_ABS, abs_code, value)
                last[key] = value
                changed = True
        if changed:
            motion.syn()

    def _broadcast_subscribers(self, obj: dict[str, Any]) -> None:
        if not self._subscribers:
            return
        line = (json.dumps(obj) + "\n").encode()
        dead: list[socket.socket] = []
        for c in list(self._subscribers):
            try:
                c.sendall(line)
            except OSError:
                dead.append(c)
        for c in dead:
            self._drop_client(c)

    def _broadcast_report(self, report: V1Report | BtHidReport) -> None:
        self._broadcast_subscribers(_report_dict(report))

    def _broadcast_presence(self, connected: bool) -> None:
        self._broadcast_subscribers({"event": "presence", "connected": connected})

    def _drop_client(self, c: socket.socket) -> None:
        self._subscribers.discard(c)
        if c in self._clients:
            self._clients.remove(c)
        self._client_bufs.pop(c, None)
        try:
            c.close()
        except OSError:
            pass

    def _reply(self, c: socket.socket, obj: dict[str, Any]) -> None:
        try:
            c.sendall((json.dumps(obj) + "\n").encode())
        except OSError:
            self._drop_client(c)

    def _handle_cmd(self, c: socket.socket, msg: dict[str, Any]) -> None:
        cmd = msg.get("cmd")
        try:
            if cmd == "ping":
                self._reply(c, {"ok": True, "pong": True})
            elif cmd == "subscribe":
                self._subscribers.add(c)
                self._reply(c, {"ok": True})
            elif cmd == "unsubscribe":
                self._subscribers.discard(c)
                self._reply(c, {"ok": True})
            elif cmd == "info":
                self._reply(c, self._cmd_info(refresh=bool(msg.get("refresh"))))
            elif cmd == "rumble":
                self._reply(c, self._cmd_rumble(msg))
            elif cmd == "led_get":
                self._reply(c, self._cmd_led_get())
            elif cmd == "led_set":
                self._reply(c, self._cmd_led_set(msg))
            elif cmd == "config_get":
                self._reply(c, self._cmd_config_get(refresh=bool(msg.get("refresh"))))
            elif cmd == "config_set_sticks":
                self._reply(c, self._cmd_config_set_sticks(msg))
            elif cmd == "config_set_keys":
                self._reply(c, self._cmd_config_set_keys(msg))
            elif cmd == "config_set_motor":
                self._reply(c, self._cmd_config_set_motor(msg))
            elif cmd == "config_set_feel":
                self._reply(c, self._cmd_config_set_feel(msg))
            elif cmd == "config_set_motion":
                self._reply(c, self._cmd_config_set_motion(msg))
            elif cmd == "actions_get":
                self._reply(
                    c,
                    {
                        "ok": True,
                        "actions": self.actions.actions,
                        "path": str(self.actions.path),
                    },
                )
            elif cmd == "actions_set":
                acts = msg.get("actions") or {}
                if not isinstance(acts, dict):
                    raise ValueError("actions must be an object")
                self.actions.save({str(k): v for k, v in acts.items()})
                self._reply(c, {"ok": True, "actions": self.actions.actions})
            else:
                self._reply(c, {"ok": False, "error": f"unknown cmd: {cmd}"})
        except Exception as exc:  # noqa: BLE001 — surface to client
            self._reply(c, {"ok": False, "error": str(exc)})

    def _require_dev(self) -> DInputDevice:
        if self.mode != "usb" or self.dev is None:
            raise RuntimeError(
                "LED/config/rumble need dongle or USB — BT DInput is input-only"
            )
        return self.dev

    def _on_sideband(self, msg: object) -> None:
        if isinstance(msg, V1Report):
            self._publish_uinput(msg)
            self._broadcast_report(msg)

    def _cmd_info(self, *, refresh: bool = False) -> dict[str, Any]:
        if self.dev is None and self.bt is None:
            info: dict[str, Any] = {
                "connected": False,
                "name": None,
                "firmware": None,
                "battery": None,
                "transport": None,
            }
            if detect_xinput_vader():
                info["hint"] = (
                    "Controller is in XInput mode (Xbox 045e:028e). "
                    "Hold FN ◯ + A until the LED is blue (DInput / 04b4:2412)."
                )
                info["seen_mode"] = "xinput"
            return {"ok": True, "info": info}
        if self.mode == "bt":
            return {
                "ok": True,
                "info": {
                    "connected": True,
                    "device_id": None,
                    "firmware": None,
                    "battery": None,
                    "connection_type": "bluetooth",
                    "transport": "bluetooth",
                    "hid": f"{BT_VID:04x}:{BT_PID:04x}",
                    "name": "Flydigi VADER4P",
                    "mac": getattr(self.bt.dev, "uniq", "") if self.bt else "",
                },
            }
        if refresh or self._info is None:
            try:
                self._info = self._require_dev().wait_device_info(
                    timeout=1.5, on_report=self._on_sideband
                )
            except Exception:
                if self._info is None:
                    raise
        info = _info_dict(self._info)
        info["connected"] = True
        return {"ok": True, "info": info}

    def _cmd_rumble(self, msg: dict[str, Any]) -> dict[str, Any]:
        if self.mode == "bt":
            return {
                "ok": False,
                "error": "rumble needs dongle or USB — BT DInput is input-only",
            }
        self._require_dev()
        low = max(0, min(255, int(msg.get("low", 0))))
        high = max(0, min(255, int(msg.get("high", 0))))
        # duration_ms: 0 = single refresh / stop; default 1500 so a manual
        # test is actually felt (motors need continuous OUT report refresh).
        if "duration_ms" in msg:
            duration_ms = max(0, int(msg["duration_ms"]))
        elif low == 0 and high == 0:
            duration_ms = 0
        else:
            duration_ms = 1500
        now = time.monotonic()
        self._rumble_lo = low
        self._rumble_hi = high
        if low == 0 and high == 0:
            self._rumble_until = 0.0
            self.dev.rumble(0, 0)  # type: ignore[union-attr]
        else:
            self._rumble_until = now + duration_ms / 1000.0
            self._rumble_last = 0.0
            self._pump_rumble(force=True)
        return {"ok": True, "low": low, "high": high, "duration_ms": duration_ms}

    def _pump_rumble(self, force: bool = False) -> None:
        if self.mode != "usb" or self.dev is None:
            return
        now = time.monotonic()
        if self._rumble_until <= 0:
            return
        if now >= self._rumble_until:
            self._rumble_until = 0.0
            self._rumble_lo = 0
            self._rumble_hi = 0
            try:
                self.dev.rumble(0, 0)
            except OSError:
                pass
            return
        # SDL's rumble thread paces ~10 ms; 15 ms is a calm middle ground.
        if not force and (now - self._rumble_last) < 0.015:
            return
        try:
            self.dev.rumble(self._rumble_lo, self._rumble_hi)
            self._rumble_last = now
        except OSError as exc:
            print(f"flydigi-vader4d: rumble write failed: {exc}", flush=True)
            self._rumble_until = 0.0

    def _cmd_led_get(self) -> dict[str, Any]:
        dev = self._require_dev()
        led = dev.wait_led_config(timeout=4.0, on_report=self._on_sideband)
        self._led_raw = encode_led_config(led)
        return {"ok": True, "led": _led_dict(led)}

    def _cmd_led_set(self, msg: dict[str, Any]) -> dict[str, Any]:
        cfg = build_led(
            int(msg.get("mode", LedConfig.MODE_STEADY)),
            r=int(msg.get("r", 0)),
            g=int(msg.get("g", 0)),
            b=int(msg.get("b", 0)),
            brightness=int(msg.get("brightness", 80)),
            speed=int(msg.get("speed", 50)),
        )
        self._require_dev().write_led_config(cfg, on_report=self._on_sideband)
        return {"ok": True, "led": _led_dict(cfg)}

    def _fetch_config(self, *, refresh: bool = False):
        # Reuse last blob when possible — a full HID read can take a few seconds
        # and would freeze any UI that calls config_get on the GUI thread.
        if not refresh and self._cfg_raw is not None:
            return decode_gamepad_config(self._cfg_raw)
        dev = self._require_dev()
        cached = self._cfg_raw
        self._cfg_raw = None
        dev.request_gamepad_config()
        deadline = time.monotonic() + 5.0
        while time.monotonic() < deadline:
            msg = dev.pump(0.1)
            if isinstance(msg, V1Report):
                self._publish_uinput(msg)
                self._broadcast_report(msg)
                continue
            if isinstance(msg, tuple) and msg[0] == "config":
                self._cfg_raw = msg[1]
                break
            if isinstance(msg, DeviceInfo):
                self._info = msg
        if self._cfg_raw is None:
            # Pad sometimes ignores a second read while busy — reuse last blob.
            if cached is not None:
                self._cfg_raw = cached
            else:
                raise TimeoutError("config read timeout")
        return decode_gamepad_config(self._cfg_raw)

    def _write_config(self, cfg) -> None:
        data = encode_gamepad_config(cfg)
        # Only update the cache after the pad ACKs every parcel — otherwise a
        # reconnect reloads the old Windows/SS flash mapping and looks like
        # "Save didn't stick".
        self._require_dev().write_gamepad_config(data, on_report=self._on_sideband)
        self._cfg_raw = data

    def _cmd_config_get(self, *, refresh: bool = False) -> dict[str, Any]:
        from flydigi.ss4_f4 import ss4_name_for_key_id

        cfg = self._fetch_config(refresh=refresh)
        return {
            "ok": True,
            "config": {
                "version": cfg.version,
                "package_length": cfg.package_length,
                "profile_slot": 0,  # IF2 config_id currently fixed; SS4 uses same onboard blob
                "keys": [
                    {
                        "id": k.key_id,
                        "name": k.name,
                        "ss4_name": ss4_name_for_key_id(k.key_id),
                        "map_id": k.map_id,
                        "map_name": KEY_NAMES_SAFE(k.map_id),
                        "turbo": k.turbo,
                        "turbo_type": k.turbo_type,
                        "remapped": k.is_remapped,
                    }
                    for k in cfg.keys
                    if k.name not in ("?",)
                ],
                "left_stick": cfg.left_stick.__dict__,
                "right_stick": cfg.right_stick.__dict__,
                "left_trigger": cfg.left_trigger.__dict__,
                "right_trigger": cfg.right_trigger.__dict__,
                "motion": cfg.motion.__dict__,
                "motor": {
                    "main_switch": cfg.motor.main_switch,
                    "left": cfg.motor.left.__dict__,
                    "right": cfg.motor.right.__dict__,
                },
            },
        }

    def _patch_sticks(self, cfg, msg: dict[str, Any]) -> None:
        for side, attr in (
            ("left_stick", "left_stick"),
            ("right_stick", "right_stick"),
            ("left_trigger", "left_trigger"),
            ("right_trigger", "right_trigger"),
        ):
            patch = msg.get(side)
            if not patch:
                continue
            curve = getattr(cfg, attr)
            for field in ("type", "zero", "p0x", "p0y", "p1x", "p1y", "end"):
                if field in patch:
                    setattr(curve, field, int(patch[field]))

    def _patch_motor(self, cfg, msg: dict[str, Any]) -> None:
        if "main_switch" in msg:
            cfg.motor.main_switch = bool(msg["main_switch"])
        for side in ("left", "right"):
            patch = msg.get(side)
            if not patch:
                continue
            motor = getattr(cfg.motor, side)
            for field in ("type", "min", "max", "scale"):
                if field in patch:
                    setattr(motor, field, int(patch[field]))

    def _patch_motion(self, cfg, msg: dict[str, Any]) -> None:
        patch = msg.get("motion")
        if not patch:
            return
        m = cfg.motion
        for field in (
            "map_type",
            "open_key_id",
            "open_map_method",
            "zero",
            "sens_x",
            "sens_y",
            "mode",
            "open_key_ext_id",
        ):
            if field in patch:
                setattr(m, field, int(patch[field]))

    def _cmd_config_set_sticks(self, msg: dict[str, Any]) -> dict[str, Any]:
        cfg = self._fetch_config()
        self._patch_sticks(cfg, msg)
        self._write_config(cfg)
        return {"ok": True}

    def _cmd_config_set_keys(self, msg: dict[str, Any]) -> dict[str, Any]:
        cfg = self._fetch_config()
        for item in msg.get("keys", []):
            kid = int(item["id"])
            if 0 <= kid < len(cfg.keys):
                if "map_id" in item:
                    cfg.keys[kid].map_id = int(item["map_id"])
                if "turbo" in item:
                    cfg.keys[kid].turbo = int(item["turbo"])
                if "turbo_type" in item:
                    cfg.keys[kid].turbo_type = int(item["turbo_type"])
        self._write_config(cfg)
        return {"ok": True}

    def _cmd_config_set_motor(self, msg: dict[str, Any]) -> dict[str, Any]:
        cfg = self._fetch_config()
        self._patch_motor(cfg, msg)
        self._write_config(cfg)
        return {"ok": True}

    def _cmd_config_set_motion(self, msg: dict[str, Any]) -> dict[str, Any]:
        cfg = self._fetch_config()
        self._patch_motion(cfg, msg)
        self._write_config(cfg)
        return {"ok": True, "motion": cfg.motion.__dict__}

    def _cmd_config_set_feel(self, msg: dict[str, Any]) -> dict[str, Any]:
        """One fetch+write for sticks/triggers, motors, and motion (Feel page)."""
        cfg = self._fetch_config()
        self._patch_sticks(cfg, msg)
        self._patch_motor(cfg, msg)
        self._patch_motion(cfg, msg)
        self._write_config(cfg)
        return {"ok": True}

    def _setup_socket(self) -> None:
        if self.sock_path.exists():
            self.sock_path.unlink()
        self.sock_path.parent.mkdir(parents=True, exist_ok=True)
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        s.bind(str(self.sock_path))
        s.listen(8)
        s.setblocking(False)
        os.chmod(self.sock_path, 0o660)
        self._listen = s
        print(f"flydigi-vader4d: control socket {self.sock_path}", flush=True)

    def _accept(self) -> None:
        assert self._listen is not None
        while True:
            try:
                c, _ = self._listen.accept()
            except BlockingIOError:
                break
            c.setblocking(False)
            self._clients.append(c)
            self._client_bufs[c] = bytearray()

    def _service_clients(self) -> None:
        for c in list(self._clients):
            try:
                data = c.recv(4096)
            except BlockingIOError:
                continue
            except OSError:
                self._drop_client(c)
                continue
            if not data:
                self._drop_client(c)
                continue
            buf = self._client_bufs.setdefault(c, bytearray())
            buf.extend(data)
            while b"\n" in buf:
                line, rest = bytes(buf).split(b"\n", 1)
                buf[:] = rest
                if not line.strip():
                    continue
                try:
                    msg = json.loads(line.decode())
                except json.JSONDecodeError:
                    self._reply(c, {"ok": False, "error": "invalid json"})
                    continue
                self._handle_cmd(c, msg)

    def open_device(self) -> bool:
        """Try once to open USB IF2 or BT DInput. Return True if a device is open."""
        found = poll_device()
        if found is None:
            return False
        kind, obj = found
        self.mode = kind
        self._info = None
        self._last.clear()
        if self.dev:
            try:
                self.dev.close()
            except OSError:
                pass
            self.dev = None
        self.bt = None
        self._xinput_warned = False

        if kind == "bt":
            from evdev import InputDevice

            assert isinstance(obj, InputDevice)
            self.bt = BtEvdevReader(obj)
            print(
                f"flydigi-vader4d: BT DInput {obj.path} "
                f"({obj.name} {BT_VID:04x}:{BT_PID:04x})",
                flush=True,
            )
            if self.ui is None:
                self.ui = self._make_uinput(
                    vendor=BT_VID,
                    product=BT_PID,
                    version=0x0101,
                    bustype=ecodes.BUS_BLUETOOTH,
                )
            # BT DInput has no IMU stream — drop any leftover USB motion node.
            if self.motion is not None:
                try:
                    self.motion.close()
                except OSError:
                    pass
                self.motion = None
                self._motion_last.clear()
            self._broadcast_presence(True)
            return True

        iface = obj
        print(
            f"flydigi-vader4d: USB {iface.hidraw} (iface {iface.interface_number})",
            flush=True,
        )
        try:
            self.dev = DInputDevice(iface.hidraw)
        except PermissionError as exc:
            print(
                f"flydigi-vader4d: cannot open {iface.hidraw} ({exc}); "
                "check udev / plug cycle — retrying…",
                flush=True,
            )
            return False
        if self.ui is None:
            self.ui = self._make_uinput(
                vendor=VID,
                product=PID,
                version=0x0111,
                bustype=ecodes.BUS_USB,
            )
        if self.motion is None:
            try:
                self.motion = self._make_motion_uinput(
                    vendor=VID,
                    product=PID,
                    version=0x0111,
                    bustype=ecodes.BUS_USB,
                )
            except OSError as exc:
                print(
                    f"flydigi-vader4d: motion uinput unavailable ({exc})",
                    flush=True,
                )
                self.motion = None
        try:
            self._info = self.dev.wait_device_info(timeout=1.5)
            print(
                f"flydigi-vader4d: device_id={self._info.device_id} "
                f"fw={self._info.firmware_version} batt={self._info.battery_level}",
                flush=True,
            )
        except Exception as exc:  # noqa: BLE001
            print(f"flydigi-vader4d: info probe skipped ({exc})", flush=True)
        try:
            self._fetch_config(refresh=True)
        except Exception as exc:  # noqa: BLE001
            print(f"flydigi-vader4d: config prefetch skipped ({exc})", flush=True)
        self._broadcast_presence(True)
        return True

    def _maybe_warn_xinput(self) -> None:
        if self._xinput_warned:
            return
        if not detect_xinput_vader():
            return
        self._xinput_warned = True
        print(
            "flydigi-vader4d: Flydigi pad is in XInput (045e:028e) — "
            "hold FN ◯ + A until LED is blue for DInput (04b4:2412)",
            flush=True,
        )

    def run(self) -> int:
        def _stop(*_a: object) -> None:
            self.stop = True

        signal.signal(signal.SIGINT, _stop)
        signal.signal(signal.SIGTERM, _stop)

        self._setup_socket()
        self._xinput_warned = False
        print("flydigi-vader4d: waiting for USB IF2 or BT DInput…", flush=True)
        if not self.open_device():
            self._maybe_warn_xinput()

        try:
            while not self.stop:
                assert self._listen is not None
                src_fds: list[int] = []
                if self.mode == "bt" and self.bt is not None:
                    src_fds.append(self.bt.fileno())
                    try:
                        src_fds.append(self.bt.dev.fd)
                    except OSError:
                        pass
                elif self.dev is not None:
                    src_fds.append(self.dev.fileno())
                ui_fd = self.ui.fd if self.ui is not None else None
                fds = [
                    *src_fds,
                    self._listen.fileno(),
                    *[c.fileno() for c in self._clients],
                ]
                if ui_fd is not None:
                    fds.append(ui_fd)
                # Keep accepting IPC while waiting for a pad; poll often.
                if not src_fds:
                    timeout = 0.2
                elif self._rumble_until > time.monotonic() or self._ff_playing:
                    timeout = 0.015
                else:
                    timeout = 1.0
                try:
                    r, _, _ = select.select(fds, [], [], timeout)
                except (ValueError, OSError):
                    time.sleep(0.1)
                    continue

                self._pump_rumble()

                if ui_fd is not None and ui_fd in r:
                    self._handle_uinput_ff()

                if self._listen.fileno() in r:
                    self._accept()
                if any(c.fileno() in r for c in self._clients):
                    self._service_clients()

                if not src_fds:
                    try:
                        if self.open_device():
                            continue
                    except Exception as exc:  # noqa: BLE001
                        print(f"flydigi-vader4d: open wait ({exc})", flush=True)
                    self._maybe_warn_xinput()
                    continue

                if any(fd in r for fd in src_fds):
                    if self.mode == "bt" and self.bt is not None:
                        try:
                            rep = self.bt.pump()
                        except OSError as exc:
                            print(
                                f"flydigi-vader4d: BT read error {exc}, reconnecting…",
                                flush=True,
                            )
                            self._reconnect()
                            continue
                        if rep is not None:
                            self._publish_uinput(rep)
                            self._broadcast_report(rep)
                    elif self.dev is not None:
                        try:
                            data = os.read(self.dev.fileno(), 64)
                        except BlockingIOError:
                            continue
                        except OSError as exc:
                            print(
                                f"flydigi-vader4d: read error {exc}, reconnecting…",
                                flush=True,
                            )
                            self._reconnect()
                            continue
                        # USB V1 or (rare) BT hidraw fallback
                        bt_rep = parse_bt_hid_report(data)
                        if bt_rep is not None:
                            self._publish_uinput(bt_rep)
                            self._broadcast_report(bt_rep)
                            continue
                        msg = self.dev._dispatch(data)
                        if isinstance(msg, V1Report):
                            self._publish_uinput(msg)
                            self._broadcast_report(msg)
                        elif isinstance(msg, DeviceInfo):
                            self._info = msg
                        elif isinstance(msg, tuple) and msg[0] == "config":
                            self._cfg_raw = msg[1]
                        elif isinstance(msg, tuple) and msg[0] == "led":
                            self._led_raw = msg[1]
                elif not r:
                    gone = False
                    if self.mode == "bt" and self.bt is not None:
                        gone = not Path(self.bt.dev.path).exists()
                    elif self.dev is not None:
                        gone = not self.dev.path.exists()
                    if gone:
                        print("flydigi-vader4d: device gone, waiting…", flush=True)
                        self._reconnect()
        finally:
            self._cleanup()
        return 0

    def _reconnect(self) -> None:
        """Drop the current pad and return; main loop keeps servicing IPC."""
        self._broadcast_presence(False)
        self._rumble_until = 0.0
        self._info = None
        self._cfg_raw = None
        self._xinput_warned = False
        if self.dev:
            try:
                self.dev.close()
            except OSError:
                pass
            self.dev = None
        if self.bt:
            try:
                self.bt.close()
            except OSError:
                pass
            self.bt = None
        self._close_uinput()

    def _cleanup(self) -> None:
        for c in list(self._clients):
            self._drop_client(c)
        if self._listen:
            try:
                self._listen.close()
            except OSError:
                pass
        if self.sock_path.exists():
            try:
                self.sock_path.unlink()
            except OSError:
                pass
        self._close_uinput()
        self.actions.close()
        if self.dev:
            self.dev.close()
            self.dev = None
        self.bt = None


def KEY_NAMES_SAFE(map_id: int) -> str:
    from flydigi.gamepad_config import KEY_NAMES

    if map_id == 255:
        return "(native)"
    # Space Station stores keyboard/macro targets as 254 (host-side replay).
    if map_id == 254:
        return "(keyboard/macro)"
    # SS key-priority filler / unused slot sentinel often shows up as "Button 32".
    if map_id == 32:
        return "(unmapped/32)"
    if 0 <= map_id < len(KEY_NAMES) and KEY_NAMES[map_id] != "?":
        return KEY_NAMES[map_id]
    return f"#{map_id}"


def run(once_list: bool = False, sock_path: Path | None = None) -> int:
    if once_list:
        for i in list_vader4_interfaces():
            print(
                f"{i.hidraw} bus={i.bus} iface={i.interface_number} "
                f"phys={i.phys} name={i.name}"
            )
        return 0

    path = sock_path or default_socket_path()
    return Daemon(path).run()


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument(
        "--list", action="store_true", help="List matching hidraw nodes and exit"
    )
    p.add_argument(
        "--socket",
        type=Path,
        default=None,
        help=f"Unix socket path (default: {default_socket_path()})",
    )
    args = p.parse_args()
    raise SystemExit(run(once_list=args.list, sock_path=args.socket))


if __name__ == "__main__":
    main()
