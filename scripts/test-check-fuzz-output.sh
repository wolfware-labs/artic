#!/usr/bin/env bash
# Runs check-fuzz-output.sh on its fixtures: quiet.yml (two steps that keep the output out of the
# job log) passes with one ok line each, leaky.yml (one such step and one that prints the output),
# workflow-leaky.yml (a workflow job step that does), spaced.yml (blanks between `fuzz` and `run`)
# and continued.yml (a backslash and newline between them) exit 1 naming only the leaky step, with
# its file, line and target, and lost.yml (a step that swallows the failure) exits 1.
# spaced-quiet.yml (blanks and a tab, with the quiet form) passes, so the target comes from what
# cargo was given. two-runs.yml and two-runs-continued.yml (a second run in one step) and
# no-run.yml (a selected step that never calls cargo) exit 1. stdin.yml (a step that reads its
# standard input) must not hide the steps after it, and slow.yml exits 1 with exit 124 when
# FUZZ_OUTPUT_TIMEOUT is 1. stdout-only.yml (a redirect of standard output alone, so the crash
# report on standard error reaches the log) exits 1. none.yml (no `fuzz run` step) exits 2. Run with
# no arguments on the real workflows and actions, it passes and finds at least three steps. Needs
# mikefarah yq.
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

# The problems of a step that prints its output to the job log instead of the file.
leaks() {
  echo "the job log holds the output; the job log is not one ::error:: line for $1; fuzz/artifacts/$1.log does not hold the output"
}

check quiet 0 "$data/quiet.yml:8: xaml_parse: ok
$data/quiet.yml:11: xaml_load: ok" "$data/quiet.yml"
check leaky 1 "$data/leaky.yml:8: xaml_parse: ok
$data/leaky.yml:11: xaml_load: $(leaks xaml_load)" "$data/leaky.yml"
check workflow-leaky 1 "$data/workflow-leaky.yml:8: xaml_parse: $(leaks xaml_parse)" "$data/workflow-leaky.yml"
check lost 1 "$data/lost.yml:8: xaml_parse: exit 0 instead of 77" "$data/lost.yml"
check spaced 1 "$data/spaced.yml:8: xaml_parse: $(leaks xaml_parse)" "$data/spaced.yml"
check continued 1 "$data/continued.yml:8: xaml_load: $(leaks xaml_load)" "$data/continued.yml"
check spaced-quiet 0 "$data/spaced-quiet.yml:8: xaml_parse: ok" "$data/spaced-quiet.yml"
check two-runs 1 "$data/two-runs.yml:8: xaml_parse: more than one \`fuzz run\` in one step" "$data/two-runs.yml"
check two-runs-continued 1 "$data/two-runs-continued.yml:8: xaml_parse: more than one \`fuzz run\` in one step" "$data/two-runs-continued.yml"
check no-run 1 "$data/no-run.yml:8: (none): the step runs no fuzz run" "$data/no-run.yml"
check stdin 1 "$data/stdin.yml:8: xaml_parse: ok
$data/stdin.yml:13: xaml_load: $(leaks xaml_load)" "$data/stdin.yml"
FUZZ_OUTPUT_TIMEOUT=1 check slow 1 "$data/slow.yml:8: (none): exit 124 instead of 77; the step runs no fuzz run" "$data/slow.yml"
check stdout-only 1 "$data/stdout-only.yml:8: xaml_parse: the job log holds the output; the job log is not one ::error:: line for xaml_parse" "$data/stdout-only.yml"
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
