#!/bin/bash
set -eu
export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
cd "$(dirname "$0")/.."
mkdir -p target dist
stage=$(mktemp -d "$PWD/target/web-blood.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
mkdir "$stage/engine" "$stage/ui" "$stage/site"
for name in arithmetic presets cartridge decode digest firmware hw hw_eq hw_fft hw_kernel hw_src hw_vector hw_wide input lcd machine matrix memory p33 panel peripherals processor registers sectors spiflash translator; do
    cp "blood/$name.blood" "$stage/engine/"
done
cp web/*.blood "$stage/engine/"
for name in actions browse cartridge catalog chrome controls desk_mesh desk_rig desktop device digest input layout menu pcm presets screen window; do
    cp "blood/$name.blood" "$stage/ui/"
done
cp web/ui/*.blood blood/package.lock "$stage/ui/"
build_wasm() {
    BLOOD_PROJECT="$stage/$1" scripts/blood.sh lint
    BLOOD_PROJECT="$stage/$1" scripts/blood.sh build fm1 --release --opt 3 --target wasm32-unknown-unknown --emit cdylib -o "$stage/site/$2.wasm"
}
build_wasm engine fm1
build_wasm ui interface
cp assets/fonts/Inter-* web/*.mjs web/*.wgsl web/index.html assets/icon.png "$stage/site/"
cp LICENSE blood/LICENSE.blood.txt blood/LICENSE.fm1-emu blood/UNICODE-LICENSE.txt "$stage/site/"
if [ -e dist/web ]; then mv dist/web "$stage/previous"; fi
if ! mv "$stage/site" dist/web; then
    if [ -d "$stage/previous" ]; then mv "$stage/previous" dist/web; fi
    exit 1
fi
