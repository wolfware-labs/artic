#!/usr/bin/env bash
# Fails when the facade, `artic`, depends on notify or log without its `xaml-hot-reload` feature:
# hot reload's dependencies must not reach an app built without it, nor the facade's `testing`
# feature on its own. Lists every package of the facade's normal dependency graph with
# `--no-default-features --features xaml-runtime,testing`, for every target platform, and names
# each hot reload dependency it holds. Fails closed: a cargo or grep error, or a list without the
# facade itself, exits 2. Reads the workspace of the manifest given as the first argument, or the
# repository's (scripts/test-check-hot-reload-deps.sh passes its fixtures).
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
manifest=${1:-Cargo.toml}
packages=$(cargo tree --locked --manifest-path "$manifest" -p artic -e normal --no-default-features \
  --features xaml-runtime,testing --target all --prefix none --format '{p}')
status=$?
if [ "$status" -ne 0 ]; then
  echo "cargo tree failed with status $status"
  exit 2
fi
names=$(printf '%s\n' "$packages" | cut -d' ' -f1 | sort -u)
if ! printf '%s\n' "$names" | grep -qx artic; then
  echo "cargo tree listed no facade"
  exit 2
fi
hits=$(printf '%s\n' "$names" | grep -x -E 'notify|log')
hits_status=$?
if [ "$hits_status" -gt 1 ]; then
  echo "grep failed with status $hits_status"
  exit 2
fi
if [ "$hits_status" -eq 0 ]; then
  echo "The facade pulls these hot reload dependencies without \`xaml-hot-reload\`:"
  echo "$hits"
  exit 1
fi
