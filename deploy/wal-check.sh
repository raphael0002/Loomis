#!/usr/bin/env bash
# Fails while PostgreSQL cannot archive its WAL: the last try failed and none has worked since.
# failed_count only ever grows, so it cannot tell a past problem from a present one.
set -euo pipefail

failing=$(psql -X -At -v ON_ERROR_STOP=1 -d postgres -c \
	"SELECT last_failed_wal || ' since ' || coalesce(last_archived_time::text, 'the start')
	 FROM pg_stat_archiver
	 WHERE last_failed_time > coalesce(last_archived_time, '-infinity')")
[[ -z $failing ]] || { echo "WAL is not being archived: $failing" >&2; exit 1; }
