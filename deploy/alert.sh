#!/usr/bin/env bash
# Mails ALERT_EMAIL that a unit failed: alert.sh <unit>, run by loomis-alert@.service.
# Sends through Resend as the server does. MAIL_API points tests somewhere else.
set -euo pipefail

unit=$1
for key in ALERT_EMAIL MAIL_FROM RESEND_API_KEY; do
	[[ -n ${!key:-} ]] || { echo "$unit failed, but $key is not set: nobody was told" >&2; exit 1; }
done

json() { local text=${1//\\/\\\\}; printf '"%s"' "${text//\"/\\\"}"; }
host=$(hostname)
body=$(printf '{"from":%s,"to":[%s],"subject":%s,"text":%s}' \
	"$(json "$MAIL_FROM")" "$(json "$ALERT_EMAIL")" "$(json "Loomis: $unit failed on $host")" \
	"$(json "$unit failed on $host. To see why: journalctl -u $unit -n 50")")

# The key goes in through a file handle: arguments show in the process list.
curl -fsS --max-time 30 --retry 3 --retry-delay 30 --retry-all-errors \
	--config <(printf 'header = "Authorization: Bearer %s"\n' "$RESEND_API_KEY") \
	--header 'Content-Type: application/json' --data "$body" \
	"${MAIL_API:-https://api.resend.com/emails}" >/dev/null
echo "told $ALERT_EMAIL that $unit failed"
