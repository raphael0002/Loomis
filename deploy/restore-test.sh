#!/usr/bin/env bash
# Proves the newest backup restores, in throwaway clusters that never touch the live one:
#   1. db.dump into an empty cluster: every table's row count equals counts.txt.
#   2. base backup + archived WAL replayed to the end: it starts, and holds at least every
#      change the dump had.
#   3. With LOOMIS_SERVER set, that binary answers /healthz on the replayed database.
# With BACKUP_REMOTE set, the newest set and the WAL come from the remote, not the local copy:
# the remote is what a rebuild elsewhere would have. Exit 0 only when every step passed.
set -euo pipefail

env_file=${LOOMIS_BACKUP_ENV:-/etc/loomis/backup.env}
# shellcheck source=/dev/null
if [[ -r $env_file ]]; then source "$env_file"; fi

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else printf '%s' "$1"; fi; }

port=${RESTORE_PORT:-5439}
scratch=$(mktemp -d)
cluster=""
stop() {
	if [[ -n $cluster ]]; then pg_ctl --pgdata="$cluster" --mode=immediate stop >/dev/null 2>&1 || true; fi
	cluster=""
}
trap 'stop; rm -rf "$scratch"' EXIT

if [[ -n ${BACKUP_REMOTE:-} ]]; then
	dir="$scratch/remote"
	newest=$(rclone lsf --dirs-only "$BACKUP_REMOTE/base" | sort | tail -n 1)
	[[ -n $newest ]] || { echo "no backup in $BACKUP_REMOTE/base" >&2; exit 1; }
	rclone copy "$BACKUP_REMOTE/base/$newest" "$dir/base/$newest"
	rclone copy "$BACKUP_REMOTE/wal" "$dir/wal"
else
	dir=${BACKUP_DIR:-/srv/backups}
fi
latest=$(find "$dir/base" -mindepth 1 -maxdepth 1 -type d ! -name '*.part' | sort | tail -n 1)
[[ -n $latest ]] || { echo "no backup in $dir/base" >&2; exit 1; }
echo "restoring $(basename "$latest")"

# The scratch clusters trust every login, so they listen only on a socket in this private
# directory. Windows dev machines cannot point every client at a socket; they use localhost.
if [[ $OSTYPE == msys || $OSTYPE == cygwin ]]; then
	host=localhost
	listen=(-c listen_addresses=localhost)
	database_host=localhost
else
	host=$scratch
	listen=(-c "listen_addresses=" -c "unix_socket_directories=$scratch")
	database_host=${scratch//\//%2F}
fi
connect=(-h "$host" -p "$port" -U postgres)

start() {
	cluster=$1
	pg_ctl --pgdata="$cluster" --log="$scratch/$(basename "$cluster").log" --wait --timeout=600 \
		--options="-p $port ${listen[*]} -c archive_mode=off" start >/dev/null
}

counts() {
	psql -X -q -At -v ON_ERROR_STOP=1 "${connect[@]}" -d "$1" -f "$here/counts.sql" | tr -d '\r'
}

# 1. Logical: exact counts.
initdb --pgdata="$scratch/logical" --username=postgres --auth=trust --encoding=UTF8 --no-locale >/dev/null
start "$scratch/logical"
# What the dump makes runs as someone who owns that database and nothing else.
createuser "${connect[@]}" --no-superuser --no-createdb --no-createrole restorer
createdb "${connect[@]}" --owner=restorer restored
pg_restore -h "$host" -p "$port" -U restorer --dbname=restored --no-owner --no-privileges \
	--exit-on-error "$latest/db.dump"
if ! diff <(tr -d '\r' <"$latest/counts.txt") <(counts restored); then
	echo "logical restore differs from the backup's counts" >&2
	exit 1
fi
stop
echo "logical restore: counts match"

# 2. Physical: base backup, then every archived segment.
physical="$scratch/physical"
mkdir -p "$physical/pg_wal"
tar -xz -C "$physical" <"$latest/base.tar.gz"
tar -xz -C "$physical/pg_wal" <"$latest/pg_wal.tar.gz"
# The scratch cluster lends its own configuration: a setting from the backup could name a command.
cp "$scratch/logical/"{postgresql.conf,pg_hba.conf,pg_ident.conf} "$physical/"
chmod 700 "$physical"
echo "restore_command = 'cp \"$(native "$dir/wal")/%f\" \"%p\"'" >"$physical/postgresql.auto.conf"
touch "$physical/recovery.signal"
start "$physical"
promoted=0
for _ in $(seq 1 600); do
	state=$(psql -X -At "${connect[@]}" -d postgres -c 'SELECT pg_is_in_recovery()' 2>/dev/null | tr -d '\r' || true)
	if [[ $state == f ]]; then promoted=1; break; fi
	sleep 1
done
((promoted)) || { echo "replay did not finish in 10 minutes" >&2; exit 1; }
database=$(psql -X -At "${connect[@]}" -d postgres \
	-c "SELECT datname FROM pg_database WHERE datname NOT IN ('postgres', 'template0', 'template1') LIMIT 1" | tr -d '\r')
dumped=$(grep '^max_sync_id ' "$latest/counts.txt" | tr -d '\r' | cut -d' ' -f2)
replayed=$(counts "$database" | grep '^max_sync_id ' | cut -d' ' -f2)
# Names of tables stand in the same list, and bash runs what it finds in a number.
for number in "$dumped" "$replayed"; do
	[[ $number =~ ^[0-9]+$ ]] || { echo "the highest sync_id is not a number" >&2; exit 1; }
done
if ((replayed < dumped)); then
	echo "replay reached sync_id $replayed, the dump had $dumped" >&2
	exit 1
fi
echo "physical restore: replayed to sync_id $replayed (dump had $dumped)"

# 3. The server itself on the replayed database.
if [[ -n ${LOOMIS_SERVER:-} ]]; then
	listen_at="127.0.0.1:$((port + 1))"
	DATABASE_URL="postgres://postgres@$database_host:$port/$database" LOOMIS_LISTEN=$listen_at \
		"$LOOMIS_SERVER" >"$scratch/server.log" 2>&1 &
	server=$!
	healthy=0
	for _ in $(seq 1 30); do
		if curl -fsS "http://$listen_at/healthz" >/dev/null 2>&1; then healthy=1; break; fi
		sleep 1
	done
	kill "$server" 2>/dev/null || true
	wait "$server" 2>/dev/null || true
	((healthy)) || { echo "server not healthy on the restored database" >&2; cat "$scratch/server.log" >&2; exit 1; }
	echo "server: healthy on the restored database"
fi
stop
echo "restore test passed"
