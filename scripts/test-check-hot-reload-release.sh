#!/usr/bin/env bash
# Checks the control, release and debug marker results and error exits in isolated offline
# workspaces. Each fixture models a facade build. A setup failure fails its case.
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
check overlay-leaks 1 'libartic.rlib holds "artic-reload-overlay" in release with xaml-hot-reload'
check no-overlay-control 2 'the control build holds no "artic-reload-overlay"'
check debug-overlay-leaks 1 'libartic.rlib holds "artic-reload-overlay" in debug with xaml-runtime'
check no-lib 2 "no libartic.rlib in $work/no-lib/target/release"

CARGO_TARGET_DIR="$work/missing/target" scripts/check-hot-reload-release.sh "$work/missing/Cargo.toml" >/dev/null 2>&1
status=$?
if [ "$status" -ne 2 ]; then
  echo "a missing workspace: expected exit 2, got exit $status"
  failed=1
fi

exit "$failed"
