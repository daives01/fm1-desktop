#!/usr/bin/env bash
# Builds FM-1 Desktop for the browser into a static folder: scripts/web-build.sh [OUT] [--dev]
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
out=${1:-$root/dist/web}
shift || true
cd "$root"
manifest=$(cargo metadata --format-version 1 --filter-platform wasm32-unknown-unknown |
    python3 -c 'import json,sys; m=json.load(sys.stdin); print(next(p["manifest_path"] for p in m["packages"] if p["name"]=="rune"))')
rune=$(dirname "$(dirname "$(dirname "$manifest")")")
rm -rf "$out"
export RUSTFLAGS="${RUSTFLAGS:-} -Clink-arg=--growable-table"
bash "$rune/scripts/web-build.sh" fm1-desktop --out "$out" --no-html "$@"
jit=$(cd "$out" && ls snippets/fm1-desktop-*/src/web/jit.js)
python3 - "$out/app.js" "./$jit" <<'PY'
import sys
path, jit = sys.argv[1], sys.argv[2]
js = open(path).read()
assert 'from "env"' in js, "the emulator's JIT import moved"
open(path, "w").write(js.replace('from "env"', f'from "{jit}"'))
PY
cp web/index.html "$out/index.html"
cp assets/icon.png "$out/icon.png"
echo "Serve $out over HTTPS (or http://localhost)."
