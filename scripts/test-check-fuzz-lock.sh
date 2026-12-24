#!/usr/bin/env bash
# Runs check-fuzz-lock.sh on its fixtures: aligned passes (a root lock with two versions of one
# package passes a fuzz lock using either, and a package only one lock has is ignored), drifted
# exits 1 naming each package at a version the root lock lacks with the versions it has, and a
# fuzz lock with no package, a missing file and a wrong argument count each exit 2.
set -uo pipefail
cd "$(dirname "$0")/.."
data=scripts/testdata/fuzz-lock
failed=0

# Runs the check on arguments, then compares its exit status and its whole output with the
# expected ones.
check() {
  local name=$1 expected_status=$2 expected_output=$3 output status
  shift 3
  output=$(scripts/check-fuzz-lock.sh "$@" 2>&1)
  status=$?
  if [ "$status" -ne "$expected_status" ] || [ "$output" != "$expected_output" ]; then
    echo "$name: expected exit $expected_status with:"
    echo "$expected_output"
    echo "got exit $status with:"
    echo "$output"
    failed=1
  fi
}

check aligned 0 "The fuzz lock keeps 2 shared packages at the root lock's versions" \
  "$data/aligned/root.lock" "$data/aligned/fuzz.lock"
check drifted 1 "The fuzz lock holds packages at versions the root lock lacks:
dup 3.0.0 (root has 1.0.0, 2.0.0)
shared 1.1.0 (root has 1.0.0)" "$data/drifted/root.lock" "$data/drifted/fuzz.lock"
check empty 2 "$data/empty/fuzz.lock: no package found" "$data/empty/root.lock" "$data/empty/fuzz.lock"
check empty-root 2 "$data/empty/fuzz.lock: no package found" "$data/empty/fuzz.lock" "$data/aligned/fuzz.lock"
check missing 2 "$data/missing.lock: no such file" "$data/aligned/root.lock" "$data/missing.lock"
check usage 2 "usage: scripts/check-fuzz-lock.sh [<root lock> <fuzz lock>]" "$data/aligned/root.lock"

exit "$failed"
