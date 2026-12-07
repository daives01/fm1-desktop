#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
python="${PYTHON:-${FM1_DEV_TOOLS:-$HOME/Library/Developer/fm1-desktop}/venv/bin/python3}"
cargo build --locked
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
"${CARGO_TARGET_DIR:-target}/debug/fm1-desktop" --scene icon --snap "$work/device.png"
"$python" -I scripts/icon.py "$work/device.png" assets
ls assets/icon.png assets/social-preview.png
