#!/usr/bin/env bash
# Fails when a step that runs `fuzz run` would print that run's output to the job log, which is
# public in a public repository, or would lose the run's failure. It reads every YAML file under
# .github, workflows and composite actions alike (listed as check-cargo-locked.sh lists them), or
# the files given, with yq (mikefarah), aliases expanded. For each step whose `run:` text holds
# `fuzz run`, with the target taken from the word after `run`, it runs the text under
# `bash -eo pipefail` in a temporary folder that has fuzz/artifacts, with a stub `cargo` first on
# PATH that prints a marker and exits 77. The step must exit 77, print exactly one line, starting
# `::error::<target> failed with exit 77`, never the marker, and leave the marker in
# fuzz/artifacts/<target>.log. A step with more than one `fuzz run` is refused: the stub reads one
# target. It prints one line per step, `<file>:<line>: <target>: ok` or the problems, exits 1 on any
# problem, and exits 2 when git or yq fails or no step runs `fuzz run`.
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

# One line per step that runs `fuzz run`: file, line and the text in base64.
runs=$(yq eval --header-preprocess=false --no-doc '
  explode(.) | .. | select(tag == "!!map" and has("run")) | .run | select(tag == "!!str")
  | select(test("fuzz run"))
  | filename + "\t" + (line | tostring) + "\t" + (. | @base64)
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

marker=FUZZ-INPUT-MARKER
work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"
printf '#!/usr/bin/env bash\necho %s\nexit 77\n' "$marker" >"$work/bin/cargo"
chmod +x "$work/bin/cargo"

failed=0
while IFS=$'\t' read -r file line encoded; do
  text=$(printf '%s' "$encoded" | base64 -d) || exit 2
  target=$(printf '%s\n' "$text" | sed -n 's/.*fuzz run \([A-Za-z0-9_-]*\).*/\1/p' | head -n 1)
  problems=()
  if [ "$(printf '%s\n' "$text" | grep -o 'fuzz run' | wc -l)" -gt 1 ]; then
    problems+=("more than one \`fuzz run\` in one step")
  fi
  dir="$work/step"
  rm -rf "$dir"
  mkdir -p "$dir/fuzz/artifacts"
  printf '%s\n' "$text" >"$work/step.sh"
  (cd "$dir" && PATH="$work/bin:$PATH" FUZZ_SECONDS=1 bash -eo pipefail "$work/step.sh" >"$work/joblog" 2>&1)
  code=$?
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
