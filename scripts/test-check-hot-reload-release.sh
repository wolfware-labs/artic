#!/usr/bin/env bash
# Runs check-hot-reload-release.sh on its fixtures, each a folder of scripts/testdata/hot-reload-release
# copied into a workspace of its own with a lockfile made offline (the manifest is kept as
# Cargo.toml.in, so no tool takes it for a package): it passes clean, a facade whose release build
# holds no hot reload service; names the file and the thread name for leaks, whose release build
# holds it; and exits 2 on no-lib, whose build makes no libartic.rlib, on no-control, whose build with
# `testing` holds no thread name, so a clean result would mean nothing, and on a workspace that
# doesn't exist. A case whose workspace can't be set up fails (scripts/fixture-case.sh).
set -uo pipefail
source "$(dirname "$0")/fixture-case.sh"
cd "$(dirname "$0")/.."
data=scripts/testdata/hot-reload-release
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0

prepare_case() {
  cargo generate-lockfile --offline --quiet --manifest-path "$1/Cargo.toml"
}

run_check() {
  CARGO_TARGET_DIR="$1/target" scripts/check-hot-reload-release.sh "$1/Cargo.toml" 2>/dev/null
}

check clean 0 ""
check leaks 1 "libartic.rlib holds \"artic-hot-reload\", the hot reload service's thread name"
check no-control 2 "the control build, with the service compiled in, holds no \"artic-hot-reload\": the marker no longer names the service's thread"
check no-lib 2 "no libartic.rlib in $work/no-lib/target/release"

CARGO_TARGET_DIR="$work/missing/target" scripts/check-hot-reload-release.sh "$work/missing/Cargo.toml" >/dev/null 2>&1
status=$?
if [ "$status" -ne 2 ]; then
  echo "a missing workspace: expected exit 2, got exit $status"
  failed=1
fi

exit "$failed"
