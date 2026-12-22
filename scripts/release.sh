#!/bin/sh
# Usage: scripts/release.sh VERSION [--publish] [--asset FILE]...
# Env:   SIGN_ID        Developer ID Application identity; ad-hoc signing when unset
#        NOTARY_PROFILE notarytool keychain profile; notarizes and staples when set (needs SIGN_ID)
set -eu
cd "$(dirname "$0")/.."

version=${1:?Usage: release.sh VERSION [--publish] [--asset FILE]...}
shift
publish=0
assets=
while [ $# -gt 0 ]; do
  case "$1" in
    --publish) publish=1 ;;
    --asset) shift; test -f "${1:?--asset needs a file}" || { echo "No such asset: $1" >&2; exit 1; }; assets="$assets
$1" ;;
    *) echo "Unknown option: $1" >&2; exit 1 ;;
  esac
  shift
done

package_version=$(sed -n 's/^[[:space:]]*version: "\(.*\)"/\1/p' blood/package.blood | head -n 1)
test "$version" = "$package_version" || { echo "blood/package.blood specifies $package_version." >&2; exit 1; }
grep -q "^## v$version " CHANGELOG.md || { echo "CHANGELOG.md has no v$version entry." >&2; exit 1; }
if [ -n "${NOTARY_PROFILE:-}" ] && [ -z "${SIGN_ID:-}" ]; then
  echo 'NOTARY_PROFILE needs SIGN_ID.' >&2
  exit 1
fi
if [ "$publish" = 1 ]; then
  command -v gh >/dev/null || { echo 'gh is required for --publish.' >&2; exit 1; }
  test -z "$(git status --porcelain)" || { echo 'The working tree must be clean to publish.' >&2; exit 1; }
fi

out=dist/release
app='dist/FM-1 Desktop.app'
dmg="$out/FM-1-Desktop-$version.dmg"
rm -rf "$out"
mkdir -p "$out"

FM1_BUILD_PROFILE=release scripts/package.sh >/dev/null
printf 'Architecture: %s (Apple Silicon only)\n' "$(lipo -archs "$app/Contents/MacOS/fm1-desktop")"

notarize() {
  xcrun notarytool submit "$1" --keychain-profile "$NOTARY_PROFILE" --wait | tee "$out/notary.log"
  grep -q 'status: Accepted' "$out/notary.log" || { echo "Notarization failed: see $out/notary.log" >&2; exit 1; }
}

if [ -n "${NOTARY_PROFILE:-}" ]; then
  ditto -c -k --keepParent "$app" "$out/app.zip"
  notarize "$out/app.zip"
  rm "$out/app.zip"
  xcrun stapler staple "$app"
fi

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
ditto "$app" "$stage/FM-1 Desktop.app"
ln -s /Applications "$stage/Applications"
hdiutil create -quiet -volname "FM-1 Desktop $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg"

if [ -n "${SIGN_ID:-}" ]; then
  codesign --force --timestamp --sign "$SIGN_ID" "$dmg"
fi
if [ -n "${NOTARY_PROFILE:-}" ]; then
  notarize "$dmg"
  xcrun stapler staple "$dmg"
  rm -f "$out/notary.log"
  spctl --assess --type open --context context:primary-signature --verbose "$dmg"
  spctl --assess --type execute --verbose "$app"
fi

codesign --verify --deep --strict "$app"
(cd "$out" && shasum -a 256 "$(basename "$dmg")" > SHA256SUMS)
if [ -n "$assets" ]; then
  echo "$assets" | while IFS= read -r file; do
    [ -n "$file" ] && (cd "$(dirname "$file")" && shasum -a 256 "$(basename "$file")") >> "$out/SHA256SUMS"
  done
fi

if [ -n "${SIGN_ID:-}" ]; then
  signing='Developer ID'
else
  signing='ad-hoc (Gatekeeper will block it until the user allows it)'
fi
printf 'Signing: %s\nNotarized: %s\n' "$signing" "$([ -n "${NOTARY_PROFILE:-}" ] && echo yes || echo no)"
cat "$out/SHA256SUMS"

if [ "$publish" = 1 ]; then
  notes=$(awk -v h="## v$version" '$1" "$2 == h {on=1; next} /^## /{on=0} on' CHANGELOG.md)
  set -- "$dmg" "$out/SHA256SUMS"
  if [ -n "$assets" ]; then
    while IFS= read -r file; do [ -n "$file" ] && set -- "$@" "$file"; done <<EOF
$assets
EOF
  fi
  gh release create "v$version" --draft --title "FM-1 Desktop $version" --notes "$notes" --target "$(git rev-parse HEAD)" "$@"
  echo "Draft release v$version created. Review it on GitHub, then publish."
else
  printf 'Built %s\n' "$dmg"
fi
