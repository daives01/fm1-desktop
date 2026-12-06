#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
profile=${FM1_BUILD_PROFILE:-release}
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
scripts/build-au.sh "$profile" "$stage"
target="$HOME/Library/Audio/Plug-Ins/Components"
mkdir -p "$target"
rm -rf "$target/FM-1 Desktop.component"
ditto "$stage/FM-1 Desktop.component" "$target/FM-1 Desktop.component"
killall -9 AudioComponentRegistrar 2>/dev/null || true
printf '%s\n' "$target/FM-1 Desktop.component"
