#!/bin/sh
set -eu
tools="${FM1_DEV_TOOLS:-$HOME/Library/Developer/fm1-desktop}"
JIELI_TOOLCHAIN="${JIELI_TOOLCHAIN:-$tools/jieli-toolchain}"
AC79_SDK="${AC79_SDK:-$tools/ac79-sdk}"
PYTHON="${PYTHON:-$tools/venv/bin/python3}"
work="${1:?Usage: build-receiver.sh EMPTY_DIR [VERSION]}"
version="${2:-0.9.1}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
git clone --quiet https://github.com/zvenson/vibe-link "$work"
git -C "$work" checkout --quiet 4adc7e9
git -C "$work" apply "$repo/firmware/link-frames.patch"
cd "$work"
JIELI_TOOLCHAIN="$JIELI_TOOLCHAIN" AC79_SDK="$AC79_SDK" PYTHON="$PYTHON" ./build.sh --release "$version"
mkdir -p "$repo/dist/connector"
cp "$work"/build/fm1-desktop-connector-"$version".fwsc "$repo/dist/connector/"
ls "$repo/dist/connector/fm1-desktop-connector-$version.fwsc"
