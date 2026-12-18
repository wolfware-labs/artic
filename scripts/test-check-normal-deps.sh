#!/usr/bin/env bash
# Check the facade with its runtime and testing features and the caller with no features.
# The facade may pull notify and log only with hot reload. The cases cover a leak from the
# runtime, one from testing and one on macOS. The caller must keep the loader out of its graph.
# Missing arguments, an empty crate name, a missing feature and a missing workspace must each
# fail with exit 2.
set -uo pipefail
source "$(dirname "$0")/fixture-case.sh"
cd "$(dirname "$0")/.."
data=scripts/testdata/normal-deps
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0

prepare_case() {
  cargo generate-lockfile --offline --quiet --manifest-path "$1/Cargo.toml"
}

run_check() {
  scripts/check-normal-deps.sh "$1/Cargo.toml" "${args[@]}" 2>/dev/null
}

check_error() {
  local expected=$1 output status
  shift
  output=$(scripts/check-normal-deps.sh "$@" 2>/dev/null)
  status=$?
  if [ "$status" -ne 2 ] || [ "$output" != "$expected" ]; then
    echo "$*: expected exit 2 with $expected, got exit $status with $output"
    failed=1
  fi
}

args=(artic xaml-runtime,testing notify log)
heading='The normal dependencies of `artic` hold:'
usage='usage: scripts/check-normal-deps.sh <manifest> <package> <features> <crate>...'
check clean 0 "The normal dependencies of \`artic\` with --features 'xaml-runtime,testing' hold none of: notify log"
check leaks 1 "$heading
log
notify"
check testing-leaks 1 "$heading
notify"
check no-feature 2 "cargo tree failed with status 101"
check_error "cargo tree failed with status 101" "$work/missing/Cargo.toml" "${args[@]}"
check_error "$usage" "$work/missing/Cargo.toml" artic
check_error "$usage" "$work/missing/Cargo.toml" artic xaml-runtime,testing
check_error "$usage" "$work/missing/Cargo.toml" artic xaml-runtime,testing ''
check_error "$usage" "$work/missing/Cargo.toml" artic xaml-runtime,testing notify ''
check_error "$usage" "$work/missing/Cargo.toml" artic xaml-runtime,testing "" notify
check_error "$usage" "$work/missing/Cargo.toml" artic xaml-runtime,testing notify "" log

args=(app '' artic-view-loader artic-xaml-lang notify)
check caller-leaks 1 'The normal dependencies of `app` hold:
artic-view-loader'

exit "$failed"
