#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
test "$(uname -sm)" = "Darwin arm64" || { echo 'Apple Silicon macOS is required.' >&2; exit 1; }
scripts/blood.sh --version
cargo build --locked --release -p fm1-platform
mkdir -p blood/.native
cp "${CARGO_TARGET_DIR:-target}/release/libfm1_platform.a" blood/.native/
cd blood
xcrun clang -mmacosx-version-min=15.0 -O2 -Wall -Wextra -Werror -fobjc-arc -c macos/window.m -o .native/window.o
xcrun ar rcs .native/libfm1_window.a .native/window.o
../scripts/blood.sh build --release -o .native/fm1-desktop
