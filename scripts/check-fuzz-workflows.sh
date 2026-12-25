#!/usr/bin/env bash
# Keeps the fuzz output inside scripts/fuzz-ci.sh. Usage: scripts/check-fuzz-workflows.sh
# [<folder>], with `.github` as the folder by default, listed with `git ls-files`; a folder given is
# listed with `find`, so a fixture folder can stand in for `.github`. It fails, naming
# `<file>:<line>`, for any line of any file under the folder that holds `fuzz`, a blank or a
# backslash, and `run` (the words of a fuzz run), `fuzz/artifacts` or `artifact_prefix`, since those
# belong in the script and nowhere else. It also fails for any `always()`, and any `cancelled()`
# without a leading `!`, in a file under `<folder>/actions/fuzz/` or in a workflow file that names
# `./.github/actions/fuzz`: such a step would run after a failed or cancelled fuzz step and find
# what the script deletes or keeps. It exits 1 on any finding, 2 when git or find fails or lists no
# file, and 0 otherwise, with one ok line.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
folder=${1:-.github}
if [ "$#" -gt 0 ]; then
  files=$(find "$folder" -type f | sort)
  status=$?
else
  files=$(git ls-files -- "$folder")
  status=$?
fi
if [ "$status" -ne 0 ]; then
  echo "listing the files of $folder failed with status $status"
  exit 2
fi
if [ -z "$files" ]; then
  echo "no file under $folder"
  exit 2
fi

findings=()
while IFS= read -r file; do
  while IFS=: read -r line _; do
    [ -z "$line" ] || findings+=("$file:$line: fuzz run outside scripts/fuzz-ci.sh")
  done < <(grep -nE 'fuzz([[:space:]]|\\)+run' "$file")
  while IFS=: read -r line _; do
    [ -z "$line" ] || findings+=("$file:$line: fuzz/artifacts outside scripts/fuzz-ci.sh")
  done < <(grep -nF 'fuzz/artifacts' "$file")
  while IFS=: read -r line _; do
    [ -z "$line" ] || findings+=("$file:$line: artifact_prefix outside scripts/fuzz-ci.sh")
  done < <(grep -nF 'artifact_prefix' "$file")
  case "$file" in
    "$folder"/actions/fuzz/*) uses_fuzz=1 ;;
    *) grep -qF './.github/actions/fuzz' "$file" && uses_fuzz=1 || uses_fuzz=0 ;;
  esac
  [ "$uses_fuzz" = 1 ] || continue
  while IFS=: read -r line _; do
    [ -z "$line" ] || findings+=("$file:$line: always() in the fuzz action or a workflow that uses it")
  done < <(grep -nF 'always()' "$file")
  while IFS=: read -r line _; do
    [ -z "$line" ] || findings+=("$file:$line: cancelled() without a leading ! in the fuzz action or a workflow that uses it")
  done < <(grep -nE '(^|[^!])cancelled\(\)' "$file")
done <<<"$files"

if [ "${#findings[@]}" -gt 0 ]; then
  printf '%s\n' "${findings[@]}"
  exit 1
fi
echo "ok: no fuzz run, fuzz output path or artifact prefix in the workflow files, and no always() or bare cancelled() around the fuzz action"
