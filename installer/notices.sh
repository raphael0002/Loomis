#!/usr/bin/env bash
# The licences of what Loomis contains that ask to come with it, as one file: those of the sound
# library, and that of the camera library, which cargo has downloaded for the build.
#   installer/notices.sh <licence file of the sound library> <file to write>
set -euo pipefail

camera=$(cargo metadata --locked --format-version 1 |
  jq -r '.packages[] | select(.name == "nokhwa").manifest_path')
if [ -z "$camera" ]; then
  echo "nokhwa is no longer built in; take it out of the notices" >&2
  exit 1
fi
{
  cat "$1"
  printf '\n# nokhwa\n\n```\n'
  cat "$(dirname "${camera//\\//}")/LICENSE"
  printf '```\n'
} > "$2"
