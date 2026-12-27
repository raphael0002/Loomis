#!/usr/bin/env bash
# Writes Loomis-update.txt beside an installer: what the app checks before it runs one
# (crates/client/src/update.rs, ADR 0014).
#   sign-update.sh <Loomis-Setup-x.y.z.exe> <x.y.z> <oldest server that version works with>
# LOOMIS_UPDATE_KEY is one of the owner's private keys, as `openssl genpkey` wrote it.
# LOOMIS_UPDATE_KEYS are the public keys the app was built with; the signature must fit one.
set -euo pipefail

setup=$1 version=$2 server=$3
said=$(dirname "$setup")/Loomis-update.txt

# A spare key with a typing mistake would only be missed on the day it is needed.
IFS=, read -ra keys <<<"${LOOMIS_UPDATE_KEYS//[[:space:]]/}"
for key in "${keys[@]}"; do
	if [[ ! $key =~ ^MCowBQYDK2VwAyEA[A-Za-z0-9+/]{43}=$ ]]; then
		echo "LOOMIS_UPDATE_KEYS holds something that is not a public key: $key" >&2
		exit 1
	fi
done

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(umask 077 && printf '%s\n' "$LOOMIS_UPDATE_KEY" >"$work/key")

{
	echo "loomis-update 1"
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
