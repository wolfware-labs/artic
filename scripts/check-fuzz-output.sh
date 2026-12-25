#!/usr/bin/env bash
# Fails when a step that runs `fuzz run` would print that run's output to the job log, which is
# public in a public repository, or would lose the run's failure. It reads every YAML file under
# .github, workflows and composite actions alike (listed as check-cargo-locked.sh lists them), or
# the files given, with yq (mikefarah), aliases expanded. It selects each step whose `run:` text
# holds the words `fuzz run`, split by blanks, tabs or a backslash and a newline, as
# check-cargo-locked.sh reads them, and runs the text under `bash -eo pipefail` in a temporary
# folder that has fuzz/artifacts, with a stub `cargo` first on PATH that records its arguments,
# prints a marker to standard output and to standard error, as libFuzzer writes its crash report
# to standard error, and exits 77. The target is the word after the first `fuzz run` the stub saw.
# The step must exit 77, print exactly one line, starting `::error::<target> failed with exit 77`,
# never the marker, and leave the marker in fuzz/artifacts/<target>.log. A step whose stub saw no
# `fuzz run` is a problem, and so is one whose text holds the words more than once: the stub exits
# at the first run. It prints one line per step, `<file>:<line>: <target>: ok` or the problems,
# exits 1 on any problem, and exits 2 when git or yq fails, no step runs `fuzz run`, or `timeout`
# (GNU coreutils) is missing. Each step runs with no standard input, so it cannot read the list of
# steps, and for at most FUZZ_OUTPUT_TIMEOUT seconds (30 by default); one that runs longer exits
# 124, which is a wrong exit like any other.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
if [ "$#" -gt 0 ]; then
  paths=("$@")
else
  # `:(glob)` keeps `**` meaning any depth whatever GIT_*_PATHSPECS says.
  files=$(git ls-files -- ':(glob).github/**/*.yml' ':(glob).github/**/*.yaml')
  status=$?
  if [ "$status" -ne 0 ]; then
    echo "git ls-files failed with status $status"
    exit 2
  fi
  if [ -z "$files" ]; then
    echo "git ls-files found no YAML file under .github"
    exit 2
  fi
  IFS=$'\n' read -r -d '' -a paths <<<"$files"
fi

# One line per step that runs `fuzz run`: file, line, how many times the words `fuzz run` occur in
# its text and the text in base64. The words may be split by blanks, tabs or a backslash and a
# newline, every spelling check-cargo-locked.sh accepts after it squeezes blanks and joins lines.
runs=$(yq eval --header-preprocess=false --no-doc '
  explode(.) | .. | select(tag == "!!map" and has("run")) | .run | select(tag == "!!str")
  | select(test("fuzz([[:space:]]|\\\\\\\\)+run"))
  | filename + "\t" + (line | tostring) + "\t"
    + ([match("fuzz([[:space:]]|\\\\\\\\)+run"; "g")] | length | tostring) + "\t" + (. | @base64)
' "${paths[@]}")
status=$?
if [ "$status" -ne 0 ]; then
  echo "yq failed with status $status"
  exit 2
fi
if [ -z "$runs" ]; then
  echo "no step that runs \`fuzz run\` in ${paths[*]}"
  exit 2
fi

if ! command -v timeout > /dev/null; then
  echo "needs timeout (GNU coreutils)"
  exit 2
fi
limit=${FUZZ_OUTPUT_TIMEOUT:-30}
marker=FUZZ-INPUT-MARKER
work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"
printf '#!/usr/bin/env bash\necho "$*" >>"$FUZZ_CALLS"\necho %s\necho %s >&2\nexit 77\n' "$marker" "$marker" >"$work/bin/cargo"
chmod +x "$work/bin/cargo"

failed=0
while IFS=$'\t' read -r file line count encoded; do
  text=$(printf '%s' "$encoded" | base64 -d) || exit 2
  problems=()
  if [ "$count" -gt 1 ]; then
    problems+=("more than one \`fuzz run\` in one step")
  fi
  dir="$work/step"
  rm -rf "$dir"
  mkdir -p "$dir/fuzz/artifacts"
  : >"$work/calls"
  printf '%s\n' "$text" >"$work/step.sh"
  (cd "$dir" && PATH="$work/bin:$PATH" FUZZ_SECONDS=1 FUZZ_CALLS="$work/calls" timeout "$limit" bash -eo pipefail "$work/step.sh" </dev/null >"$work/joblog" 2>&1)
  code=$?
  # The target is the word after the first `fuzz run` the step really passed to cargo.
  target=$(sed -n 's/.*fuzz run \([^ ]*\).*/\1/p' "$work/calls" | head -n 1)
  if [ -z "$target" ]; then
    [ "$code" -ne 124 ] || problems+=("exit 124 instead of 77")
    problems+=("the step runs no fuzz run")
    joined=$(printf '; %s' "${problems[@]}")
    echo "$file:$line: (none): ${joined#; }"
    failed=1
    continue
  fi
  joblog=$(cat "$work/joblog")
  [ "$code" -eq 77 ] || problems+=("exit $code instead of 77")
  case "$joblog" in
    *"$marker"*) problems+=("the job log holds the output") ;;
  esac
  if [ "$(printf '%s\n' "$joblog" | wc -l)" -ne 1 ] || [[ $joblog != "::error::$target failed with exit 77"* ]]; then
    problems+=("the job log is not one ::error:: line for $target")
  fi
  if [ ! -f "$dir/fuzz/artifacts/$target.log" ] || ! grep -Fxq "$marker" "$dir/fuzz/artifacts/$target.log"; then
    problems+=("fuzz/artifacts/$target.log does not hold the output")
  fi
  if [ "${#problems[@]}" -eq 0 ]; then
    echo "$file:$line: $target: ok"
  else
    joined=$(printf '; %s' "${problems[@]}")
    echo "$file:$line: $target: ${joined#; }"
    failed=1
  fi
done <<<"$runs"
exit "$failed"
