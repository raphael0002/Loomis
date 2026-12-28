#!/usr/bin/env bash
# Prints the oldest server this version works with, from Cargo.toml. Fails when that, or a key in
# LOOMIS_UPDATE_KEYS, is not written as the app reads it (crates/client/src/update.rs). It never
# prints what is wrong: someone may have put a private key there.
set -euo pipefail

# A spare key with a typing mistake would only be missed on the day it is needed.
IFS=, read -ra keys <<<"$(tr -d '[:space:]' <<<"${LOOMIS_UPDATE_KEYS:-}")"
for at in "${!keys[@]}"; do
	if [[ ! ${keys[at]} =~ ^MCowBQYDK2VwAyEA[A-Za-z0-9+/]{43}=$ ]]; then
		echo "Entry $((at + 1)) of LOOMIS_UPDATE_KEYS is not a public key." >&2
		exit 1
	fi
done

server=$(sed -n 's/^server-needed = "\(.*\)"[[:space:]]*$/\1/p' "$(dirname "$0")/../Cargo.toml")
number='(0|[1-9][0-9]{0,3})'
if [[ ! $server =~ ^$number\.$number\.$number$ ]]; then
	echo "server-needed in Cargo.toml is not a version such as 0.2.0." >&2
	exit 1
fi
echo "$server"
