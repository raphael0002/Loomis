#!/usr/bin/env bash
# Puts the sound library that LiveKit builds on into target/webrtc and prints its folder, which
# LK_CUSTOM_WEBRTC names for the build. Without it the build loads the same file, but unchecked:
#   LK_CUSTOM_WEBRTC=$(installer/webrtc.sh win-x64) cargo build -p app
set -euo pipefail
cd "$(dirname "$0")/.."

# What this version of webrtc-sys-build asks for. A new version brings its own tag and sums.
version=0.3.22
tag=webrtc-a6e4448
case ${1-} in
  win-x64) sum=464c2aff2ff84f78e08c205a21cff82ef093a2532cf0bd800bb34347a0f0360c ;;
  mac-arm64) sum=60a360bf5789ba95d3291b5f6686c4356cf64592f4bd41373ee59c6f45044546 ;;
  mac-x64) sum=201fcf2792e0a76bb8a33d3d64f455fbb1984b1da48dadb3ae812352966f229a ;;
  *)
    echo "installer/webrtc.sh win-x64|mac-arm64|mac-x64" >&2
    exit 2
    ;;
esac
if ! grep -A1 '^name = "webrtc-sys-build"' Cargo.lock | grep -q "^version = \"$version\""; then
  echo "Cargo.lock has another webrtc-sys-build than $version: update installer/webrtc.sh" >&2
  exit 1
fi

name=$1-release
mkdir -p target/webrtc
cd target/webrtc
# The sum of what is there tells an older version's library apart.
if [ "$(cat "$name/sum" 2> /dev/null)" != "$sum" ]; then
  new=$(mktemp -d "$PWD/new.XXXXXX")
  trap 'rm -rf "$new"' EXIT
  curl -fsSL --retry 3 -o "$new/webrtc.zip" \
    "https://github.com/livekit/rust-sdks/releases/download/$tag/webrtc-$name.zip"
  # Git's shell on Windows has the first, a Mac the second.
  check=(sha256sum)
  command -v sha256sum > /dev/null || check=(shasum -a 256)
  echo "$sum  $new/webrtc.zip" | "${check[@]}" -c - >&2
  # Not every Windows has unzip. The tar of Windows and of a Mac reads a zip, that of Git's shell not.
  tar=tar
  if command -v cygpath > /dev/null; then tar=$(cygpath -S)/tar.exe; fi
  "$tar" -xf "$new/webrtc.zip" -C "$new"
  echo "$sum" > "$new/$name/sum"
  rm -rf "$name"
  mv "$new/$name" "$name"
fi
if command -v cygpath > /dev/null; then
  cygpath -m "$PWD/$name"
else
  echo "$PWD/$name"
fi
