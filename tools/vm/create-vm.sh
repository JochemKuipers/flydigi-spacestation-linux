#!/usr/bin/env bash
# Create the Space Station reference VM on qemu:///system (no sudo).
#
# BIOS boot with the disk first: a blank disk falls through to the Windows ISO,
# and once Windows is installed the ISO is never booted again, so there is no
# "press any key" prompt to answer.
set -euo pipefail

NAME="${VM_NAME:-ss-oracle}"
ISO="${WIN_ISO:-$HOME/Downloads/Win10_22H2_EnterpriseEval_x64_en-us.iso}"
VIRTIO="${VIRTIO_ISO:-/var/lib/libvirt/images/virtio-win.iso}"
HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="$HERE/../../vendor/vm"
URI=qemu:///system

mkdir -p "$OUT"
rm -f "$OUT/unattend.iso"
xorrisofs -quiet -J -r -V OEMDRV -o "$OUT/unattend.iso" "$HERE/autounattend.xml"

virt-install --connect "$URI" \
  --name "$NAME" \
  --memory 6144 --vcpus 4 --cpu host-passthrough \
  --os-variant win10 \
  --disk "size=60,pool=default,format=qcow2,bus=sata" \
  --disk "path=$ISO,device=cdrom,bus=sata,readonly=on" \
  --disk "path=$VIRTIO,device=cdrom,bus=sata,readonly=on" \
  --disk "path=$(realpath "$OUT/unattend.iso"),device=cdrom,bus=sata,readonly=on" \
  --network network=default,model=e1000e \
  --graphics spice --video qxl \
  --controller usb,model=qemu-xhci \
  --channel unix,target.type=virtio,target.name=org.qemu.guest_agent.0 \
  --boot hd,cdrom \
  --install no_install=yes \
  --noautoconsole
