#!/bin/sh
# Installs the udev rule that lets ToneStrand open a Line 6 pedal over USB (not needed for the Wi-Fi Box).
# Run it once, from the unpacked folder:  sudo ./install-udev.sh     (undo it with: sudo ./install-udev.sh remove)
set -eu
RULE=/etc/udev/rules.d/70-tonestrand.rules
if [ "$(id -u)" != 0 ]; then
    echo "Run this with sudo:  sudo $0 $*" >&2
    exit 1
fi
if [ "${1:-}" = remove ]; then
    rm -f "$RULE"
else
    install -m 0644 "$(dirname "$0")/70-tonestrand.rules" "$RULE"
fi
udevadm control --reload-rules
udevadm trigger --subsystem-match=usb --attr-match=idVendor=0e41 || true
echo "Done. Unplug the pedal and plug it in again if ToneStrand still cannot open it."
