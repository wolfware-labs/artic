#!/usr/bin/env bash
# Runs check-fuzz-lock.sh on its fixtures: aligned passes (a root lock with two versions of one
# package passes a fuzz lock using either, and a package only one lock has is ignored), and so do
# the same locks with CRLF line endings, written to a temporary folder here so no checkout can turn
# them back to LF, and a fuzz lock whose `[[patch.unused]]` table holds a mismatched version.
# drifted and source exit 1 naming each package at a version and source the root lock lacks, with
# the ones it has, and a fuzz lock with no package, two locks that share none, a missing file and
# a wrong argument count each exit 2.
set -uo pipefail
cd "$(dirname "$0")/.."
data=scripts/testdata/fuzz-lock
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
registry='registry+https://github.com/rust-lang/crates.io-index'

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
dup 3.0.0 $registry (root has 1.0.0 $registry, 2.0.0 $registry)
shared 1.1.0 $registry (root has 1.0.0 $registry)" "$data/drifted/root.lock" "$data/drifted/fuzz.lock"
check source 1 "The fuzz lock holds packages at versions the root lock lacks:
shared 1.0.0 git+https://example.com/fork#abc (root has 1.0.0 $registry)" \
  "$data/source/root.lock" "$data/source/fuzz.lock"
check none-shared 2 "No package is in both locks" "$data/none-shared/root.lock" "$data/none-shared/fuzz.lock"
check patch-unused 0 "The fuzz lock keeps 2 shared packages at the root lock's versions" \
  "$data/patch-unused/root.lock" "$data/patch-unused/fuzz.lock"
for lock in root fuzz; do
  sed 's/$/\r/' "$data/aligned/$lock.lock" >"$work/$lock.lock"
done
check crlf 0 "The fuzz lock keeps 2 shared packages at the root lock's versions" \
  "$work/root.lock" "$work/fuzz.lock"
check empty 2 "$data/empty/fuzz.lock: no package found" "$data/empty/root.lock" "$data/empty/fuzz.lock"
check empty-root 2 "$data/empty/fuzz.lock: no package found" "$data/empty/fuzz.lock" "$data/aligned/fuzz.lock"
check missing 2 "$data/missing.lock: no such file" "$data/aligned/root.lock" "$data/missing.lock"
check usage 2 "usage: scripts/check-fuzz-lock.sh [<root lock> <fuzz lock>]" "$data/aligned/root.lock"

exit "$failed"
