#!/bin/bash
set -eu
export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
cd "$(dirname "$0")/.."
mkdir -p target dist/web
stage=$(mktemp -d "$PWD/target/web-blood.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
for name in arithmetic presets cartridge decode digest firmware hw hw_eq hw_fft hw_kernel hw_src hw_vector hw_wide lcd machine matrix memory p33 panel peripherals processor registers sectors spiflash; do
    cp "blood/$name.blood" "$stage/"
done
cp web/*.blood "$stage/"
BLOOD_PROJECT="$stage" scripts/blood.sh build fm1 --dev --opt 3 --target wasm32-unknown-unknown --emit cdylib -o "$PWD/dist/web/fm1.wasm"
cp assets/fonts/Inter-* web/*.mjs web/index.html assets/icon.png dist/web/

cargo build --manifest-path ui/Cargo.toml --locked --release --target wasm32-unknown-unknown
wasm-bindgen --target web --no-typescript --remove-name-section --out-dir dist/web --out-name app \
    ui/target/wasm32-unknown-unknown/release/fm1-desktop.wasm
