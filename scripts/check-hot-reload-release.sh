#!/usr/bin/env bash
# Checks the facade's hot-reload gates in isolation. A release build with testing must contain
# both the watcher thread name and the overlay root name. Release with xaml-hot-reload must
# contain neither, and debug with xaml-runtime alone must contain no overlay. Exit 1 for a
# leaked marker and 2 for a missing positive control, failed build, missing rlib or grep error.
# An optional manifest selects a fixture; CARGO_TARGET_DIR selects its build folder.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
manifest=${1:-Cargo.toml}
target=${CARGO_TARGET_DIR:-$(dirname "$manifest")/target}
watcher=artic-hot-reload
overlay=artic-reload-overlay

build() {
  local profile=$1 features=$2 status
  cargo build --locked --profile "${profile/debug/dev}" --manifest-path "$manifest" --target-dir "$target" -p artic --features "$features"
  status=$?
  if [[ $status != 0 ]]; then
    echo "cargo build failed with status $status"
    exit 2
  fi
  rlib="$target/$profile/libartic.rlib"
  if [[ ! -f $rlib ]]; then
    echo "no libartic.rlib in $target/$profile"
    exit 2
  fi
}

holds() {
  local status
  grep -q -a -F -- "$1" "$rlib"
  status=$?
  if [[ $status -gt 1 ]]; then
    echo "grep failed with status $status"
    exit 2
  fi
  return "$status"
}

build release xaml-hot-reload,testing
if ! holds "$watcher"; then
  echo "the control build, with the service compiled in, holds no \"$watcher\": the marker no longer names the service's thread"
  exit 2
fi
if ! holds "$overlay"; then
  echo "the control build holds no \"$overlay\""
  exit 2
fi

build release xaml-hot-reload
if holds "$watcher"; then
  echo "libartic.rlib holds \"$watcher\", the hot reload service's thread name"
  exit 1
fi
if holds "$overlay"; then
  echo "libartic.rlib holds \"$overlay\" in release with xaml-hot-reload"
  exit 1
fi

build debug xaml-runtime
if holds "$overlay"; then
  echo "libartic.rlib holds \"$overlay\" in debug with xaml-runtime"
  exit 1
fi
