#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
scripts/blood.sh --version
mkdir -p blood/.native
install -m 644 assets/fonts/Inter-* blood/.native/
case "${FM1_BUILD_PROFILE:-blood}" in
    blood|release) mode=--release ;;
    debug) mode=--dev ;;
    *) echo 'Expected FM1_BUILD_PROFILE=blood, release or debug.' >&2; exit 1 ;;
esac
scripts/blood.sh build "$mode" -o .native/fm1-desktop
