#!/usr/bin/env bash
# Keeps the fuzz crate's lock on the versions the product ships: every package of the fuzz lock
# that the root lock also has by name must be there with the same version and source (a path
# package has an empty source; a package the root holds twice, at two majors, passes at either).
# A package only one lock has is not compared. A mismatch exits 1 and names each package with its
# fuzz version and source and the version and source pairs the root lock has. A missing file, a
# file with no package, two locks that share no package, or the wrong argument count exits 2. It
# reads only the `name`, `version` and `source` lines of each `[[package]]` table, as Cargo writes
# them, ends a package at any other table header (`[[patch.unused]]` and `[metadata]` are not
# packages) and ignores a carriage return at a line's end. It runs on bash 3.2 and any POSIX awk.
# Takes the root lock and the fuzz lock, `Cargo.lock` and `fuzz/Cargo.lock` by default.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
if [ "$#" -ne 0 ] && [ "$#" -ne 2 ]; then
  echo "usage: scripts/check-fuzz-lock.sh [<root lock> <fuzz lock>]"
  exit 2
fi
root_lock=${1:-Cargo.lock}
fuzz_lock=${2:-fuzz/Cargo.lock}
for lock in "$root_lock" "$fuzz_lock"; do
  if [ ! -f "$lock" ]; then
    echo "$lock: no such file"
    exit 2
  fi
done

# The root lock is read in BEGIN, so an empty file or the same path twice breaks nothing; the fuzz
# lock is the awk input. `side` is 1 for the root lock and 2 for the fuzz lock.
awk -v root_lock="$root_lock" -v fuzz_lock="$fuzz_lock" '
  # Records the package being read, if any, and starts none.
  function end_package() {
    if (in_package && name != "") {
      count[side]++
      if (side == 1) {
        has[name SUBSEP version SUBSEP source] = 1
        pair = version (source == "" ? "" : " " source)
        held[name] = (name in held ? held[name] ", " : "") pair
      } else if (name in held) {
        shared++
        if (!((name SUBSEP version SUBSEP source) in has)) {
          drifted[++drift] = name " " version (source == "" ? "" : " " source) " (root has " held[name] ")"
        }
      }
    }
    in_package = 0
    name = version = source = ""
  }
  function quoted(line) {
    sub(/^[a-z]+ = "/, "", line)
    sub(/"$/, "", line)
    return line
  }
  function feed(line) {
    sub(/\r$/, "", line)
    if (line ~ /^\[/) {
      end_package()
      in_package = (line == "[[package]]")
    } else if (in_package && line ~ /^name = "/) {
      name = quoted(line)
    } else if (in_package && line ~ /^version = "/) {
      version = quoted(line)
    } else if (in_package && line ~ /^source = "/) {
      source = quoted(line)
    }
  }
  BEGIN {
    side = 1
    while ((getline line < root_lock) > 0) feed(line)
    end_package()
    side = 2
  }
  { feed($0) }
  END {
    end_package()
    if (count[1] == 0) {
      print root_lock ": no package found"
      exit 2
    }
    if (count[2] == 0) {
      print fuzz_lock ": no package found"
      exit 2
    }
    if (shared == 0) {
      print "No package is in both locks"
      exit 2
    }
    if (drift > 0) {
      print "The fuzz lock holds packages at versions the root lock lacks:"
      for (i = 1; i <= drift; i++) print drifted[i]
      exit 1
    }
    print "The fuzz lock keeps " shared " shared packages at the root lock'"'"'s versions"
  }
' "$fuzz_lock"
