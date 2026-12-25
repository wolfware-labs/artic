#!/usr/bin/env bash
# Runs check-fuzz-output.sh on its fixtures: quiet.yml (two steps that keep the output out of the
# job log) passes with one ok line each, leaky.yml (one such step and one that prints the output)
# and workflow-leaky.yml (a workflow job step that does) exit 1 naming only the leaky step, with its
# file, line and target, lost.yml (a step that swallows the failure) exits 1, and none.yml (no
# `fuzz run` step) exits 2. Run with no arguments on the real workflows and actions, it passes and
# finds at least three steps. Needs mikefarah yq.
set -uo pipefail
cd "$(dirname "$0")/.."
data=scripts/testdata/fuzz-output
failed=0

# Runs the check on arguments, then compares its exit status and its whole output with the expected
# ones.
check() {
  local name=$1 expected_status=$2 expected_output=$3 output status
  shift 3
  output=$(scripts/check-fuzz-output.sh "$@" 2>&1)
  status=$?
  if [ "$status" -ne "$expected_status" ] || [ "$output" != "$expected_output" ]; then
    echo "$name: expected exit $expected_status with:"
    echo "$expected_output"
    echo "got exit $status with:"
    echo "$output"
    failed=1
  fi
}

check quiet 0 "$data/quiet.yml:8: xaml_parse: ok
$data/quiet.yml:11: xaml_load: ok" "$data/quiet.yml"
check leaky 1 "$data/leaky.yml:8: xaml_parse: ok
$data/leaky.yml:11: xaml_load: the job log holds the output; the job log is not one ::error:: line for xaml_load; fuzz/artifacts/xaml_load.log does not hold the output" "$data/leaky.yml"
check workflow-leaky 1 "$data/workflow-leaky.yml:8: xaml_parse: the job log holds the output; the job log is not one ::error:: line for xaml_parse; fuzz/artifacts/xaml_parse.log does not hold the output" "$data/workflow-leaky.yml"
check lost 1 "$data/lost.yml:8: xaml_parse: exit 0 instead of 77" "$data/lost.yml"
check none 2 "no step that runs \`fuzz run\` in $data/none.yml" "$data/none.yml"

output=$(scripts/check-fuzz-output.sh 2>&1)
status=$?
steps=$(printf '%s\n' "$output" | grep -c ': ok$')
lines=$(printf '%s\n' "$output" | wc -l)
if [ "$status" -ne 0 ] || [ "$steps" -lt 3 ] || [ "$steps" -ne "$lines" ]; then
  echo "the real workflows: expected exit 0 and at least three ok lines, got exit $status with:"
  echo "$output"
  failed=1
fi

exit "$failed"
