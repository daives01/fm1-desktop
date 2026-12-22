#!/bin/sh
set -eu
test "$(uname -sm)" = "Darwin arm64" || { echo 'Apple Silicon macOS is required.' >&2; exit 1; }
base=$(CDPATH= cd "$(dirname "$0")/.." && pwd)
version=0.0.19
digest=7cbb55dae59d7224e2d1fb1c6a204a4d360105c258f7a8a0e463637ced922128
root="$base/target/blood-toolchain"
dir="$root/$version"
if [ -n "${BLOOD:-}" ]; then
    compiler=$BLOOD
elif [ -x "$dir/blood" ]; then
    compiler="$dir/blood"
elif command -v blood >/dev/null 2>&1 && blood --version | grep -Fq "blood $version "; then
    compiler=blood
else
    mkdir -p "$root"
    stage=$(mktemp -d "$root/.install.XXXXXXXX")
    trap 'rm -rf "$stage"' EXIT
    if [ -n "${BLOOD_ARCHIVE:-}" ]; then
        archive=$BLOOD_ARCHIVE
    else
        archive="$stage/compiler.tar.gz"
        curl -q -fLSs --proto '=https' --proto-redir '=https' --retry 2 \
            "https://github.com/anomalyco/blood/releases/download/v$version/blood-$version-macos-arm64.tar.gz" \
            -o "$archive"
    fi
    actual=$(shasum -a 256 "$archive" | awk '{ print $1 }')
    test "$actual" = "$digest" || { echo 'Blood compiler checksum mismatch.' >&2; exit 1; }
    mkdir "$stage/compiler"
    tar -xzf "$archive" -C "$stage/compiler"
    if ! mv "$stage/compiler" "$dir" 2>/dev/null && [ ! -x "$dir/blood" ]; then
        echo "Could not prepare $dir." >&2
        exit 1
    fi
    rm -rf "$stage"
    trap - EXIT
    compiler="$dir/blood"
fi
"$compiler" --version | grep -Fq "blood $version " || { echo "Expected Blood $version." >&2; exit 1; }
cd "${BLOOD_PROJECT:-$base/blood}"
exec "$compiler" "$@"
