#!/usr/bin/env bash
# Runs check-fuzz-workflows.sh on its fixtures, each folder standing in for `.github`: clean (which
# also holds a `!cancelled()` step) passes with one ok line, and run-text, artifacts-path and prefix
# (one file each with `fuzz run`, `fuzz/artifacts` and `artifact_prefix`), always-action (an
# `always()` in the fuzz action), always-workflow (one in a workflow that names the action) and
# cancelled-workflow (a `cancelled()` without its `!`) exit 1 naming the file, the line and the
# reason. Run with no arguments on the real `.github`, it passes.
set -uo pipefail
cd "$(dirname "$0")/.."
data=scripts/testdata/fuzz-workflows
failed=0

# Runs the check on a folder, then compares its exit status and its whole output with the expected
# ones.
check() {
  local name=$1 expected_status=$2 expected_output=$3 output status
  shift 3
  output=$(scripts/check-fuzz-workflows.sh "$@" 2>&1)
  status=$?
  if [ "$status" -ne "$expected_status" ] || [ "$output" != "$expected_output" ]; then
    echo "$name: expected exit $expected_status with:"
    echo "$expected_output"
    echo "got exit $status with:"
    echo "$output"
    failed=1
  fi
}

ok="ok: no fuzz run, fuzz output path or artifact prefix in the workflow files, and no always() or bare cancelled() around the fuzz action"
check clean 0 "$ok" "$data/clean"
check run-text 1 "$data/run-text/workflows/ci.yml:7: fuzz run outside scripts/fuzz-ci.sh" "$data/run-text"
check artifacts-path 1 "$data/artifacts-path/workflows/ci.yml:7: fuzz/artifacts outside scripts/fuzz-ci.sh" "$data/artifacts-path"
check prefix 1 "$data/prefix/workflows/ci.yml:7: artifact_prefix outside scripts/fuzz-ci.sh" "$data/prefix"
check always-action 1 "$data/always-action/actions/fuzz/action.yml:6: always() in the fuzz action or a workflow that uses it" "$data/always-action"
check always-workflow 1 "$data/always-workflow/workflows/ci.yml:11: always() in the fuzz action or a workflow that uses it" "$data/always-workflow"
check cancelled-workflow 1 "$data/cancelled-workflow/workflows/ci.yml:11: cancelled() without a leading ! in the fuzz action or a workflow that uses it" "$data/cancelled-workflow"

output=$(scripts/check-fuzz-workflows.sh 2>&1)
status=$?
if [ "$status" -ne 0 ] || [ "$output" != "$ok" ]; then
  echo "the real .github: expected exit 0 with the ok line, got exit $status with:"
  echo "$output"
  failed=1
fi

exit "$failed"
