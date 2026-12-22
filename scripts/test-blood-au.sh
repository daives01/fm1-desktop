#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
usage() {
    echo 'Usage: test-blood-au.sh APP_EXECUTABLE COMPONENT [FIRMWARE.fwsc [128|256]]' >&2
    exit 2
}
[ "$#" -ge 2 ] && [ "$#" -le 4 ] || usage
bin=$1
component=$2
firmware=${3:-}
slice=${4:-128}
case "$slice" in 128|256) ;; *) usage ;; esac
test -x "$bin"
codesign --verify --strict "$component"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/host"
cp au-blood/host/*.blood blood/au_bridge.blood "$work/host/"
export BLOOD_PROJECT="$work/host"
scripts/blood.sh check
scripts/blood.sh lint
scripts/blood.sh build --release -o "$work/probe"
export FM1_HOME="$work/home" FM1_NO_AU_INSTALL=1 FM1_NO_UPDATE_CHECK=1 FM1_AU_NO_LAUNCH=1
export FM1_TEST_BRIDGE="/fm1-test-$$"
if [ -n "$firmware" ]; then
    test -r "$firmware"
    duration=13
    set -- "$slice"
    echo "Profiling $firmware with a simulated $slice-frame host"
else
    firmware="$work/Synth.fwsc"
    printf 'FM-1 Desktop fixture\nTest Synth' > "$firmware"
    duration=4
    set --
fi
"$bin" bridge "$firmware" --for "$duration" &
player=$!
status=0
"$work/probe" "$component/Contents/MacOS/FM-1 Desktop" "$@" || status=$?
wait "$player"
test "$status" = 0
if [ "$duration" = 4 ]; then
    echo 'Audio Unit passed private stereo, MIDI, display, library and rate-change checks.'
fi
