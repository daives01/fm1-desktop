#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
unset FM1_DEV FM1_TEST_BRIDGE BLOOD_PROJECT
export FM1_NO_UPDATE_CHECK=1 FM1_NO_AU_INSTALL=1 FM1_AU_NO_LAUNCH=1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export FM1_HOME="$work/data"
expected=b0446effb840740a3aa5c386ce004e79334e4f833d48d82a9eb5edbfde92ae67
verify_sloop() {
    test "$(shasum -a 256 "$1" | awk '{print $1}')" = "$expected" ||
        { echo 'Expected the pinned SLOOP 2.8.5 firmware.' >&2; exit 1; }
}
if [ -z "${FM1_SLOOP_TEST:-}" ]; then
    FM1_SLOOP_TEST="$PWD/target/test-firmware/sloop-2.8.5.fwsc"
    if [ ! -f "$FM1_SLOOP_TEST" ]; then
        curl -q -fLSs --proto '=https' --proto-redir '=https' --retry 2 \
            https://thefirmwarehub.com/fw/sloop-2.8.5.fwsc -o "$work/sloop.fwsc"
        verify_sloop "$work/sloop.fwsc"
        mkdir -p target/test-firmware
        mv "$work/sloop.fwsc" "$FM1_SLOOP_TEST"
    fi
fi
case "$FM1_SLOOP_TEST" in /*) ;; *) FM1_SLOOP_TEST="$PWD/$FM1_SLOOP_TEST" ;; esac
export FM1_SLOOP_TEST
verify_sloop "$FM1_SLOOP_TEST"
python3 tests/rules.py
scripts/blood.sh check
scripts/blood.sh lint
FM1_BUILD_PROFILE=blood FM1_CHECK_AU=1 scripts/package.sh
app="$PWD/dist/blood/FM-1 Desktop.app"
bin="$app/Contents/MacOS/fm1-engine"
cargo test --locked --manifest-path ui/Cargo.toml
"$app/Contents/MacOS/fm1-desktop" --scene sloop --snap "$work/rune.png" --frames 45
test -s "$work/rune.png"
python3 tests/rune.py "$bin" "$FM1_SLOOP_TEST"
codesign --verify --strict --deep "$app"
scripts/blood.sh test --release --timeout 300
python3 scripts/check-blood.py "$work" "$bin" "$FM1_SLOOP_TEST"
python3 scripts/check-scenes.py "$work"
scripts/test-blood-au.sh "$bin" "$app/Contents/PlugIns/FM-1 Desktop.component"
echo 'Blood acceptance checks passed.'
