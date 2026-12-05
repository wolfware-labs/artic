#!/usr/bin/env bash
# Runs check-hot-reload-release.sh on its fixtures, each a folder of scripts/testdata/hot-reload-release
# copied into a workspace of its own with a lockfile made offline (the manifest is kept as
# Cargo.toml.in, so no tool takes it for a package): it passes clean, a facade whose release build
# holds no hot reload service; names the file and the thread name for leaks, whose release build
# holds it; and exits 2 on no-lib, whose build makes no libartic.rlib, and on a workspace that
# doesn't exist. A case whose workspace can't be set up fails.
set -uo pipefail
cd "$(dirname "$0")/.."
data=scripts/testdata/hot-reload-release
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
  output=$(CARGO_TARGET_DIR="$workspace/target" scripts/check-hot-reload-release.sh "$workspace/Cargo.toml" 2>/dev/null)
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
check leaks 1 "libartic.rlib holds \"artic-hot-reload\", the hot reload service's thread name"
check no-lib 2 "no libartic.rlib in $work/no-lib/target/release"

CARGO_TARGET_DIR="$work/missing/target" scripts/check-hot-reload-release.sh "$work/missing/Cargo.toml" >/dev/null 2>&1
status=$?
if [ "$status" -ne 2 ]; then
  echo "a missing workspace: expected exit 2, got exit $status"
  failed=1
fi

exit "$failed"
