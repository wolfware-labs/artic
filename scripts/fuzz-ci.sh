#!/usr/bin/env bash
# Runs the three fuzz targets in CI and owns their output from start to finish, since the log and
# the artifacts of a public repository's run are public. Usage: scripts/fuzz-ci.sh <seconds>
# <deadline>, run from the checkout root: `seconds` is how long each target fuzzes, and `deadline`
# is the number of seconds, counted from the start of the script, within which it must finish. It
# checks the fuzz lock first (the deadline bounds that check too), fails closed before any fuzzing
# when .github/actions/fuzz/recipients.txt holds no `age1` line or age cannot encrypt to it, starts
# clean by deleting fuzz/artifacts and $RUNNER_TEMP/fuzz-upload, builds, and runs the targets, each
# writing its output to fuzz/artifacts/<target>.log. The lock check runs in the foreground, under
# `timeout` with the time left before the deadline, before the traps, when no plaintext exists yet,
# and a check that stalls or fails prints one error line and exits 1. Every cargo call after it runs
# in the background, under `timeout`, and is waited on, so a TERM or INT reaches the trap while the
# child runs: the trap stops the child with TERM, counts the interrupted run as failed and exits 143
# or 130. Before each call the time left before the deadline, less a tenth of it, caps the call, and
# a run cut by it, or skipped for want of time, counts as failed with exit 124. The EXIT trap, when
# a run failed, packs fuzz/artifacts, encrypts the archive with `age -R` to the recipients file
# alone, checks that $RUNNER_TEMP/fuzz-upload holds only the encrypted file and writes
# `encrypted=true` to $GITHUB_OUTPUT, and in every case deletes fuzz/artifacts and the plaintext
# archive. It leaves fuzz/corpus alone. Exit codes: 0 when every run passed, 1 when anything failed,
# 2 on a usage error or when RUNNER_TEMP or GITHUB_OUTPUT is unset, 130 and 143 for INT and TERM.
# The log gets only the build's output and `::error::` lines that name a target and an exit code, or
# say why the inputs were not kept, and never an input or a run's output. cargo-fuzz writes a copy
# of a crashing input to a temp file under TMPDIR while it prints the input, and a killed run leaves
# it behind, so the script gives the build and the runs a temp folder of its own,
# $RUNNER_TEMP/fuzz-tmp, deleted at the start and by cleanup. Residuals: a SIGKILL before the trap,
# and fuzzing started some other way. The script holds no call that needs privileges.
set -uo pipefail
seconds=${1:-}
deadline=${2:-}
if [ "$#" -ne 2 ] || [[ ! $seconds =~ ^[0-9]+$ ]] || [[ ! $deadline =~ ^[0-9]+$ ]] ||
  [ -z "${RUNNER_TEMP:-}" ] || [ -z "${GITHUB_OUTPUT:-}" ]; then
  echo "usage: scripts/fuzz-ci.sh <seconds> <deadline>, with RUNNER_TEMP and GITHUB_OUTPUT set"
  exit 2
fi
SECONDS=0
margin=$((deadline / 10))
recipients=.github/actions/fuzz/recipients.txt
upload="$RUNNER_TEMP/fuzz-upload"
archive="$RUNNER_TEMP/fuzz-artifacts.tar.gz"
tmp="$RUNNER_TEMP/fuzz-tmp"
nightly=+nightly-2026-10-01

# Prints one error line that says why, and exits 1.
die() {
  echo "::error::$1"
  exit 1
}

# Prints the seconds left before the deadline, less its margin, for the next call.
time_left() {
  echo $((deadline - SECONDS - margin))
}

left=$(time_left)
if [ "$left" -lt 1 ]; then
  die "the fuzz lock check did not finish before the deadline"
fi
timeout "$left" cargo metadata --locked --format-version 1 --manifest-path fuzz/Cargo.toml >/dev/null 2>&1
code=$?
if [ "$code" -eq 124 ]; then
  die "the fuzz lock check did not finish before the deadline"
elif [ "$code" -ne 0 ]; then
  die "the fuzz lock is not up to date"
fi
if [ ! -f "$recipients" ] || ! grep -q '^age1' "$recipients"; then
  die "$recipients holds no age public key"
fi
command -v age >/dev/null || die "age is not installed"
age -R "$recipients" -o /dev/null </dev/null >/dev/null 2>&1 || die "age cannot encrypt to $recipients"

rm -rf fuzz/artifacts "$upload" "$tmp"
mkdir -p "$tmp"
export TMPDIR=$tmp
mkdir -p fuzz/corpus/xaml_parse fuzz/corpus/xaml_markup fuzz/corpus/xaml_load fuzz/artifacts

failed=0
run_failed=0
child=
current=

# Encrypts what the failed runs left and tells the workflow, or says why the inputs were not kept.
encrypt() {
  local out="$upload/fuzz-artifacts.tar.gz.age"
  if ! tar -czf "$archive" -C fuzz artifacts; then
    echo "::error::the crashing inputs were not kept: the archive could not be made"
    return 1
  fi
  mkdir -p "$upload" || {
    echo "::error::the crashing inputs were not kept: the upload folder could not be made"
    return 1
  }
  if ! age -R .github/actions/fuzz/recipients.txt -o "$out" "$archive"; then
    rm -f "$out"
    echo "::error::the crashing inputs were not kept: age could not encrypt"
    return 1
  fi
  if [ "$(ls -A "$upload")" != fuzz-artifacts.tar.gz.age ]; then
    rm -f "$out"
    echo "::error::the crashing inputs were not kept: the upload folder holds more than the encrypted file"
    return 1
  fi
  echo encrypted=true >>"$GITHUB_OUTPUT"
}

# The EXIT trap: encrypts when a run failed, and in every case deletes the plaintext.
cleanup() {
  local rc=$?
  trap '' TERM INT
  if [ "$run_failed" = 1 ] && ! encrypt; then
    [ "$rc" -ne 0 ] || rc=1
  fi
  rm -rf fuzz/artifacts "$tmp"
  rm -f "$archive"
  exit "$rc"
}

# The TERM and INT trap: stops the running child with TERM, counts the interrupted call as failed
# and exits with `$1`, which runs the EXIT trap.
interrupted() {
  if [ -n "$child" ]; then
    kill -TERM "$child" 2>/dev/null
    wait "$child" 2>/dev/null
  fi
  echo "::error::$current failed with exit $1"
  failed=1
  [ "$current" = build ] || run_failed=1
  exit "$1"
}

trap cleanup EXIT
trap 'interrupted 143' TERM
trap 'interrupted 130' INT

# Runs `cargo` with the arguments after `$2` in the background under `timeout`, waits for it, and
# leaves its exit code in `code`. `$1` names the call and `$2` is the log that takes its output, or
# empty to leave the output in the job log. A call with no time left is skipped with exit 124.
cargo_call() {
  local name=$1 log=$2 left
  shift 2
  left=$(time_left)
  current=$name
  if [ "$left" -lt 1 ]; then
    code=124
    return
  fi
  if [ -n "$log" ]; then
    timeout "$left" cargo "$@" >"$log" 2>&1 &
  else
    timeout "$left" cargo "$@" &
  fi
  child=$!
  wait "$child"
  code=$?
  child=
}

# Fuzzes the target `$1` on the corpus and seeds that follow, with the limits of CI.
fuzz_target() {
  local target=$1
  shift
  cargo_call "$target" "fuzz/artifacts/$target.log" "$nightly" fuzz run "$target" "fuzz/corpus/$target" "$@" -- \
    -max_total_time="$seconds" -max_len=65536 -timeout=10 -rss_limit_mb=2048 -malloc_limit_mb=512
  if [ "$code" -ne 0 ]; then
    echo "::error::$target failed with exit $code"
    failed=1
    run_failed=1
  fi
}

cargo_call build "" "$nightly" fuzz build
if [ "$code" -ne 0 ]; then
  echo "::error::build failed with exit $code"
  exit 1
fi
fuzz_target xaml_parse crates/artic-xaml/tests/fixtures crates/artic-xaml-lang/tests/fixtures
fuzz_target xaml_markup fuzz/seeds/xaml_markup
fuzz_target xaml_load crates/artic-xaml/tests/fixtures crates/artic-xaml-lang/tests/fixtures
[ "$failed" -eq 0 ] || exit 1
