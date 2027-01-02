#!/usr/bin/env bash
# What .github/changed.sh must answer.
set -euo pipefail
cd "$(dirname "$0")"
bad=0
t() { # app server phone tests, then the files
  local got
  got=$(bash changed.sh files "${@:5}" | cut -d= -f2- | paste -sd' ')
  [ "$got" = "$1 $2 $3 $4" ] || { echo "${*:5}: $got, not $1 $2 $3 $4"; bad=1; }
}
t true  false false 'all()' crates/app/src/main.rs
t true  false false 'all()' crates/voice/src/lib.rs installer/loomis.iss
t true  true  false 'rdeps(=domain)' crates/domain/src/lib.rs crates/app/src/main.rs
t true  true  false 'rdeps(=client) + rdeps(=server)' crates/server/src/a.rs crates/client/tests/b.rs
t false true  false 'rdeps(=mobile)' crates/mobile/src/lib.rs
t true  true  false 'all()' crates/server/src/a.rs Cargo.lock
t true  true  false 'all()' crates/server/Cargo.toml
t true  true  false 'all()' migrations/0001_init.sql
t true  true  false 'all()' crates/app/Cargo.toml
t true  true  true  'all()' .github/workflows/ci.yml
t true  true  false 'all()' .config/nextest.toml
t true  true  false 'all()' something/new
t false true  false 'all()' Dockerfile
t true  true  false 'all()' installer/art/disk.png
t false false true  'all()' mobile/shared/build.gradle.kts README.md
t false false false 'all()' README.md .github/workflows/release.yml
[ "$(bash changed.sh push | paste -sd' ')" = 'app=true server=true phone=true tests=all()' ] || { echo "push does not build all"; bad=1; }
[ $bad = 0 ] && echo "changed: all passed"
exit $bad
