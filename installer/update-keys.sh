#!/usr/bin/env bash
# Makes the two keys that updates are signed with (ADR 0014), once for a repository, and gives GitHub
# what it needs: both public keys as the variable LOOMIS_UPDATE_KEYS, and the first private key as the
# secret LOOMIS_UPDATE_KEY. Nothing of a private key is printed.
#   installer/update-keys.sh <owner/repository> <folder for the private keys>
# The folder has to be a new one outside the repository. Keep both files where nobody else can read
# them and where a broken disk does not lose them: whoever has one can sign an update that every Loomis
# installs, and without the second one a lost first key means installing by hand again.
set -euo pipefail

if [ $# -ne 2 ]; then
	sed -n '5p' "$0" | cut -c 5- >&2
	exit 2
fi
repository=$1 folder=$2

gh repo view "$repository" --json nameWithOwner >/dev/null
# By itself: when GitHub does not answer, nothing may be taken for "none yet".
names=$(gh variable list -R "$repository" --json name -q '.[].name')
if grep -qx LOOMIS_UPDATE_KEYS <<<"$names"; then
	echo "$repository has update keys already. New ones would stop every installed Loomis from updating." >&2
	exit 1
fi
if [ -e "$folder" ]; then
	echo "$folder exists already. Give a new folder." >&2
	exit 1
fi
mkdir -p "$(dirname "$folder")"
if git -C "$(dirname "$folder")" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
	echo "$folder is inside a repository. Give a folder outside of it." >&2
	exit 1
fi

umask 077
mkdir "$folder"
if command -v icacls >/dev/null; then
	# Windows knows no umask.
	MSYS2_ARG_CONV_EXCL='*' icacls "$(cygpath -w "$folder")" /inheritance:r /grant:r "$USERDOMAIN\\$USERNAME:(OI)(CI)F" >/dev/null
fi
public=()
for name in first second; do
	openssl genpkey -algorithm ed25519 -out "$folder/loomis-update-$name.pem"
	public+=("$(openssl pkey -in "$folder/loomis-update-$name.pem" -pubout -outform DER | base64 | tr -d '\r\n')")
done
LOOMIS_UPDATE_KEYS="${public[0]},${public[1]}"
export LOOMIS_UPDATE_KEYS
bash "$(dirname "$0")/update-settings.sh" >/dev/null

# The secret first: with only the variable set, a release would be built that nothing signs.
gh secret set LOOMIS_UPDATE_KEY -R "$repository" <"$folder/loomis-update-first.pem"
gh variable set LOOMIS_UPDATE_KEYS -R "$repository" --body "$LOOMIS_UPDATE_KEYS"
echo "Done. The private keys are in $folder: move them somewhere safe, and keep them apart."
