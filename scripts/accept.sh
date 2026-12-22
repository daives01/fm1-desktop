#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
: "${FM1_ACCEPT_DIR:?Set FM1_ACCEPT_DIR to a scratch directory for acceptance outputs}"
mkdir -p "$FM1_ACCEPT_DIR"
FM1_ACCEPT_DIR="$(cd "$FM1_ACCEPT_DIR" && pwd)"
export FM1_HOME="$FM1_ACCEPT_DIR/data"
scripts/test-blood.sh
bin="blood/.native/fm1-desktop"
sloop="$("$bin" hub get sloop)"
amb="$("$bin" hub get amb)"
"$bin" replay "$sloop" "$amb" "$sloop" "$amb"
"$bin" link-bench
"$bin" --scene fixture --script scripts/switch.json --snap "$FM1_ACCEPT_DIR/scene.png" \
  --tree "$FM1_ACCEPT_DIR/scene.json" --tree-at 0.12,0.26,0.45 --frames 30
python3 scripts/check-scenes.py "$FM1_ACCEPT_DIR"
if [ "${FM1_CHECK_AUDIO:-0}" = 1 ]; then
    "$bin" audio-check "$sloop" "$amb"
fi
