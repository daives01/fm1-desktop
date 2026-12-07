#!/bin/sh
set -eu
tools="${FM1_DEV_TOOLS:-$HOME/Library/Developer/fm1-desktop}"
JIELI_TOOLCHAIN="${JIELI_TOOLCHAIN:-$tools/jieli-toolchain}"
AC79_SDK="${AC79_SDK:-$tools/ac79-sdk}"
PYTHON="${PYTHON:-$tools/venv/bin/python3}"
work="${1:?Usage: build-sloop-desktop.sh EMPTY_DIR [VERSION]}"
version="${2:-2.8.5-d1}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
git clone --quiet https://github.com/isod89/sloop-fm1 "$work"
git -C "$work" checkout --quiet v2.8.5
git -C "$work" apply "$repo/firmware/sloop-desktop.patch"
cd "$work"
JIELI_TOOLCHAIN="$JIELI_TOOLCHAIN" AC79_SDK="$AC79_SDK" PYTHON="$PYTHON" sh build.sh
mkdir -p "$repo/dist/connector"
cp "$work/build/felucca.fwsc" "$repo/dist/connector/sloop-desktop-$version.fwsc"
ls "$repo/dist/connector/sloop-desktop-$version.fwsc"
