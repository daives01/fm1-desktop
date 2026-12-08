#!/bin/sh
set -eu
tools="${FM1_DEV_TOOLS:-$HOME/Library/Developer/fm1-desktop}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
link="$tools/link-src"
[ -d "$link" ] || git clone --quiet https://github.com/zvenson/vibe-link "$link"
git -C "$link" checkout --quiet 4adc7e9
[ $# -gt 0 ] || set -- "$repo/dist/connector/fm1-desktop-connector-0.9.1.fwsc"
exec "$tools/venv/bin/python3" -I "$link/tools/fm1_install.py" "$@"
