#!/usr/bin/env bash
# Lists the named crates in one package's normal dependencies across all targets.
# Pass an empty features argument for a build without features. A match exits 1.
# A failed query or a graph missing the package itself exits 2.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
if [ "$#" -lt 4 ]; then
  echo "usage: scripts/check-normal-deps.sh <manifest> <package> <features> <crate>..."
  exit 2
fi
manifest=$1
package=$2
features=$3
shift 3
packages=$(cargo tree --locked --manifest-path "$manifest" -p "$package" -e normal \
  --no-default-features --features "$features" --target all --prefix none --format '{p}')
status=$?
if [ "$status" -ne 0 ]; then
  echo "cargo tree failed with status $status"
  exit 2
fi
names=$(printf '%s\n' "$packages" | cut -d' ' -f1 | sort -u) || exit 2
if ! grep -Fxq -- "$package" <<< "$names"; then
  echo "cargo tree listed no \`$package\`"
  exit 2
fi
crates=$(printf '%s\n' "$@") || exit 2
hits=$(grep -Fx -- "$crates" <<< "$names")
hits_status=$?
if [ "$hits_status" -gt 1 ]; then
  echo "grep failed with status $hits_status"
  exit 2
fi
if [ "$hits_status" -eq 0 ]; then
  echo "The normal dependencies of \`$package\` hold:"
  echo "$hits"
  exit 1
fi
