#!/usr/bin/env bash
# Loads a release the way an app or a person does, without any right to it, and checks it: every
# file is there and is what SHA256SUMS.txt says, and the update files fit a key the apps trust.
#   LOOMIS_UPDATE_KEYS=<public keys> installer/check-release.sh <x.y.z> [owner/repository]
set -euo pipefail

version=$1
releases=https://github.com/${2:-raphael0002/loomis-downloads}/releases
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

fail() { echo "::error::$1"; exit 1; }
load() { curl -fsSL --retry 5 --retry-all-errors -o "$1" "$releases/latest/download/$1" || fail "$1 cannot be loaded"; }

latest=$(curl -fsSL --retry 5 -o /dev/null -w '%{url_effective}' "$releases/latest")
[ "${latest##*/}" = "v$version" ] || fail "The latest release is ${latest##*/}, not v$version"

load SHA256SUMS.txt
files=("Loomis-Setup-$version.exe" "Loomis-$version-portable.exe" "Loomis-$version.dmg" "Loomis-$version.apk")
for file in "${files[@]}"; do
  sum=$(awk -v file="$file" '{ sub(/^\*/, "", $2) } $2 == file { print $1 }' SHA256SUMS.txt)
  [ -n "$sum" ] || fail "$file is not in SHA256SUMS.txt"
  load "$file"
  echo "$sum  $file" | sha256sum -c -
done

# What the app does before it uses one (crates/client/src/update.rs).
signed() { # first line, signed file, the file it speaks of
  load "$2"
  grep -v '^signature ' "$2" > said
  sed -n 's/^signature //p' "$2" | base64 -d > signature
  [ "$(head -1 said)" = "$1 1" ] || fail "$2 is for something else"
  grep -qx "version $version" said || fail "$2 names another version"
  grep -qx "size $(wc -c < "$3" | tr -d ' ')" said || fail "$2 names another size"
  grep -qx "sha256 $(sha256sum < "$3" | cut -d' ' -f1)" said || fail "$2 names another sum"
  IFS=, read -ra keys <<< "$(tr -d '[:space:]' <<< "$LOOMIS_UPDATE_KEYS")"
  for key in "${keys[@]}"; do
    base64 -d <<< "$key" > key.der
    if openssl pkeyutl -verify -pubin -keyform DER -inkey key.der -rawin -in said -sigfile signature > /dev/null 2>&1; then
      echo "$2: signed by a key the apps trust"
      return
    fi
  done
  fail "$2 is signed by no key the apps trust"
}
if [ -n "${LOOMIS_UPDATE_KEYS:-}" ]; then
  signed loomis-update Loomis-update.txt "${files[0]}"
  signed loomis-phone-update Loomis-phone-update.txt "${files[3]}"
fi
echo "Loomis $version is complete"
