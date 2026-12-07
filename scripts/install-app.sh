#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
app=$(scripts/package.sh | tail -n 1)
target="$HOME/Applications"
mkdir -p "$target"
stage=$(mktemp -d "$target/.fm1-install.XXXXXX")
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/FM-1 Desktop.app"
rm -rf "$target/FM-1 Desktop.app"
mv "$stage/FM-1 Desktop.app" "$target/FM-1 Desktop.app"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$target/FM-1 Desktop.app"
printf '%s\n' "$target/FM-1 Desktop.app"
