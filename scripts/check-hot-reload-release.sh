#!/usr/bin/env bash
# Fails when the facade's release library holds hot reload's service: built alone with
# `--release --features xaml-hot-reload`, so its `testing` feature isn't unified in, `libartic.rlib`
# must not hold `artic-hot-reload`, the name of the watcher thread, which only the service names.
# The compiled-out service is what keeps a release build from checking a thread-local on every
# view and running a hook on every settle. A positive control comes first: the same build with
# `testing`, which compiles the service in, must hold the marker, or a renamed thread would leave
# the check passing on nothing (exit 2). Fails closed: a failed build, a missing `libartic.rlib`
# or a grep error exits 2. Reads the workspace of the manifest given as the first argument, or the
# repository's (scripts/test-check-hot-reload-release.sh passes its fixtures), and its target
# folder is CARGO_TARGET_DIR, or `target` beside the manifest.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
manifest=${1:-Cargo.toml}
marker=artic-hot-reload
target=${CARGO_TARGET_DIR:-$(dirname "$manifest")/target}

# Builds the facade in release with `features`, then greps its rlib for the marker: exit 0 when it
# holds it, 1 when it doesn't, and 2 for a failed build, a missing rlib or a grep error.
holds_marker() {
  cargo build --locked --release --manifest-path "$manifest" --target-dir "$target" -p artic --features "$1"
  local status=$?
  if [ "$status" -ne 0 ]; then
    echo "cargo build failed with status $status"
    return 2
  fi
  local rlib="$target/release/libartic.rlib"
  if [ ! -f "$rlib" ]; then
    echo "no libartic.rlib in $target/release"
    return 2
  fi
  grep -q -a -F -- "$marker" "$rlib"
  status=$?
  if [ "$status" -gt 1 ]; then
    echo "grep failed with status $status"
    return 2
  fi
  return "$status"
}

holds_marker xaml-hot-reload,testing
status=$?
if [ "$status" -eq 1 ]; then
  echo "the control build, with the service compiled in, holds no \"$marker\": the marker no longer names the service's thread"
fi
if [ "$status" -ne 0 ]; then
  exit 2
fi
holds_marker xaml-hot-reload
status=$?
if [ "$status" -eq 2 ]; then
  exit 2
fi
if [ "$status" -eq 0 ]; then
  echo "libartic.rlib holds \"$marker\", the hot reload service's thread name"
  exit 1
fi
