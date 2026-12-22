#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
unset FM1_DEV FM1_TEST_BRIDGE
export FM1_NO_UPDATE_CHECK=1 FM1_NO_AU_INSTALL=1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export FM1_HOME="$work/data"
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked -p fm1-desktop
target=$(CDPATH= cd "${CARGO_TARGET_DIR:-target}" && pwd)
export FM1_SLOOP_TEST="$target/test-firmware/sloop-2.8.5.fwsc"
test -r "$FM1_SLOOP_TEST"
FM1_BUILD_PROFILE=blood scripts/package.sh
app='dist/blood/FM-1 Desktop.app'
bin="$app/Contents/MacOS/fm1-desktop"
codesign --verify --strict --deep "$app"
scripts/blood.sh check
scripts/blood.sh lint
scripts/blood.sh test --release --timeout 300
python3 scripts/check-blood.py "$work" "$target/debug/fm1-desktop" "$bin" "$FM1_SLOOP_TEST"
python3 scripts/check-scenes.py "$work"
cargo run --locked -p fm1-platform --example loopback -- "$bin"
echo 'Blood acceptance checks passed.'
