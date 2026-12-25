#!/usr/bin/env bash
# The one command G1 grades against. Everything it prints is evidence.
#
# cargo fmt --check, clippy -D warnings, and tests on both gate targets. Arm64 runs under
# qemu-user (see .cargo/config.toml); there is no arm64 host in this swarm.
set -euo pipefail
cd "$(dirname "$0")/.."

if command -v sccache >/dev/null 2>&1; then
  export RUSTC_WRAPPER="${RUSTC_WRAPPER:-sccache}"
  export SCCACHE_DIR="${SCCACHE_DIR:-$HOME/.cache/sccache}"
fi

echo "== fmt"
cargo fmt --all -- --check

echo "== clippy"
cargo clippy --workspace --all-targets -- -D warnings

for target in x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu; do
  echo "== test $target"
  cargo test --workspace --target "$target"
done

echo "== leak scan (interim, until #65 publication-sanitize)"
if command -v gitleaks >/dev/null 2>&1; then
  gitleaks git --no-banner --redact --log-opts=-20 .
else
  echo "gitleaks not installed: G1 evidence incomplete" >&2
  exit 1
fi

echo "== naming check (interim)"
scripts/naming-check.sh

echo "OK"
