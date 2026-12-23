#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^[[:space:]]*version: "\(.*\)"/\1/p' blood/package.blood | head -n 1)
test -n "$version"
scripts/build-blood.sh
binary=blood/.native/fm1-desktop
parent=dist/blood
if [ "${FM1_BUILD_PROFILE:-blood}" != blood ]; then parent=dist; fi
mkdir -p "$parent"
work=$(mktemp -d "$PWD/$parent/.fm1-package.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
app="$work/FM-1 Desktop.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 644 docs/COMPATIBILITY.md "$app/Contents/Resources/COMPATIBILITY.md"
install -m 644 LICENSE "$app/Contents/Resources/LICENSE"
install -m 644 blood/LICENSE.blood.txt "$app/Contents/Resources/LICENSE.blood.txt"
install -m 644 blood/LICENSE.fm1-emu "$app/Contents/Resources/LICENSE.fm1-emu"
install -m 644 assets/fonts/Inter-* "$app/Contents/Resources/"
iconset="$work/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z $size $size assets/icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) assets/icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
cargo build --locked --manifest-path ui/Cargo.toml --release
install -m 755 "$binary" "$app/Contents/MacOS/fm1-engine"
install -m 755 ui/target/release/fm1-desktop "$app/Contents/MacOS/fm1-desktop"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>FM-1 Desktop</string>
  <key>CFBundleIdentifier</key><string>io.github.daives01.fm1desktop</string>
  <key>CFBundleExecutable</key><string>fm1-desktop</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
mkdir -p "$app/Contents/PlugIns"
scripts/build-au.sh "${FM1_BUILD_PROFILE:-blood}" "$app/Contents/PlugIns"
if [ -n "${SIGN_ID:-}" ]; then
  codesign --force --timestamp --options runtime --entitlements scripts/entitlements.plist --sign "$SIGN_ID" "$app/Contents/MacOS/fm1-engine"
  codesign --force --timestamp --options runtime --entitlements scripts/entitlements.plist --sign "$SIGN_ID" "$app"
else
  codesign --force --sign - "$app/Contents/MacOS/fm1-engine"
  codesign --force --sign - "$app"
fi
codesign --verify --deep --strict "$app"
destination="$PWD/$parent/FM-1 Desktop.app"
if [ -e "$destination" ]; then mv "$destination" "$work/previous.app"; fi
if ! mv "$app" "$destination"; then
    if [ -d "$work/previous.app" ]; then mv "$work/previous.app" "$destination"; fi
    exit 1
fi
printf '%s\n' "$destination"
