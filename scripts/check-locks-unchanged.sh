#!/usr/bin/env bash
# Compare Cargo.lock files with the index after a job's cargo calls. Report modified, deleted
# and new locks outside ignored folders. Exit 1 on differences, 2 when the check cannot run.
# The baseline is the index that actions/checkout writes. A pass does not prove that no call
# resolved: an unlocked call against a fresh lock leaves it unchanged, `cargo install` resolves
# outside the checkout, a lock in an ignored folder or outside the checkout is not read, and a
# later `git add` or `git checkout` of a lock hides a rewrite.
set -uo pipefail
if [ "$#" -gt 1 ]; then
  echo 'usage: scripts/check-locks-unchanged.sh [<repository>]'
  exit 2
fi
folder=${1-"$(dirname "$0")/.."}
if ! root=$(git -C "$folder" rev-parse --show-toplevel 2>/dev/null); then
  echo "check-locks-unchanged: $folder is not a git repository"
  exit 2
fi
cd "$root" || exit 2

locks() {
  git "$@" -- ':(top,glob)**/Cargo.lock'
  local status=$?
  if [ "$status" -ne 0 ]; then
    echo "check-locks-unchanged: git $1 failed with status $status" >&2
    exit 2
  fi
}

changed=$(locks diff --name-status) || exit 2
added=$(locks ls-files --others --exclude-standard) || exit 2
if [ -z "$changed" ] && [ -z "$added" ]; then
  exit 0
fi

echo 'These lock files differ from the checkout, so a cargo call in this job resolved without `--locked`:'
if [ -n "$changed" ]; then
  while IFS=$'\t' read -r status file; do
    if [ "$status" = D ]; then
      printf '%s: deleted\n' "$file"
    else
      printf '%s: modified\n' "$file"
    fi
  done <<< "$changed"
fi
if [ -n "$added" ]; then
  while IFS= read -r file; do
    printf '%s: new\n' "$file"
  done <<< "$added"
fi
exit 1
