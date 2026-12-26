#!/usr/bin/env bash
# Keeps the fuzz output inside scripts/fuzz-ci.sh. Usage: scripts/check-fuzz-workflows.sh
# [<folder>], with `.github` as the folder by default, listed with `git ls-files`; a folder given is
# listed with `find`, so a fixture folder can stand in for `.github`. Every file under the folder is
# read with each line that ends in a backslash joined to the next, and a finding names the line
# where the joined text starts. It fails for any line that holds `fuzz`, a blank or a backslash, and
# `run` (the words of a fuzz run), `fuzz/artifacts` or `artifact_prefix`, since those belong in the
# script and nowhere else. A file uses the fuzz action when it is under `<folder>/actions/fuzz/`,
# names `.github/actions/fuzz` with any prefix, or names `scripts/fuzz-ci.sh` anywhere, comments
# included. In such a file it fails for any `always(` and any `cancelled(` that does not follow
# exactly one `!` directly, in any letter case and with blanks before the parenthesis, since such a
# step would run after a failed or cancelled fuzz step and find what the script deletes or keeps. In
# every file, each non-comment line that names `scripts/fuzz-ci.sh`, with a name boundary before it
# so `scripts/test-fuzz-ci.sh` is not it, must be exactly `run: exec scripts/fuzz-ci.sh
# "$FUZZ_SECONDS" "$FUZZ_DEADLINE"`, and `<folder>/actions/fuzz/action.yml` must exist and hold
# exactly one such line, so the script is the step's own process and its traps run on a cancel or a
# timeout. It exits 1 on any finding, 2 when git or find fails or lists no file, and 0 otherwise,
# with one ok line. It does not catch a fuzz run built from variables, quotes or eval, fuzzing in
# another script that the workflows call, a workflow in another repository that uses the action, or
# other spellings of an expression.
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

# The name of the script, with a boundary before it: not preceded by a letter, a digit, `_` or `-`.
name='(^|[^[:alnum:]_-])fuzz-ci\.sh'
exec_line='^[[:space:]]*run: exec scripts/fuzz-ci\.sh "\$FUZZ_SECONDS" "\$FUZZ_DEADLINE"[[:space:]]*$'
action="$folder/actions/fuzz/action.yml"

# Prints the lines of the file `$1` as `<line>\t<text>`, each line that ends in a backslash joined
# to the next with a blank, numbered by the line where the joined text starts.
joined() {
  awk '{
    if (!open) start = FNR
    t = $0
    if (t ~ /\\$/) { sub(/\\$/, "", t); buf = buf t " "; open = 1; next }
    print start "\t" buf t
    buf = ""; open = 0
  } END { if (open) print start "\t" buf }' "$1"
}

# Adds a finding `$3` for each line number that `grep` `$2` prints from the joined text `$1`, in any
# letter case when `$4` is `-i`.
add() {
  local text=$1 pattern=$2 reason=$3 line
  while IFS=$'\t' read -r line _; do
    [ -z "$line" ] || findings+=("$file:$line: $reason")
  done < <(printf '%s\n' "$text" | grep ${4:+"$4"} -E "$pattern" || true)
}

findings=()
exec_count=0
while IFS= read -r file; do
  text=$(joined "$file")
  add "$text" $'\t.*fuzz([[:space:]]|\\\\)+run' "fuzz run outside scripts/fuzz-ci.sh"
  add "$text" $'\t.*fuzz/artifacts' "fuzz/artifacts outside scripts/fuzz-ci.sh"
  add "$text" $'\t.*artifact_prefix' "artifact_prefix outside scripts/fuzz-ci.sh"
  code=$(printf '%s\n' "$text" | grep -vE $'\t[[:space:]]*#' || true)
  while IFS=$'\t' read -r line body; do
    [ -n "$line" ] || continue
    if printf '%s' "$body" | grep -qE "$name" && ! printf '%s' "$body" | grep -qE "$exec_line"; then
      findings+=("$file:$line: scripts/fuzz-ci.sh is named other than by the action's exec run line")
    fi
    if [ "$file" = "$action" ] && printf '%s' "$body" | grep -qE "$exec_line"; then
      exec_count=$((exec_count + 1))
    fi
  done <<<"$code"
  case "$file" in
    "$folder"/actions/fuzz/*) uses_fuzz=1 ;;
    *)
      if printf '%s\n' "$text" | grep -qE '\.github/actions/fuzz|fuzz-ci\.sh' ; then uses_fuzz=1; else uses_fuzz=0; fi
      ;;
  esac
  [ "$uses_fuzz" = 1 ] || continue
  add "$text" $'\t.*always[[:space:]]*\\(' "always() in the fuzz action or a workflow that uses it" -i
  add "$text" $'\t(.*[^!])?cancelled[[:space:]]*\\(|\t.*!!+[[:space:]]*cancelled[[:space:]]*\\(' "cancelled() without exactly one leading ! in the fuzz action or a workflow that uses it" -i
done <<<"$files"

if [ "$exec_count" -ne 1 ]; then
  findings+=("$action: the fuzz action is missing or does not hold exactly one run line that execs scripts/fuzz-ci.sh")
fi
if [ "${#findings[@]}" -gt 0 ]; then
  printf '%s\n' "${findings[@]}"
  exit 1
fi
echo "ok: no fuzz run, fuzz output path or artifact prefix in the workflow files, no always() or bare cancelled() around the fuzz action, and the fuzz step runs the script with exec"
