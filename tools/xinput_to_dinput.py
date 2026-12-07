#!/usr/bin/env python3
"""Switch Vader 4 Pro from XInput (045e:028e) back to DInput (04b4:2412).

Uses the SS3 rumble handshake (SwitchXInput2Android). Requires pyusb and
permission to unbind xpad (sudo for the unbind only).
"""

from __future__ import annotations

import glob
import os
import subprocess
import sys
import time


def find_sysfs() -> str | None:
    for d in glob.glob("/sys/bus/usb/devices/*"):
        try:
            vid = open(f"{d}/idVendor", encoding="utf-8").read().strip()
            pid = open(f"{d}/idProduct", encoding="utf-8").read().strip()
        except OSError:
            continue
        if vid == "045e" and pid == "028e":
            return d
    return None


def main() -> int:
    sysfs = find_sysfs()
    if not sysfs:
        if any("04b4:2412" in l for l in subprocess.check_output(["lsusb"], text=True).splitlines()):
            print("already DInput (04b4:2412)")
            return 0
        print("no XInput Vader (045e:028e) found", file=sys.stderr)
        return 1

    try:
        import usb.core
        import usb.util
    except ImportError:
        print("need pyusb: uv venv && uv pip install pyusb", file=sys.stderr)
        return 2

    for iface in sorted(glob.glob(sysfs + ":*")):
        drv_link = iface + "/driver"
        if not os.path.exists(drv_link):
            continue
        drv = os.path.basename(os.readlink(drv_link))
        name = os.path.basename(iface)
        unbind = f"/sys/bus/usb/drivers/{drv}/unbind"
        print(f"unbind {name} from {drv}")
        try:
            open(unbind, "w", encoding="utf-8").write(name)
        except PermissionError:
            subprocess.check_call(["sudo", "tee", unbind], input=f"{name}\n".encode())

    time.sleep(0.3)
    pad = usb.core.find(idVendor=0x045E, idProduct=0x028E)
    if pad is None:
        print("device disappeared after unbind", file=sys.stderr)
        return 3

    for cfg in pad:
        for intf in cfg:
            n = intf.bInterfaceNumber
            if pad.is_kernel_driver_active(n):
                pad.detach_kernel_driver(n)
    pad.set_configuration()
    intf = pad.get_active_configuration()[(0, 0)]
    ep_out = usb.util.find_descriptor(
        intf,
        custom_match=lambda e: usb.util.endpoint_direction(e.bEndpointAddress)
        == usb.util.ENDPOINT_OUT,
    )
    assert ep_out is not None

    for left, right in ((0xAA, 0xBB), (0xBB, 0xAA), (0xAA, 0xBB), (0, 0)):
        ep_out.write(bytes([0x00, 0x08, 0x00, left, right, 0, 0, 0]))
        time.sleep(0.15)

    for _ in range(25):
        time.sleep(0.3)
        out = subprocess.check_output(["lsusb"], text=True)
        if "04b4:2412" in out:
            print("switched to DInput 04b4:2412")
            return 0
    print("handshake sent but DInput not seen", file=sys.stderr)
    return 4


if __name__ == "__main__":
    raise SystemExit(main())
