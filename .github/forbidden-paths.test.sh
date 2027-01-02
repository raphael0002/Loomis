#!/bin/sh
# What .github/forbidden-paths.regex must stop and let through. CI and the hook before a push run it.
set -u
cd "$(git rev-parse --show-toplevel)" || exit 1
RE=.github/forbidden-paths.regex
[ -f "$RE" ] || { echo "FAIL: $RE missing"; exit 1; }
fails=0
check() { # $1 = expect (block|allow), $2 = path
  if printf '%s\n' "$2" | grep -qEi -f "$RE"; then got=block; else got=allow; fi
  [ "$got" = "$1" ] || { echo "FAIL: $2 expected $1 got $got"; fails=$((fails + 1)); }
}
for p in docs/PLAN.md docs/README.md mobile/README.md README.de.md readme2.md r.md read.md GEMINI.md README-old.md CLAUDE.local.md README.markdown CLAUDE.md AGENTS.md \
  .claude/settings.json .cursor/rules .github/prompts/x.prompt.md \
  .github/copilot-instructions.md .mcp.json mcp.json .env .env.local local/bench/Cargo.toml fuzz/Cargo.toml \
  target/debug/x a.snap.new mobile/shared/build/x x.sqlite x.sqlite-wal x.db key.pem secret.key cert.pfx app.pdb y.log \
  crates/x/benches/b.rs crates/x/examples/e.rs crates/x/test_data/t \
  .serena/project.yml docs/a.markdown x.mdx graphify-out/g.json .gstack/s .agents/a .opencode/o .augment/a .zed/settings.json .npmrc .netrc .envrc id_rsa id_ed25519.pub AuthKey.p8 release.keystore credentials.json Docs/x.txt .impeccable/x.json .aider.chat.history notes/n.txt specs/s.txt design/d.fig scratch/s.rs dist/x.msi; do
  check block "$p"
done
for p in README.md .github/assets/board.png Cargo.toml Cargo.lock .gitignore rust-toolchain.toml rustfmt.toml clippy.toml deny.toml LICENSE \
  .cargo/config.toml .github/workflows/ci.yml .github/forbidden-paths.regex crates/domain/Cargo.toml \
  crates/domain/src/lib.rs crates/x/src/local/mod.rs crates/x/src/testing.rs crates/x/src/notes.rs \
  crates/app/src/views/board/view.rs crates/app/src/notes/view.rs crates/domain/src/plans/budget.rs crates/server/src/specs.rs migrations/0001_init.sql .sqlx/query-ab.json deploy/Caddyfile \
  deploy/loomis-server.service assets/fonts/Inter.ttf assets/icons/x.svg \
  crates/domain/src/tests.rs crates/server/tests/sim.rs crates/app/src/x/snapshots/a.snap crates/x/proptest-regressions/x.txt \
  mobile/shared/src/commonTest/kotlin/ATest.kt; do
  check allow "$p"
done
[ "$fails" -eq 0 ] || { echo "guard_test: $fails failed"; exit 1; }
echo "guard_test: all passed"
