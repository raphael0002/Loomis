#!/usr/bin/env bash
# Makes a universal Loomis.app and target/installer/Loomis-<version>.dmg from two built binaries
# and the notices of the libraries in them:
#   installer/macos/package.sh <version> <aarch64 binary> <x86_64 binary> <notices>
set -euo pipefail

version=$1
binaries=("$2" "$3")
notices=$4
here=$(cd "$(dirname "$0")" && pwd)
ico=$here/../../crates/app/assets/app.ico
out=$here/../../target/installer
image=$out/image
app=$image/Loomis.app
icons=$out/Loomis.iconset
tools=$out/dmgbuild

rm -rf "$image" "$icons"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"

# The Windows icon file holds a PNG for each size: a 6-byte header with their count at 4, then 16
# bytes for each, with the width at 0 (0 is 256), the length at 8 and the offset at 12.
number() { od -An -j "$1" -N "$2" -t "u$2" "$ico" | tr -d ' '; }
count=$(number 4 2)
for ((i = 0; i < count; i++)); do
  entry=$((6 + 16 * i))
  case $(number "$entry" 1) in
    16) names="16x16" ;;
    32) names="16x16@2x 32x32" ;;
    64) names="32x32@2x" ;;
    128) names="128x128" ;;
    0) names="128x128@2x 256x256" ;;
    *) continue ;;
  esac
  for name in $names; do
    dd if="$ico" of="$icons/icon_$name.png" bs=1 \
      skip="$(number $((entry + 12)) 4)" count="$(number $((entry + 8)) 4)" 2>/dev/null
  done
done
iconutil --convert icns --output "$app/Contents/Resources/Loomis.icns" "$icons"

lipo -create "${binaries[@]}" -output "$app/Contents/MacOS/Loomis"
chmod 755 "$app/Contents/MacOS/Loomis"
cp "$here/Info.plist" "$app/Contents/Info.plist"
cp "$notices" "$app/Contents/Resources/Third-party notices.md"
plutil -insert CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -insert CFBundleVersion -string "$version" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

# Apple silicon runs only signed code. LOOMIS_SIGN_AS names a certificate of our own: with the same
# one in every version, the Keychain knows an update as the same app and gives it the saved sign-in
# without asking for a password. "-" is no identity. Neither is an Apple Developer account's.
# The hardened runtime keeps the libraries of other programs out of Loomis.
codesign --force --sign "${LOOMIS_SIGN_AS:--}" --options runtime \
  --entitlements "$here/entitlements.plist" "$app"
codesign --verify --strict "$app"
[[ $(codesign -dv "$app" 2>&1) =~ flags=[^[:space:]]*runtime ]]

python3 -m venv --clear "$tools"
"$tools/bin/pip" install --quiet --disable-pip-version-check --only-binary :all: \
  --require-hashes --requirement "$here/requirements.txt"
rm -f "$out/Loomis-$version.dmg"
"$tools/bin/dmgbuild" --settings "$here/disk.py" -D "here=$here" -D "app=$app" \
  Loomis "$out/Loomis-$version.dmg"
