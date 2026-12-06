#!/bin/sh
set -eu
: "${FM1_LIVE_BIN:?Set FM1_LIVE_BIN to the fm1-live emulator binary}"
: "${LINK_FWSC:?Set LINK_FWSC to the Link frames receiver package}"
run="${1:?Usage: emulate-link.sh EMPTY_DIR [FIRMWARE.wasm]}"
shift
script_dir="$(cd "$(dirname "$0")" && pwd)"
bin="${FM1_DESKTOP_BIN:-$script_dir/../target/release/fm1-desktop}"
mkdir -p "$run/work"
shot="$("$bin" link-trace "$run" "$@")"
cd "$run"
FM1_USB_OUT_SLOTS="${FM1_USB_OUT_SLOTS:-12}" FM1_LCD_TIMED=1 FM1_NO_PLAY=1 FM1_USB_SEND="@$run/usb.txt" \
    "$FM1_LIVE_BIN" --fwsc "$LINK_FWSC" --usb --shot "$shot" --lcd-only > trace.log 2>&1
python3 "$script_dir/check-link-trace.py" "$run"
