#!/bin/sh
set -eu
script_dir="$(cd "$(dirname "$0")" && pwd)"
tools="${FM1_DEV_TOOLS:-$HOME/Library/Developer/fm1-desktop}"
FM1_LIVE_BIN="${FM1_LIVE_BIN:-$tools/bin/fm1-live}"
LINK_FWSC="${LINK_FWSC:-$script_dir/../dist/connector/fm1-desktop-connector-0.9.1.fwsc}"
run="${1:?Usage: emulate-link.sh EMPTY_DIR [FIRMWARE.fwsc]}"
shift
bin="${FM1_DESKTOP_BIN:-$script_dir/../target/debug/fm1-desktop}"
mkdir -p "$run/work"
shot="$("$bin" link-trace "$run" "$@")"
cd "$run"
FM1_USB_OUT_SLOTS="${FM1_USB_OUT_SLOTS:-12}" FM1_LCD_TIMED=1 FM1_NO_PLAY=1 FM1_USB_SEND="@$run/usb.txt" \
    "$FM1_LIVE_BIN" --fwsc "$LINK_FWSC" --usb --shot "$shot" --lcd-only > trace.log 2>&1
python3 "$script_dir/check-link-trace.py" "$run"
