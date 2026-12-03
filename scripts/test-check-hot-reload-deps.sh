#!/usr/bin/env bash
# Runs check-hot-reload-deps.sh on its fixtures, each a folder of scripts/testdata/hot-reload-deps
# copied into a workspace of its own with a lockfile made offline (manifests are kept as
# Cargo.toml.in, so no tool takes them for packages): it passes clean, whose facade pulls notify and
# log only with `xaml-hot-reload`; names both for leaks, whose `xaml-runtime` pulls notify and whose
# macOS build pulls log, and notify for testing-leaks, whose `testing` pulls it; and exits 2 on
# no-feature, whose facade has no `xaml-runtime`, and on a workspace that doesn't exist. A case
# whose workspace can't be set up fails.
set -uo pipefail
cd "$(dirname "$0")/.."
data=scripts/testdata/hot-reload-deps
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0

check() {
  local case=$1 expected_status=$2 expected=$3
  local workspace="$work/$case"
  if ! { cp -R "$data/$case" "$workspace" &&
    find "$workspace" -name 'Cargo.toml.in' -exec sh -c 'for file; do mv "$file" "${file%.in}" || exit; done' _ {} + &&
    cargo generate-lockfile --offline --quiet --manifest-path "$workspace/Cargo.toml"; }; then
    echo "$case: setting up its workspace failed"
    failed=1
    return
  fi
  local output status
  output=$(scripts/check-hot-reload-deps.sh "$workspace/Cargo.toml" 2>/dev/null)
  status=$?
  if [ "$status" -ne "$expected_status" ] || [ "$output" != "$expected" ]; then
    echo "$case: expected exit $expected_status with:"
    echo "$expected"
    echo "got exit $status with:"
    echo "$output"
    failed=1
  fi
}

check clean 0 ""
check leaks 1 "The facade pulls these hot reload dependencies without \`xaml-hot-reload\`:
log
notify"
check testing-leaks 1 "The facade pulls these hot reload dependencies without \`xaml-hot-reload\`:
notify"
check no-feature 2 "cargo tree failed with status 101"

scripts/check-hot-reload-deps.sh "$work/missing/Cargo.toml" >/dev/null 2>&1
status=$?
if [ "$status" -ne 2 ]; then
  echo "a missing workspace: expected exit 2, got exit $status"
  failed=1
fi

exit "$failed"
