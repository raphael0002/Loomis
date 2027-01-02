#!/usr/bin/env bash
# What has to be built and tested, as lines for GITHUB_OUTPUT. For a pull request that is what its
# files can break; only files known to matter to neither program are left out, so a new kind of file
# counts for all. Everything else is built and tested whole.
#   .github/changed.sh pull_request|push
#   .github/changed.sh files <path>...    (what it would say for these)
set -euo pipefail

app=true server=true phone=true tests='all()'
case $1 in
  # Checked out is the merge with main, so its first parent is main.
  pull_request) files=$(git -c core.quotepath=off diff --name-only --no-renames HEAD^1 HEAD) ;;
  files) files=$(printf '%s\n' "${@:2}") ;;
  *) files= ;;
esac
if [ -n "$files" ]; then
  neither='^(README\.md$|LICENSE$|\.github/(assets/|dependabot\.yml$|workflows/(release|live|deploy|codeql)\.yml$))'
  not_app="$neither|^(deploy/|mobile/|crates/mobile/|Dockerfile$|\.dockerignore$)"
  not_server="$neither|^(installer/([^a]|a[^r])|mobile/|crates/(app|voice)/(src|assets)/)"
  # The phone app tests itself against pictures of the core's answers, not the core.
  grep -qE '^(mobile/|\.github/(workflows/ci\.yml|changed\.sh)$)' <<< "$files" || phone=false
  grep -qvE "$not_app" <<< "$files" || app=false
  grep -qvE "$not_server" <<< "$files" || server=false
  # Only code of our crates: then the tests of those and of all that is made of them.
  rest=$(grep -vE "$not_server" <<< "$files" || true)
  if [ -n "$rest" ] && ! grep -qvE '^crates/[a-z]+/(src|tests)/' <<< "$rest"; then
    tests=$(cut -d/ -f2 <<< "$rest" | sort -u | sed 's/.*/rdeps(=&)/' | paste -sd+ | sed 's/+/ + /g')
  fi
fi
printf 'app=%s\nserver=%s\nphone=%s\ntests=%s\n' "$app" "$server" "$phone" "$tests"
