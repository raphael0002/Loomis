#!/usr/bin/env bash
# Installs one server build. The deploy user uploads it to ~deploy/incoming/loomis-server, then
# may run this, and only this, through sudo:
#   sudo /opt/loomis/deploy/release.sh <sha256>
# Checks the checksum, migrates, points /opt/loomis/current at the new release and restarts;
# if the new release is not healthy within 30 s, the previous one comes back.
# Changes to deploy/ itself reach the VM by running provision.sh again.
set -euo pipefail

expected=${1:-}
root=/opt/loomis
incoming=/home/deploy/incoming/loomis-server
[[ $expected =~ ^[0-9a-f]{64}$ ]] || { echo "usage: release.sh <sha256>" >&2; exit 2; }
# One release at a time: two would race on the upload and the symlink.
exec 9>/run/loomis-release.lock
flock -n 9 || { echo "another release is running" >&2; exit 1; }

# The upload belongs to the deploy user: never follow a link it planted, and check the copy
# root owns, not the file it can still change.
staged=$(mktemp)
trap 'rm -f "$staged"' EXIT
dd if="$incoming" of="$staged" iflag=nofollow status=none
[[ $(sha256sum "$staged" | cut -d' ' -f1) == "$expected" ]] || { echo "checksum mismatch" >&2; exit 1; }
rm -f "$incoming"

release="$root/releases/$expected"
install -d -m 755 "$release"
install -m 755 -o root -g root "$staged" "$release/loomis-server"
previous=$(readlink -e "$root/current" || true)

# Migrations are additive, so the running release keeps working on the new schema; a failed
# one leaves everything as it was.
systemd-run --quiet --wait --pipe --collect --uid=loomis --gid=loomis \
	-p EnvironmentFile=/etc/loomis/server.env "$release/loomis-server" migrate

switch_to() {
	ln -sfn "$1" "$root/current.next"
	mv -T "$root/current.next" "$root/current"
	systemctl restart loomis-server
}

healthy() {
	local listen
	listen=$(sed -n 's/^LOOMIS_LISTEN=//p' /etc/loomis/server.env)
	for _ in $(seq 1 30); do
		if curl -fsS "http://${listen:-127.0.0.1:8080}/healthz" >/dev/null 2>&1; then return 0; fi
		sleep 1
	done
	return 1
}

switch_to "$release"
if ! healthy; then
	echo "release $expected is not healthy" >&2
	if [[ -n $previous && $previous != "$release" ]]; then
		switch_to "$previous"
		if healthy; then
			echo "rolled back to $(basename "$previous")" >&2
		else
			echo "rolled back to $(basename "$previous"), which is not healthy either" >&2
		fi
	fi
	exit 1
fi
echo "released $expected"

# Keep the newest five releases; the current one is always the newest.
find "$root/releases" -mindepth 1 -maxdepth 1 -type d -printf '%T@ %p\n' | sort -rn |
	tail -n +6 | cut -d' ' -f2- | xargs -r rm -rf
