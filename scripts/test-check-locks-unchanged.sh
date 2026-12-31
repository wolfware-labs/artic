#!/usr/bin/env bash
# Catch a stale lock rewritten by cargo directly, through a script or in a nested workspace,
# and a new or deleted lock. A fresh lock, a rejected --locked call and an ignored copy pass.
# A folder outside a repository and extra arguments must fail with exit 2.
set -uo pipefail
source "$(dirname "$0")/fixture-case.sh"
cd "$(dirname "$0")/.." || exit 2
data=scripts/testdata/locks-unchanged
work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT
failed=0
heading='These lock files differ from the checkout, so a cargo call in this job resolved without `--locked`:'

prepare_case() {
  find "$1" -name 'Cargo.lock.in' -exec sh -c 'for file; do mv "$file" "${file%.in}" || exit; done' _ {} + &&
    git -C "$1" init -q && git -C "$1" add .
}

run_check() {
  local expected=0 status
  if [ "${1##*/}" = locked-call ]; then
    expected=101
  fi
  (cd "$1" && bash job.sh) >/dev/null 2>&1
  status=$?
  if [ "$status" -ne "$expected" ]; then
    echo "job.sh: expected exit $expected, got exit $status"
    return 2
  fi
  scripts/check-locks-unchanged.sh "$1"
}

check_error() {
  local expected=$1 output status
  shift
  output=$(scripts/check-locks-unchanged.sh "$@" 2>/dev/null)
  status=$?
  if [ "$status" -ne 2 ] || [ "$output" != "$expected" ]; then
    echo "$*: expected exit 2 with $expected, got exit $status with $output"
    failed=1
  fi
}

# A repository whose index is garbage: git diff fails, so the script must stop with exit 2 and
# name the status. Its message goes to stderr, which check_error discards.
check_git_failure() {
  local dir=$work/garbage-index output status
  if ! { cp -R "$data/fresh" "$dir" &&
    find "$dir" -name 'Cargo.toml.in' -exec sh -c 'for file; do mv "$file" "${file%.in}" || exit; done' _ {} + &&
    prepare_case "$dir" && echo garbage >"$dir/.git/index"; }; then
    echo "garbage-index: setting up its fixture failed"
    failed=1
    return
  fi
  output=$(scripts/check-locks-unchanged.sh "$dir" 2>"$work/garbage-index.err")
  status=$?
  if [ "$status" -ne 2 ] || [ -n "$output" ] ||
    ! grep -qxF 'check-locks-unchanged: git diff failed with status 128' "$work/garbage-index.err"; then
    echo "garbage-index: expected exit 2, an empty stdout and the git diff failure on stderr, got exit $status with [$output]"
    failed=1
  fi
}

# A folder inside the repository: a lock created under it is reported by its path from the top.
check_subfolder() {
  local dir=$work/subfolder output status
  if ! { cp -R "$data/fresh" "$dir" &&
    find "$dir" -name 'Cargo.toml.in' -exec sh -c 'for file; do mv "$file" "${file%.in}" || exit; done' _ {} + &&
    prepare_case "$dir" && mkdir "$dir/sub" && : >"$dir/sub/Cargo.lock"; }; then
    echo "subfolder: setting up its fixture failed"
    failed=1
    return
  fi
  output=$(scripts/check-locks-unchanged.sh "$dir/sub")
  status=$?
  if [ "$status" -ne 1 ] || [ "$output" != "$heading
sub/Cargo.lock: new" ]; then
    echo "subfolder: expected exit 1 with sub/Cargo.lock: new, got exit $status with:"
    echo "$output"
    failed=1
  fi
}

check fresh 0 ''
check unlocked-call 1 "$heading
Cargo.lock: modified"
check script-call 1 "$heading
Cargo.lock: modified"
check nested 1 "$heading
fuzz/Cargo.lock: modified"
check locked-call 0 ''
check new-lock 1 "$heading
Cargo.lock: new"
check deleted 1 "$heading
Cargo.lock: deleted"
check ignored 0 ''
mkdir "$work/empty" || exit 2
check_error "check-locks-unchanged: $work/empty is not a git repository" "$work/empty"
check_git_failure
check_subfolder
check_error 'usage: scripts/check-locks-unchanged.sh [<repository>]' "$work" extra

exit "$failed"
