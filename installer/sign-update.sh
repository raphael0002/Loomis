#!/usr/bin/env bash
# Writes Loomis-update.txt beside an installer, or Loomis-phone-update.txt beside an app file for
# Android: what the app checks before it uses one (crates/client/src/update.rs, ADR 0014).
#   sign-update.sh <Loomis-Setup-x.y.z.exe or Loomis-x.y.z.apk> <x.y.z>
# LOOMIS_UPDATE_KEY is one of the owner's private keys, as `openssl genpkey` wrote it.
# LOOMIS_UPDATE_KEYS are the public keys the app was built with; the signature must fit one.
set -euo pipefail

setup=$1 version=$2
# The first line keeps the file for one system from vouching for the app of another.
case $setup in
*.apk) name=loomis-phone-update said=$(dirname "$setup")/Loomis-phone-update.txt ;;
*) name=loomis-update said=$(dirname "$setup")/Loomis-update.txt ;;
esac
server=$(bash "$(dirname "$0")/update-settings.sh")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(umask 077 && printf '%s\n' "$LOOMIS_UPDATE_KEY" >"$work/key")

{
	echo "$name 1"
	echo "version $version"
	echo "server $server"
	echo "size $(wc -c <"$setup" | tr -d ' ')"
	echo "sha256 $(sha256sum <"$setup" | cut -d ' ' -f 1)"
} >"$work/said"
openssl pkeyutl -sign -rawin -inkey "$work/key" -in "$work/said" -out "$work/signature"

public=$(openssl pkey -in "$work/key" -pubout -outform DER | base64 -w 0)
if [[ ",${LOOMIS_UPDATE_KEYS//[[:space:]]/}," != *",$public,"* ]]; then
	echo "The key in LOOMIS_UPDATE_KEY is not one of LOOMIS_UPDATE_KEYS: no app would take this update." >&2
	exit 1
fi

{
	cat "$work/said"
	echo "signature $(base64 -w 0 "$work/signature")"
} >"$said"
echo "$said"
