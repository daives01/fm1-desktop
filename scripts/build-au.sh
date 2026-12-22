#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
profile=${1:-blood}
dest=${2:?Usage: build-au.sh blood|release|debug DESTINATION_DIR}
case "$profile" in
    blood|release) mode=--release ;;
    debug) mode=--dev ;;
    *) echo 'Expected blood, release or debug.' >&2; exit 1 ;;
esac
version=$(sed -n 's/^[[:space:]]*version: "\(.*\)"/\1/p' blood/package.blood | head -n 1)
test -n "$version"
au_version=$(echo "$version" | awk -F. '{ print $1 * 65536 + $2 * 256 + $3 }')
mkdir -p target
work=$(mktemp -d "$PWD/target/blood-au.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
cp au-blood/*.blood blood/au_bridge.blood "$work/"
export BLOOD_PROJECT="$work"
if [ "${FM1_CHECK_AU:-0}" = 1 ]; then
    scripts/blood.sh check
    scripts/blood.sh lint
    scripts/blood.sh test --release --timeout 60
fi
scripts/blood.sh build fm1 "$mode" --emit cdylib -o "$work/FM-1 Desktop"
component="$dest/FM-1 Desktop.component"
mkdir -p "$component/Contents/MacOS"
install -m 755 "$work/FM-1 Desktop" "$component/Contents/MacOS/FM-1 Desktop"
cat > "$component/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>FM-1 Desktop</string>
  <key>CFBundleIdentifier</key><string>io.github.daives01.fm1desktop.au</string>
  <key>CFBundleExecutable</key><string>FM-1 Desktop</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>AudioComponents</key>
  <array><dict>
    <key>type</key><string>aumu</string>
    <key>subtype</key><string>Fm1d</string>
    <key>manufacturer</key><string>FmDk</string>
    <key>name</key><string>FM-1 Desktop: FM-1 Desktop</string>
    <key>description</key><string>Plays the firmware running in FM-1 Desktop</string>
    <key>version</key><integer>$au_version</integer>
    <key>factoryFunction</key><string>Fm1DesktopFactory</string>
    <key>sandboxSafe</key><true/>
    <key>tags</key><array><string>Synthesizer</string></array>
  </dict></array>
</dict></plist>
PLIST
plutil -lint "$component/Contents/Info.plist"
if [ -n "${SIGN_ID:-}" ]; then
  codesign --force --timestamp --options runtime --sign "$SIGN_ID" "$component"
else
  codesign --force --sign - "$component"
fi
codesign --verify --strict "$component"
