#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
test "$(uname -sm)" = "Darwin arm64" || { echo 'Apple Silicon macOS is required.' >&2; exit 1; }
profile=${FM1_BUILD_PROFILE:-blood}
app='dist/FM-1 Desktop.app'
binary="${CARGO_TARGET_DIR:-target}/$profile/fm1-desktop"
case "$profile" in
  blood)
    scripts/build-blood.sh
    profile=release
    app='dist/blood/FM-1 Desktop.app'
    binary='blood/.native/fm1-desktop'
    ;;
  release) cargo build --release --locked ;;
  debug) cargo build --locked ;;
  *) echo 'Set FM1_BUILD_PROFILE to blood, release or debug.' >&2; exit 1 ;;
esac
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 644 docs/COMPATIBILITY.md "$app/Contents/Resources/COMPATIBILITY.md"
iconset=$(mktemp -d)/AppIcon.iconset
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z $size $size assets/icon.png --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) assets/icon.png --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$iconset")"
install -m 755 "$binary" "$app/Contents/MacOS/fm1-desktop"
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
rm -rf "$app/Contents/PlugIns/FM-1 Desktop.component"
scripts/build-au.sh "$profile" "$app/Contents/PlugIns"
if [ -n "${SIGN_ID:-}" ]; then
  codesign --force --timestamp --options runtime --entitlements scripts/entitlements.plist --sign "$SIGN_ID" "$app"
else
  codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"
printf '%s\n' "$PWD/$app"
