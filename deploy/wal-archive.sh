#!/usr/bin/env bash
# PostgreSQL archive_command: wal-archive.sh %p %f
# Keeps each WAL segment in $BACKUP_DIR/wal and, when BACKUP_REMOTE is set, in object storage.
# A non-zero exit makes PostgreSQL keep the segment and retry.
set -euo pipefail

env_file=${LOOMIS_BACKUP_ENV:-/etc/loomis/backup.env}
# shellcheck source=/dev/null
if [[ -r $env_file ]]; then source "$env_file"; fi

segment=$1
name=$2
dir="${BACKUP_DIR:-/srv/backups}/wal"
mkdir -p "$dir"
target="$dir/$name"

if [[ -e $target ]]; then
	# PostgreSQL retries a segment until this script succeeds, so it can be here already:
	# identical is fine, anything else means two clusters share one archive.
	cmp -s "$segment" "$target"
else
	# Flushed through the handle that wrote it, so the segment is on disk before it gets its
	# name, and the name is on disk before PostgreSQL may recycle the segment.
	dd if="$segment" of="$target.part" bs=1M conv=fsync status=none
	mv "$target.part" "$target"
	if [[ $OSTYPE != msys && $OSTYPE != cygwin ]]; then sync -f "$dir"; fi
fi

# On every attempt, not just the first: a retry after a failed upload must upload.
if [[ -n ${BACKUP_REMOTE:-} ]]; then
	rclone copyto "$target" "$BACKUP_REMOTE/wal/$name"
fi
