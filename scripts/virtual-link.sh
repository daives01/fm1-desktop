#!/bin/sh
set -eu
script_dir="$(cd "$(dirname "$0")" && pwd)"
: "${FM1_DESKTOP_BIN:?Set FM1_DESKTOP_BIN to the absolute fm1-desktop binary path}"
: "${FM1_LIVE_BIN:?Set FM1_LIVE_BIN to the absolute fm1-live binary path}"
: "${LINK_FWSC:?Set LINK_FWSC to the absolute stock Link 0.4 package path}"
: "${FM1_VIRTUAL_DIR:?Set FM1_VIRTUAL_DIR to an empty scratch directory}"
mkdir -p "$FM1_VIRTUAL_DIR/work"
cd "$FM1_VIRTUAL_DIR"
shot="$("$FM1_DESKTOP_BIN" mirror-trace "$PWD/usb.txt")"
FM1_LCD_TIMED=1 FM1_NO_PLAY=1 FM1_USB_SEND="@$PWD/usb.txt" \
    "$FM1_LIVE_BIN" --fwsc "$LINK_FWSC" --usb --shot "$shot" --lcd-only > trace.log 2>&1
python3 "$script_dir/check-virtual-link.py"
