#!/usr/bin/env bash
# Nightly backup, run as the postgres user by loomis-backup.timer:
#   $BACKUP_DIR/base/<UTC stamp>/  base.tar.gz + pg_wal.tar.gz   physical, for WAL replay
#                                  db.dump                        logical, portable
#                                  counts.txt                     rows when db.dump was taken
# then prunes past BACKUP_KEEP_DAYS and copies the new set, and the files in FILES_DIR, to
# BACKUP_REMOTE when set.
# Connection: the usual PG* variables (defaults: local socket, database loomis).
set -euo pipefail

env_file=${LOOMIS_BACKUP_ENV:-/etc/loomis/backup.env}
# shellcheck source=/dev/null
if [[ -r $env_file ]]; then source "$env_file"; fi

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# psql and PostgreSQL read paths natively; on Windows (local runs) that means C:/... form.
native() { if command -v cygpath >/dev/null; then cygpath -m "$1"; else printf '%s' "$1"; fi; }

if [[ ${1:-} == --dump-in-snapshot ]]; then
	# Called back from psql below, inside its open transaction.
	exec pg_dump --snapshot="$LOOMIS_SNAPSHOT" --format=custom --file="$LOOMIS_DUMP"
fi

export PGDATABASE=${PGDATABASE:-loomis}
dir=${BACKUP_DIR:-/srv/backups}
keep_days=${BACKUP_KEEP_DAYS:-7}
stamp=$(date -u +%Y%m%dT%H%M%SZ)
work="$dir/base/$stamp.part"
mkdir -p "$work"

pg_basebackup --pgdata="$work" --format=tar --gzip --checkpoint=fast --label="loomis $stamp"

# One snapshot for the dump and its row counts, so a restore can be compared exactly.
psql -X -q -v ON_ERROR_STOP=1 <<SQL
-- This session sits idle in its transaction while pg_dump runs, however long that takes.
SET idle_in_transaction_session_timeout = 0;
SET search_path = pg_catalog, pg_temp;
BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY;
SELECT pg_export_snapshot() AS snapshot \gset
\setenv LOOMIS_SNAPSHOT :snapshot
\setenv LOOMIS_DUMP '$(native "$work/db.dump")'
\! bash "$(native "$here/backup.sh")" --dump-in-snapshot
\pset tuples_only on
\pset format unaligned
\o '$(native "$work/counts.txt")'
\i '$(native "$here/counts.sql")'
\o
COMMIT;
SQL
# psql carries on past a failed shell command; a dump that lists is a complete one.
pg_restore --list "$work/db.dump" >/dev/null
[[ -s $work/counts.txt ]]

mv "$work" "$dir/base/$stamp"
echo "backup $stamp: $(du -sh "$dir/base/$stamp" | cut -f1)"

# Base backups are daily, so WAL older than the oldest kept one plus a day is never replayed.
find "$dir/base" -mindepth 1 -maxdepth 1 -type d -mtime +"$keep_days" -exec rm -rf {} +
if [[ -d $dir/wal ]]; then
	find "$dir/wal" -type f -mtime +"$((keep_days + 1))" -delete
fi

if [[ -n ${BACKUP_REMOTE:-} ]]; then
	if ! rclone config show "${BACKUP_REMOTE%%:*}" | grep -q '^type *= *crypt'; then
		echo "warning: $BACKUP_REMOTE is no crypt remote, so whoever reads that storage reads the backup" >&2
	fi
	# The bucket's lifecycle rule expires old objects; nothing is deleted remotely from here. That
	# rule must leave files/ alone: each file is copied once, however long it is needed.
	rclone copy "$dir/base/$stamp" "$BACKUP_REMOTE/base/$stamp"
	# After the dump, so every file the dump knows is there.
	if [[ -n ${FILES_DIR:-} && -e $FILES_DIR/loomis-files.id ]]; then
		rclone copy "$FILES_DIR" "$BACKUP_REMOTE/files" --exclude "/incoming/**" --exclude "/copies/**" --exclude "/unknown/**"
	fi
fi
