#!/usr/bin/env bash
# Keeps the fuzz crate's lock on the versions the product ships: every package of the fuzz lock
# that the root lock also has must be at a version the root lock holds (a package the root holds
# twice, at two majors, passes at either). A package only one lock has is not compared. A mismatch
# exits 1 and names each package with its fuzz version and the versions the root lock has. A
# missing file, a file with no package or the wrong argument count exits 2. It reads only the
# `name` and `version` lines of each `[[package]]` table, as Cargo writes them. Takes the root
# lock and the fuzz lock, `Cargo.lock` and `fuzz/Cargo.lock` by default.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
if [ "$#" -ne 0 ] && [ "$#" -ne 2 ]; then
  echo "usage: scripts/check-fuzz-lock.sh [<root lock> <fuzz lock>]"
  exit 2
fi
root_lock=${1:-Cargo.lock}
fuzz_lock=${2:-fuzz/Cargo.lock}

# Prints `<name> <version>` for each `[[package]]` table of the lock file `$1`.
packages() {
  awk '
    /^\[\[package\]\]/ { name = ""; next }
    /^name = "/ { name = $3; gsub(/"/, "", name); next }
    /^version = "/ && name != "" { version = $3; gsub(/"/, "", version); print name, version; name = "" }
  ' "$1"
}

# Prints the packages of the lock file `$1`, or exits 2 naming the file when it is missing or
# holds none.
read_lock() {
  local list
  if [ ! -f "$1" ]; then
    echo "$1: no such file"
    exit 2
  fi
  list=$(packages "$1") || exit 2
  if [ -z "$list" ]; then
    echo "$1: no package found"
    exit 2
  fi
  printf '%s\n' "$list"
}

root_list=$(read_lock "$root_lock") || { printf '%s\n' "$root_list"; exit 2; }
fuzz_list=$(read_lock "$fuzz_lock") || { printf '%s\n' "$fuzz_list"; exit 2; }

declare -A root_versions
while read -r name version; do
  root_versions[$name]+="${root_versions[$name]:+, }$version"
done <<<"$root_list"

shared=0
drifted=()
while read -r name version; do
  held=${root_versions[$name]:-}
  [ -n "$held" ] || continue
  shared=$((shared + 1))
  case ", $held, " in
    *", $version, "*) ;;
    *) drifted+=("$name $version (root has $held)") ;;
  esac
done <<<"$fuzz_list"

if [ "${#drifted[@]}" -gt 0 ]; then
  echo "The fuzz lock holds packages at versions the root lock lacks:"
  printf '%s\n' "${drifted[@]}"
  exit 1
fi
echo "The fuzz lock keeps $shared shared packages at the root lock's versions"
