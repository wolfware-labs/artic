#!/usr/bin/env bash
# Runs check-fuzz-workflows.sh on its fixtures, each folder standing in for `.github` and holding a
# fuzz action with the exec run line: clean (which also holds a `!cancelled()` step and a line
# naming the script's test) passes with one ok line, and every other case exits 1 naming the file,
# the line and the reason: run-text, artifacts-path and prefix (one file each with `fuzz run`,
# `fuzz/artifacts` and `artifact_prefix`), continued (the two words of a fuzz run on two joined
# lines), always-action, always-workflow, always-case and always-blank (an `always()` in the action,
# in a workflow that names it, and in other spellings), cancelled-workflow, double-bang, bang-blank
# and cancelled-case (a `cancelled()` without exactly one leading `!`), prefixed-action (a workflow
# that names the action with a prefix), no-exec (the action's run line without `exec`), direct-call
# (a workflow that calls the script) no-action (no fuzz action file) and long-late (a workflow of
# thousands of lines that names the action early and holds `always()` late, checked 20 times, since
# a pipe that closes early must not hide the file). Run with no arguments on the real `.github`, it
# passes.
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

ok="ok: no fuzz run, fuzz output path or artifact prefix in the workflow files, no always() or bare cancelled() around the fuzz action, and the fuzz step runs the script with exec"
run_reason="fuzz run outside scripts/fuzz-ci.sh"
call_reason="scripts/fuzz-ci.sh is named other than by the action's exec run line"
action_reason="the fuzz action is missing or does not hold exactly one run line that execs scripts/fuzz-ci.sh"
always_reason="always() in the fuzz action or a workflow that uses it"
cancelled_reason="cancelled() without exactly one leading ! in the fuzz action or a workflow that uses it"
w=workflows/ci.yml

check clean 0 "$ok" "$data/clean"
check run-text 1 "$data/run-text/$w:7: $run_reason" "$data/run-text"
check artifacts-path 1 "$data/artifacts-path/$w:7: fuzz/artifacts outside scripts/fuzz-ci.sh" "$data/artifacts-path"
check prefix 1 "$data/prefix/$w:7: artifact_prefix outside scripts/fuzz-ci.sh" "$data/prefix"
check continued 1 "$data/continued/$w:8: $run_reason" "$data/continued"
check always-action 1 "$data/always-action/actions/fuzz/action.yml:6: $always_reason" "$data/always-action"
check always-workflow 1 "$data/always-workflow/$w:11: $always_reason" "$data/always-workflow"
check cancelled-workflow 1 "$data/cancelled-workflow/$w:11: $cancelled_reason" "$data/cancelled-workflow"
check double-bang 1 "$data/double-bang/$w:11: $cancelled_reason" "$data/double-bang"
check bang-blank 1 "$data/bang-blank/$w:11: $cancelled_reason" "$data/bang-blank"
check cancelled-case 1 "$data/cancelled-case/$w:11: $cancelled_reason" "$data/cancelled-case"
check always-case 1 "$data/always-case/$w:11: $always_reason" "$data/always-case"
check always-blank 1 "$data/always-blank/$w:11: $always_reason" "$data/always-blank"
check prefixed-action 1 "$data/prefixed-action/$w:11: $always_reason" "$data/prefixed-action"
check no-exec 1 "$data/no-exec/actions/fuzz/action.yml:8: $call_reason
$data/no-exec/actions/fuzz/action.yml: $action_reason" "$data/no-exec"
check direct-call 1 "$data/direct-call/$w:8: $call_reason
$data/direct-call/$w:10: $always_reason" "$data/direct-call"
for _ in $(seq 20); do
  check long-late 1 "$data/long-late/$w:3511: $always_reason" "$data/long-late"
done
check no-action 1 "$data/no-action/actions/fuzz/action.yml: $action_reason" "$data/no-action"

output=$(scripts/check-fuzz-workflows.sh 2>&1)
status=$?
if [ "$status" -ne 0 ] || [ "$output" != "$ok" ]; then
  echo "the real .github: expected exit 0 with the ok line, got exit $status with:"
  echo "$output"
  failed=1
fi

exit "$failed"
