#!/bin/sh
set -eu
tools="${FM1_DEV_TOOLS:-$HOME/Library/Developer/fm1-desktop}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
sloop="$tools/sloop-src"
[ -d "$sloop" ] || git clone --quiet https://github.com/isod89/sloop-fm1 "$sloop"
git -C "$sloop" checkout --quiet v2.8.5
[ $# -gt 0 ] || set -- "$repo/dist/firmware/sloop-desktop-2.8.5-d4.fwsc"
exec "$tools/venv/bin/python3" -I "$sloop/tools/fm1_install.py" "$@"
