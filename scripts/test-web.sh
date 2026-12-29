#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
export FM1_SLOOP_TEST="${FM1_SLOOP_TEST:-$PWD/target/test-firmware/sloop-2.8.5.fwsc}"
node --experimental-wasm-jspi --experimental-wasm-exnref tests/web.mjs "$FM1_SLOOP_TEST"

deps="$PWD/target/browser-tests"
version=1.64.1
export NODE_PATH="$deps/node_modules"
if [ "$(node -p 'require("playwright/package.json").version' 2>/dev/null || true)" != "$version" ]; then
    npm install --prefix "$deps" --no-save --no-package-lock --ignore-scripts --no-audit --no-fund "playwright@$version"
fi
"$deps/node_modules/.bin/playwright" install --only-shell --no-remove chromium
node tests/browser.mjs "$@"
