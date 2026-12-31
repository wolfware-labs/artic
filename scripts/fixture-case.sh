#!/usr/bin/env bash
# Sourced by the scripts/test-check-*.sh that run a check on fixtures, each a folder of the
# sourcing script's `data` copied into a folder of its own under `work` (manifests are kept as
# Cargo.toml.in, so no tool takes them for packages, and renamed on the copy).
#
# The sourcing script sets `data`, `work` and `failed=0`, defines
#   prepare_case DIR   to make the copy in DIR ready for the check (a repository, a lockfile), and
#   run_check DIR      to run the check on it, printing what it prints and exiting as it exits,
# and calls `check CASE EXPECTED_STATUS EXPECTED_OUTPUT` for each fixture. `copy_case CASE DIR`
# makes the copy in DIR (the fixture, its manifests renamed, then prepare_case) and returns the
# status of those steps; `check` uses it, and so can a test that needs a copy of its own. `check`
# sets `failed` when the copy can't be made ready, since a check run on nothing passes, or when
# the exit status or the output differ.

copy_case() {
  local case=$1 dir=$2
  cp -R "$data/$case" "$dir" &&
    find "$dir" -name 'Cargo.toml.in' -exec sh -c 'for file; do mv "$file" "${file%.in}" || exit; done' _ {} + &&
    prepare_case "$dir"
}

check() {
  local case=$1 expected_status=$2 expected=$3
  local dir="$work/$case"
  if ! copy_case "$case" "$dir"; then
    echo "$case: setting up its fixture failed"
    failed=1
    return
  fi
  local output status
  output=$(run_check "$dir")
  status=$?
  if [ "$status" -ne "$expected_status" ] || [ "$output" != "$expected" ]; then
    echo "$case: expected exit $expected_status with:"
    echo "$expected"
    echo "got exit $status with:"
    echo "$output"
    failed=1
  fi
}
