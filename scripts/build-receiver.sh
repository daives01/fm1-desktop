#!/bin/sh
set -eu
: "${JIELI_TOOLCHAIN:?Set JIELI_TOOLCHAIN to the JieLi pi32v2 toolchain}"
: "${AC79_SDK:?Set AC79_SDK to the AC79 SDK checkout}"
work="${1:?Usage: build-receiver.sh EMPTY_DIR [VERSION]}"
version="${2:-0.9}"
repo="$(cd "$(dirname "$0")/.." && pwd)"
git clone --quiet https://github.com/zvenson/vibe-link "$work"
git -C "$work" checkout --quiet 4adc7e9
git -C "$work" apply "$repo/firmware/link-frames.patch"
cd "$work"
JIELI_TOOLCHAIN="$JIELI_TOOLCHAIN" AC79_SDK="$AC79_SDK" ./build.sh --release "$version"
ls "$work"/build/*.fwsc
