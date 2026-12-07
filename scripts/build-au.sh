#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
au_version=$(echo "$version" | awk -F. '{ print $1 * 65536 + $2 * 256 + $3 }')
profile=${1:-release}
dest=${2:?Usage: build-au.sh release|debug DESTINATION_DIR}
case "$profile" in
  release) cargo build --release --locked -p fm1-desktop-au ;;
  debug) cargo build --locked -p fm1-desktop-au ;;
  *) echo 'Profile must be release or debug.' >&2; exit 1 ;;
esac
component="$dest/FM-1 Desktop.component"
rm -rf "$component"
mkdir -p "$component/Contents/MacOS"
install -m 755 "${CARGO_TARGET_DIR:-target}/$profile/libfm1_desktop_au.dylib" "$component/Contents/MacOS/FM-1 Desktop"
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
