#!/usr/bin/env bash
# Runs scripts/fuzz-ci.sh in a temporary workspace that holds `fuzz/Cargo.toml`, a corpus folder and
# `.github/actions/fuzz/recipients.txt` as each scenario says, with RUNNER_TEMP and GITHUB_OUTPUT
# inside it, under one `setpriv --no-new-privs timeout`. PATH holds only a folder of stubs (cargo,
# age and tar, each recording its exact arguments) and a folder of links to the tools the script
# needs, never a real sudo or age. Stub cargo prints a marker to standard output and standard error
# when it fuzzes, writes `fuzz/artifacts/<target>/crash-x` unless the target is clean, and exits as
# the scenario says, or sleeps. Stub age writes a fixed header and the sha256 of its input, and
# keeps the member list of that input. Stub tar runs the real tar or fails. Scenarios: a clean run,
# a crash, a missing key, a comment-only key file, no age, a failing probe, a stale lock, a lock
# check that hangs past the deadline, tar and age failing after a crash, a run cut by the deadline,
# TERM sent to the script while a run sleeps, INT sent likewise (a background job starts with INT
# ignored, which bash cannot trap, so `env --default-signal=INT` resets it, as the runner's own
# process does), TERM sent to the shell that runs the action's own run line (the script must be that
# shell, so it runs with `exec`), a stray file, an older crash and an older temp file left behind,
# and RUNNER_TEMP or GITHUB_OUTPUT unset. The script's own temp folder (TMPDIR) must be the one
# cargo writes its input copy to, and RUNNER_TEMP must hold only the encrypted file, or nothing,
# afterwards. Each is checked for its exit code, its exact `::error::` lines, the marker never in
# the output, the exact list of cargo and age calls, no fuzz/artifacts and no plaintext archive
# left, the one encrypted file exactly when the script says so, the recipients file unchanged and
# the corpus kept. Needs `setpriv` (util-linux) and `timeout` (GNU coreutils).
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
script=$PWD/scripts/fuzz-ci.sh
action_file=$PWD/.github/actions/fuzz/action.yml
if ! command -v setpriv > /dev/null; then
  echo "needs setpriv (util-linux)"
  exit 2
fi
if ! command -v timeout > /dev/null; then
  echo "needs timeout (GNU coreutils)"
  exit 2
fi
setpriv_bin=$(command -v setpriv)
timeout_bin=$(command -v timeout)
bash_bin=$(command -v bash)
env_bin=$(command -v env)
real_tar=$(command -v tar) || {
  echo "needs tar"
  exit 2
}

work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/tools" "$work/stubs" "$work/stubs-age"
ln -s "$bash_bin" "$work/tools/bash"
for tool in timeout rm mkdir grep ls env sleep sha256sum cut cat gzip; do
  path=$(command -v "$tool") || {
    echo "needs $tool"
    exit 2
  }
  ln -s "$path" "$work/tools/$tool"
done

cat >"$work/stubs/cargo" <<'STUB'
#!/usr/bin/env bash
echo "cargo $*" >>"$FUZZ_CALLS"
if [ "$1" = metadata ]; then
  [ "${STUB_LOCK:-ok}" != stale ] || exit 101
  [ "${STUB_LOCK:-ok}" != hang ] || exec sleep 30
  exit 0
fi
[ ! -e "$RUNNER_TEMP/fuzz-tmp/old-input" ] || echo "an older temp file survived the start" >>"$FUZZ_BAD"
[ "$3" = run ] || exit 0
target=$4
mode_var="STUB_MODE_$target"
mode=${!mode_var:-ok}
echo FUZZ-MARKER
echo FUZZ-MARKER >&2
[ "$mode" != ok ] || exit 0
if [ "${TMPDIR:-}" = "$RUNNER_TEMP/fuzz-tmp" ]; then
  echo input >"$TMPDIR/cargo-fuzz-input"
else
  echo "TMPDIR is [${TMPDIR:-}] instead of the script's own folder" >>"$FUZZ_BAD"
fi
mkdir -p "fuzz/artifacts/$target"
echo crash >"fuzz/artifacts/$target/crash-x"
case "$mode" in
  crash) exit 77 ;;
  sleep)
    read -r _ _ _ script_pid _ <"/proc/$PPID/stat"
    echo "$script_pid" >"$FUZZ_SCRIPT_PID"
    sleep 30
    exit 0
    ;;
esac
STUB
cat >"$work/stubs/tar" <<'STUB'
#!/usr/bin/env bash
echo "tar $*" >>"$FUZZ_CALLS"
if [ "${STUB_TAR:-ok}" = fail ]; then
  case "$1" in
    -[!-]*f) echo partial >"$2" ;;
  esac
  exit 2
fi
exec "$FUZZ_REAL_TAR" "$@"
STUB
cat >"$work/stubs-age/age" <<'STUB'
#!/usr/bin/env bash
echo "age $*" >>"$FUZZ_CALLS"
out=
input=
while [ "$#" -gt 0 ]; do
  case "$1" in
    -o) out=$2; shift 2 ;;
    -R | -r | -i) shift 2 ;;
    -*) shift ;;
    *) input=$1; shift ;;
  esac
done
if [ "$out" = /dev/null ]; then
  [ "${STUB_PROBE:-ok}" != fail ] || exit 1
  exit 0
fi
[ "${STUB_AGE:-ok}" != fail ] || exit 1
[ -f "$input" ] || exit 1
"$FUZZ_REAL_TAR" -tzf "$input" >"$FUZZ_MEMBERS" || exit 1
sum=$(sha256sum "$input" | cut -d' ' -f1)
echo "$sum" >"$FUZZ_SUMS"
printf 'STUB-AGE-OUTPUT\n%s\n' "$sum" >"$out" || exit 1
STUB
chmod +x "$work/stubs/cargo" "$work/stubs/tar" "$work/stubs-age/age"

ws="$work/ws"
rt="$ws/temp"
recipients=.github/actions/fuzz/recipients.txt
nightly=+nightly-2026-10-01
failed=0

# Resets every scenario setting to a clean run with a key.
reset() {
  keys=key lock=ok probe=ok agemode=ok tarmode=ok noage=0 seconds=1 deadline=100 limit=20
  mode_parse=ok mode_markup=ok mode_load=ok leftovers=0 term=0 int=0 wrapper=0 no_runner_temp=0 no_output=0
  want_exit=0 want_errors= want_calls= want_age=no want_has= want_hasnot=
}

# The call lines the script should record, built from the scenario's seconds.
call_lines() {
  local limits="-max_total_time=$seconds -max_len=65536 -timeout=10 -rss_limit_mb=2048 -malloc_limit_mb=512"
  local fixtures="crates/artic-xaml/tests/fixtures crates/artic-xaml-lang/tests/fixtures"
  c_meta="cargo metadata --locked --format-version 1 --manifest-path fuzz/Cargo.toml"
  a_probe="age -R $recipients -o /dev/null"
  c_build="cargo $nightly fuzz build"
  c_parse="cargo $nightly fuzz run xaml_parse fuzz/corpus/xaml_parse $fixtures -- $limits"
  c_markup="cargo $nightly fuzz run xaml_markup fuzz/corpus/xaml_markup fuzz/seeds/xaml_markup -- $limits"
  c_load="cargo $nightly fuzz run xaml_load fuzz/corpus/xaml_load $fixtures -- $limits"
  a_encrypt="age -R $recipients -o $rt/fuzz-upload/fuzz-artifacts.tar.gz.age $rt/fuzz-artifacts.tar.gz"
}

# Joins the lines of `$1` with a bar, to print them on one line.
flat() {
  printf '%s' "${1//$'\n'/|}"
}

# Prints `$1` and all its descendants, one pid per line, from the process list.
descendants() {
  ps -eo pid=,ppid= | awk -v root="$1" '
    { parent[$1] = $2; pids[n++] = $1 }
    END {
      seen[root] = 1
      for (round = 0; round < n; round++)
        for (i = 0; i < n; i++)
          if (!(pids[i] in seen) && (parent[pids[i]] in seen)) seen[pids[i]] = 1
      for (p in seen) print p
    }'
}

# Prints the pid of the wrapper shell: the one child of the process named `timeout` among `$1`
# and its descendants, the outer timeout that the test started.
wrapper_pid() {
  local p
  for p in $(descendants "$1" | sort -n); do
    if [ "$(ps -o comm= -p "$p" 2>/dev/null)" = timeout ]; then
      ps -eo pid=,ppid= | awk -v t="$p" '$2 == t { print $1; exit }'
      return
    fi
  done
}

# Builds the workspace, runs the script as the scenario says and records its exit code in `code`.
run_case() {
  local path env_args pid waited target wpid step
  wrapper_found=
  rm -rf "$ws"
  mkdir -p "$ws/.github/actions/fuzz" "$ws/fuzz/corpus/xaml_parse" "$rt"
  echo '[package]' >"$ws/fuzz/Cargo.toml"
  echo keep >"$ws/fuzz/corpus/xaml_parse/seed"
  : >"$ws/github_output"
  case "$keys" in
    comments) printf '# no key yet\n' >"$ws/$recipients" ;;
    key) printf '# keys\nage1madeupmadeupmadeup\n' >"$ws/$recipients" ;;
  esac
  [ "$keys" = missing ] || cp "$ws/$recipients" "$work/recipients.expected"
  if [ "$leftovers" = 1 ]; then
    mkdir -p "$rt/fuzz-upload" "$ws/fuzz/artifacts/old"
    echo stray >"$rt/fuzz-upload/stray.txt"
    echo old >"$ws/fuzz/artifacts/old/crash-old"
    mkdir -p "$rt/fuzz-tmp"
    echo old >"$rt/fuzz-tmp/old-input"
  fi
  : >"$work/calls"
  : >"$work/bad"
  rm -f "$work/members" "$work/sums" "$work/script_pid"
  path="$work/stubs"
  [ "$noage" = 1 ] || path="$path:$work/stubs-age"
  path="$path:$work/tools"
  env_args=(PATH="$path" FUZZ_CALLS="$work/calls" FUZZ_REAL_TAR="$real_tar" FUZZ_MEMBERS="$work/members"
    FUZZ_SUMS="$work/sums" FUZZ_SCRIPT_PID="$work/script_pid" FUZZ_BAD="$work/bad" STUB_LOCK="$lock" STUB_PROBE="$probe"
    STUB_AGE="$agemode" STUB_TAR="$tarmode" STUB_MODE_xaml_parse="$mode_parse"
    STUB_MODE_xaml_markup="$mode_markup" STUB_MODE_xaml_load="$mode_load")
  [ "$no_runner_temp" = 1 ] || env_args+=(RUNNER_TEMP="$rt")
  [ "$no_output" = 1 ] || env_args+=(GITHUB_OUTPUT="$ws/github_output")
  if [ "$wrapper" = 1 ]; then
    step=$(grep -E '^[[:space:]]*run: .*scripts/fuzz-ci\.sh' "$action_file" || true)
    if [ "$(printf '%s' "$step" | grep -c .)" != 1 ]; then
      echo "wrapper: the action has not exactly one run line that names scripts/fuzz-ci.sh"
      failed=1
      return 1
    fi
    printf '%s\n' "${step#*run: }" >"$ws/step.sh"
    mkdir -p "$ws/scripts"
    cp "$script" "$ws/scripts/fuzz-ci.sh"
    env_args+=(FUZZ_SECONDS="$seconds" FUZZ_DEADLINE="$deadline")
    (cd "$ws" && exec "$env_bin" -i --default-signal=INT "${env_args[@]}" "$setpriv_bin" --no-new-privs "$timeout_bin" "$limit" \
      "$bash_bin" --noprofile --norc -eo pipefail "$ws/step.sh" >"$work/out" 2>&1) &
  else
    (cd "$ws" && exec "$env_bin" -i --default-signal=INT "${env_args[@]}" "$setpriv_bin" --no-new-privs "$timeout_bin" "$limit" \
      "$bash_bin" "$script" "$seconds" "$deadline" >"$work/out" 2>&1) &
  fi
  pid=$!
  if [ "$term" = 1 ] || [ "$int" = 1 ] || [ "$wrapper" = 1 ]; then
    waited=0
    until { [ -f "$ws/fuzz/artifacts/xaml_parse/crash-x" ] && [ -s "$work/script_pid" ]; } || [ "$waited" -ge 200 ]; do
      sleep 0.1
      waited=$((waited + 1))
    done
    if [ "$wrapper" = 1 ]; then
      wpid=$(wrapper_pid "$pid")
      wrapper_found=$wpid
      if [ -n "$wpid" ]; then kill -TERM "$wpid"; else kill "$pid" 2>/dev/null; fi
    elif [ -s "$work/script_pid" ]; then
      if [ "$int" = 1 ]; then kill -INT "$(cat "$work/script_pid")"; else kill -TERM "$(cat "$work/script_pid")"; fi
    else
      kill "$pid" 2>/dev/null
    fi
  fi
  wait "$pid"
  code=$?
  alive=
  if [ -s "$work/script_pid" ] && kill -0 "$(cat "$work/script_pid")" 2>/dev/null; then
    alive=1
    for target in $(descendants "$(cat "$work/script_pid")"); do
      kill -KILL "$target" 2>/dev/null
    done
    waited=0
    while kill -0 "$(cat "$work/script_pid")" 2>/dev/null && [ "$waited" -lt 50 ]; do
      sleep 0.1
      waited=$((waited + 1))
    done
  fi
}

# Compares everything the scenario `$1` left with what the script promises, and prints each way it
# differs on one line.
verify() {
  local name=$1 problems=() errors calls ages sum count left
  [ "$code" = "$want_exit" ] || problems+=("exit $code instead of $want_exit")
  errors=$(grep '^::error::' "$work/out" || true)
  [ "$errors" = "$want_errors" ] || problems+=("error lines [$(flat "$errors")] instead of [$(flat "$want_errors")]")
  ! grep -q FUZZ-MARKER "$work/out" || problems+=("the output holds the fuzz marker")
  calls=$(grep -E '^(cargo|age) ' "$work/calls" || true)
  [ "$calls" = "$want_calls" ] || problems+=("calls [$(flat "$calls")] instead of [$(flat "$want_calls")]")
  [ ! -s "$work/bad" ] || problems+=("the temp folder: $(flat "$(cat "$work/bad")")")
  [ -z "$alive" ] || problems+=("the script was still running after the scenario")
  if [ "$wrapper" = 1 ] && [ "$(cat "$work/script_pid" 2>/dev/null)" != "$wrapper_found" ]; then
    problems+=("the script is pid $(cat "$work/script_pid" 2>/dev/null), not the step's shell $wrapper_found")
  fi
  left=$(find "$rt" -type f | sort)
  if [ "$want_age" = yes ]; then
    [ "$left" = "$rt/fuzz-upload/fuzz-artifacts.tar.gz.age" ] || problems+=("RUNNER_TEMP holds [$(flat "$left")]")
  else
    [ -z "$left" ] || problems+=("RUNNER_TEMP holds [$(flat "$left")]")
  fi
  [ ! -e "$rt/fuzz-tmp" ] || problems+=("the script's temp folder is left")
  [ ! -e "$ws/fuzz/artifacts" ] || problems+=("fuzz/artifacts is left")
  [ -z "$(find "$ws" -name fuzz-artifacts.tar.gz)" ] || problems+=("a plaintext archive is left")
  [ "$(cat "$ws/fuzz/corpus/xaml_parse/seed" 2>/dev/null)" = keep ] || problems+=("the corpus was not kept")
  if [ "$keys" = missing ]; then
    [ ! -e "$ws/$recipients" ] || problems+=("a recipients file was created")
  else
    cmp -s "$work/recipients.expected" "$ws/$recipients" || problems+=("the recipients file was changed")
  fi
  ages=$(find "$rt" -name '*.age')
  count=$(grep -c '^encrypted=true$' "$ws/github_output" || true)
  if [ "$want_age" = yes ]; then
    sum=$(cat "$work/sums" 2>/dev/null)
    [ "$(printf '%s\n' "$ages" | grep -c .)" = 1 ] || problems+=("not exactly one encrypted file")
    [ -n "$sum" ] && [ "$(cat "$rt/fuzz-upload/fuzz-artifacts.tar.gz.age" 2>/dev/null)" = "$(printf 'STUB-AGE-OUTPUT\n%s' "$sum")" ] ||
      problems+=("the encrypted file is not the stub's output for the archive")
    [ "$(ls -A "$rt/fuzz-upload" 2>/dev/null)" = fuzz-artifacts.tar.gz.age ] || problems+=("the upload folder holds more than the encrypted file")
    [ "$count" = 1 ] || problems+=("encrypted=true written $count times instead of once")
    [ -z "$want_has" ] || grep -qx "$want_has" "$work/members" || problems+=("the archive lacks $want_has")
    [ -z "$want_hasnot" ] || ! grep -qx "$want_hasnot" "$work/members" || problems+=("the archive holds $want_hasnot")
  else
    [ -z "$ages" ] || problems+=("an encrypted file is left")
    [ "$count" = 0 ] || problems+=("encrypted=true written without an encrypted file")
  fi
  if [ "${#problems[@]}" -gt 0 ]; then
    printf '%s: ' "$name"
    printf '%s; ' "${problems[@]}"
    printf '\n'
    failed=1
  fi
}

# Runs scenario `$1` with the settings and expectations set before it.
scenario() {
  run_case
  verify "$1"
}

key_error="::error::$recipients holds no age public key"
crash_markup='::error::xaml_markup failed with exit 77'

reset
call_lines
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$c_markup
$c_load"
scenario clean

reset
call_lines
mode_markup=crash want_exit=1 want_errors=$crash_markup want_age=yes want_has=artifacts/xaml_markup/crash-x
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$c_markup
$c_load
$a_encrypt"
scenario crash

reset
call_lines
keys=missing want_exit=1 want_errors=$key_error want_calls=$c_meta
scenario missing-key

reset
call_lines
keys=comments want_exit=1 want_errors=$key_error want_calls=$c_meta
scenario comments-only

reset
call_lines
noage=1 want_exit=1 want_errors='::error::age is not installed' want_calls=$c_meta
scenario no-age

reset
call_lines
probe=fail want_exit=1 want_errors="::error::age cannot encrypt to $recipients" want_calls="$c_meta
$a_probe"
scenario probe-failure

reset
call_lines
lock=stale want_exit=1 want_errors='::error::the fuzz lock is not up to date' want_calls=$c_meta
scenario stale-lock

reset
call_lines
lock=hang deadline=10 limit=60 want_exit=1 want_errors='::error::the fuzz lock check did not finish before the deadline'
want_calls=$c_meta
scenario lock-hang

reset
call_lines
mode_markup=crash tarmode=fail want_exit=1
want_errors="$crash_markup
::error::the crashing inputs were not kept: the archive could not be made"
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$c_markup
$c_load"
scenario tar-failure

reset
call_lines
mode_markup=crash agemode=fail want_exit=1
want_errors="$crash_markup
::error::the crashing inputs were not kept: age could not encrypt"
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$c_markup
$c_load
$a_encrypt"
scenario age-failure

reset
seconds=1 deadline=10 mode_parse=sleep mode_markup=sleep mode_load=sleep
call_lines
want_exit=1 want_age=yes want_has=artifacts/xaml_parse/crash-x
want_errors='::error::xaml_parse failed with exit 124
::error::xaml_markup failed with exit 124
::error::xaml_load failed with exit 124'
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$a_encrypt"
scenario deadline

reset
call_lines
mode_parse=sleep term=1 limit=60 want_exit=143 want_age=yes want_has=artifacts/xaml_parse/crash-x
want_errors='::error::xaml_parse failed with exit 143'
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$a_encrypt"
scenario term

reset
call_lines
mode_parse=sleep int=1 limit=60 want_exit=130 want_age=yes want_has=artifacts/xaml_parse/crash-x
want_errors='::error::xaml_parse failed with exit 130'
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$a_encrypt"
scenario int

reset
call_lines
mode_parse=sleep wrapper=1 limit=60 want_exit=143 want_age=yes want_has=artifacts/xaml_parse/crash-x
want_errors='::error::xaml_parse failed with exit 143'
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$a_encrypt"
scenario wrapper

reset
call_lines
leftovers=1 mode_markup=crash want_exit=1 want_errors=$crash_markup want_age=yes want_has=artifacts/xaml_markup/crash-x
want_hasnot=artifacts/old/crash-old
want_calls="$c_meta
$a_probe
$c_build
$c_parse
$c_markup
$c_load
$a_encrypt"
scenario leftovers

reset
no_runner_temp=1 want_exit=2
scenario runner-temp-unset

reset
no_output=1 want_exit=2
scenario github-output-unset

if [ "$(grep -c sudo "$script")" != 0 ]; then
  echo "scripts/fuzz-ci.sh holds sudo"
  failed=1
fi

exit "$failed"
