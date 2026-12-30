#!/usr/bin/env bash
# Sets up (or brings up to date) an Ubuntu 24.04 ARM64 VM for Loomis. Safe to run again.
#   sudo deploy/provision.sh            from a checkout on the VM
# Expects the block volume mounted at /srv. Settings live in /etc/loomis/*.env (created empty
# on the first run); nothing secret is in this repository.
set -euo pipefail

[[ $(id -u) == 0 ]] || { echo "run as root" >&2; exit 1; }
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
pg=18
mountpoint -q /srv || echo "warning: /srv is not a mount; data stays on the boot volume" >&2

export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends ca-certificates curl gnupg nftables openssh-server rclone

keyrings=/etc/apt/keyrings
install -d -m 755 "$keyrings"
if [[ ! -e /etc/apt/sources.list.d/pgdg.list ]]; then
	curl -fsSL https://www.postgresql.org/media/keys/ACCC4CF8.asc | gpg --dearmor --yes -o "$keyrings/pgdg.gpg"
	echo "deb [signed-by=$keyrings/pgdg.gpg] https://apt.postgresql.org/pub/repos/apt noble-pgdg main" \
		>/etc/apt/sources.list.d/pgdg.list
fi
if [[ ! -e /etc/apt/sources.list.d/caddy.list ]]; then
	curl -fsSL https://dl.cloudsmith.io/public/caddy/stable/gpg.key | gpg --dearmor --yes -o "$keyrings/caddy.gpg"
	echo "deb [signed-by=$keyrings/caddy.gpg] https://dl.cloudsmith.io/public/caddy/stable/deb/debian any-version main" \
		>/etc/apt/sources.list.d/caddy.list
fi
apt-get update -q
apt-get install -y -q --no-install-recommends "postgresql-$pg" postgresql-common caddy

# Users: loomis runs the server; deploy uploads builds and may only run release.sh as root.
id loomis >/dev/null 2>&1 || useradd --system --home-dir /nonexistent --shell /usr/sbin/nologin loomis
id deploy >/dev/null 2>&1 || useradd --create-home --shell /bin/bash deploy
install -d -m 700 -o deploy -g deploy /home/deploy/.ssh /home/deploy/incoming
# Checked before it goes in place: a broken sudoers file locks everyone out of sudo.
rule=$(mktemp)
echo "deploy ALL=(root) NOPASSWD: /opt/loomis/deploy/release.sh" >"$rule"
visudo -cf "$rule" >/dev/null
install -m 440 "$rule" /etc/sudoers.d/loomis-deploy
rm -f "$rule"

# Scripts and units, root-owned so neither service user can change what root runs.
install -d -m 755 /opt/loomis /opt/loomis/releases /opt/loomis/deploy
for file in release.sh backup.sh restore-test.sh wal-archive.sh wal-check.sh alert.sh; do
	install -m 755 "$here/$file" /opt/loomis/deploy/
done
install -m 644 "$here/counts.sql" /opt/loomis/deploy/
for unit in loomis-server.service loomis-backup.service loomis-backup.timer \
	loomis-restore-test.service loomis-restore-test.timer \
	loomis-wal-check.service loomis-wal-check.timer loomis-alert@.service; do
	install -m 644 "$here/$unit" /etc/systemd/system/
done

# Settings, created once with every key the services read.
install -d -m 755 /etc/loomis
if [[ ! -e /etc/loomis/server.env ]]; then
	cat >/etc/loomis/server.env <<'ENV'
DATABASE_URL=postgres://loomis@%2Fvar%2Frun%2Fpostgresql/loomis
LOOMIS_LISTEN=127.0.0.1:8080
ENV
fi
# Added empty where missing, also to a file from an earlier run: an empty one is off. A last
# line left without its newline gets it first.
[[ -z $(tail -c1 /etc/loomis/server.env) ]] || echo >>/etc/loomis/server.env
for key in GOOGLE_CLIENT_ID GOOGLE_CLIENT_SECRET GOOGLE_APP_CLIENT_ID \
	GOOGLE_ANDROID_CLIENT_ID MICROSOFT_CLIENT_ID MICROSOFT_CLIENT_SECRET \
	MICROSOFT_TENANT GITHUB_CLIENT_ID GITHUB_CLIENT_SECRET GITHUB_REDIRECT_URL \
	LOOMIS_PUBLIC_URL RESEND_API_KEY MAIL_FROM ALERT_EMAIL \
	FIREBASE_SERVICE_ACCOUNT LIVEKIT_URL LIVEKIT_API_URL LIVEKIT_KEY LIVEKIT_SECRET \
	LOOMIS_FILES_DIR; do
	grep -q "^$key=" /etc/loomis/server.env || echo "$key=" >>/etc/loomis/server.env
done
if [[ ! -e /etc/loomis/backup.env ]]; then
	cat >/etc/loomis/backup.env <<'ENV'
BACKUP_DIR=/srv/backups
BACKUP_KEEP_DAYS=7
# An rclone remote such as sealed:, defined in /etc/loomis/rclone.conf. Make it one of the type
# crypt, over a remote such as oci:loomis-backups: a backup holds everything everybody wrote.
BACKUP_REMOTE=
RCLONE_CONFIG=/etc/loomis/rclone.conf
ENV
fi
[[ -z $(tail -c1 /etc/loomis/backup.env) ]] || echo >>/etc/loomis/backup.env
grep -q '^FILES_DIR=' /etc/loomis/backup.env || echo 'FILES_DIR=/srv/files' >>/etc/loomis/backup.env
if [[ ! -e /etc/loomis/caddy.env ]]; then
	cat >/etc/loomis/caddy.env <<'ENV'
# The public name once DNS points here; until then a local name with LOOMIS_TLS=tls internal.
LOOMIS_DOMAIN=localhost
LOOMIS_TLS=tls internal
ENV
fi
touch /etc/loomis/rclone.conf
chown root:loomis /etc/loomis/server.env
chown root:postgres /etc/loomis/backup.env /etc/loomis/rclone.conf
chown root:caddy /etc/loomis/caddy.env
chmod 640 /etc/loomis/*.env /etc/loomis/rclone.conf

# People's files, once LOOMIS_FILES_DIR=/srv/files; the backup reads them as postgres.
install -d -m 2750 -o loomis -g postgres /srv/files

# PostgreSQL: data and backups on the block volume.
install -d -m 755 /srv/postgresql
install -d -m 700 -o postgres -g postgres /srv/backups "/srv/postgresql/$pg"
data="/srv/postgresql/$pg/main"
if ! pg_lsclusters --no-header | awk '{print $6}' | grep -qx "$data"; then
	if pg_lsclusters --no-header | awk '{print $1, $2}' | grep -qx "$pg main"; then
		# The package's empty default cluster lives on the boot volume; replace it once.
		pg_dropcluster --stop "$pg" main
	fi
	pg_createcluster --datadir="$data" "$pg" main
fi
install -m 644 "$here/postgresql.conf" "/etc/postgresql/$pg/main/conf.d/loomis.conf"
systemctl enable --now "postgresql@$pg-main"
systemctl restart "postgresql@$pg-main"
runuser -u postgres -- psql -X -q -v ON_ERROR_STOP=1 <<'SQL'
SELECT 'CREATE ROLE loomis LOGIN' WHERE NOT EXISTS (SELECT FROM pg_roles WHERE rolname = 'loomis')
\gexec
SELECT 'CREATE DATABASE loomis OWNER loomis' WHERE NOT EXISTS (SELECT FROM pg_database WHERE datname = 'loomis')
\gexec
SQL

# Caddy reads its domain from caddy.env.
install -m 644 "$here/Caddyfile" /etc/caddy/Caddyfile
install -d -m 755 /etc/systemd/system/caddy.service.d
printf '[Service]\nEnvironmentFile=/etc/loomis/caddy.env\n' >/etc/systemd/system/caddy.service.d/loomis.conf

# Firewall: nftables only. Cloud images ship iptables rules that would also apply, and
# netfilter-persistent would load them again at boot.
if dpkg -s netfilter-persistent >/dev/null 2>&1; then
	systemctl disable --now netfilter-persistent || true
	apt-get purge -y -q iptables-persistent netfilter-persistent
fi
install -m 644 "$here/nftables.conf" /etc/nftables.conf

# SSH: keys only, no root. sshd keeps the first value it reads and reads drop-ins in name
# order, so this one sorts before the 50-cloud-init.conf that may allow passwords.
printf 'PasswordAuthentication no\nKbdInteractiveAuthentication no\nPermitRootLogin no\n' \
	>/etc/ssh/sshd_config.d/00-loomis.conf
# Ubuntu starts sshd on demand, so its runtime directory may not exist yet for the check.
install -d -m 755 /run/sshd
sshd -t

systemctl daemon-reload
systemctl enable --now nftables
systemctl try-reload-or-restart ssh
systemctl enable caddy loomis-backup.timer loomis-restore-test.timer loomis-wal-check.timer
systemctl restart caddy
systemctl start loomis-backup.timer loomis-restore-test.timer loomis-wal-check.timer
# The server starts with the first release (release.sh); enabling it now makes it survive reboots.
systemctl enable loomis-server

cat <<'NEXT'
Provisioned. Still to do by hand:
  1. Add the CI deploy key to /home/deploy/.ssh/authorized_keys.
  2. Fill /etc/loomis/server.env (sign-in clients, GitHub, mail, the Firebase key in base64) and caddy.env (domain); restart caddy.
     LOOMIS_PUBLIC_URL is https:// and that domain: invite links in mail start with it.
     ALERT_EMAIL is told when a backup, a restore test or WAL archiving fails; it needs the mail
     settings too. A whole VM that is down needs an outside uptime check on /healthz.
  3. Optional off-site copy: define a remote of the type crypt in /etc/loomis/rclone.conf, set
     BACKUP_REMOTE. Keep its password somewhere else too: no backup can be read without it.
NEXT
