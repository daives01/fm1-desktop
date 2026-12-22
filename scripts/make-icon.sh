#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
python="${PYTHON:-${FM1_DEV_TOOLS:-$HOME/Library/Developer/fm1-desktop}/venv/bin/python3}"
scripts/build-blood.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
blood/.native/fm1-desktop --scene icon --snap "$work/device.png"
"$python" -I scripts/icon.py "$work/device.png" assets
ls assets/icon.png assets/social-preview.png
