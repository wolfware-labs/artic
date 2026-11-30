#!/usr/bin/env bash
# Runs check-ui-neutral.sh on its fixtures, each a folder of scripts/testdata/ui-neutral copied into a
# repository of its own (manifests are kept as Cargo.toml.in, so no tool takes them for packages): it
# names exactly the lines of names-xaml, writes-directive and unlisted-facade-line that name XAML or
# write a directive, and passes allowed-paths and facade-lines. A case whose repository can't be set up
# fails, since a repository with nothing indexed passes the check.
set -uo pipefail
cd "$(dirname "$0")/.."
data=scripts/testdata/ui-neutral
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
heading="These lines name XAML or write its directives below the XAML layer:"

check() {
  local case=$1 expected_status=$2 expected=$3
  local repository="$work/$case"
  if ! { cp -R "$data/$case" "$repository" &&
    find "$repository" -name 'Cargo.toml.in' -exec sh -c 'for file; do mv "$file" "${file%.in}" || exit; done' _ {} + &&
    git -C "$repository" init -q &&
    git -C "$repository" add .; }; then
    echo "$case: setting up its repository failed"
    failed=1
    return
  fi
  local output status
  output=$(scripts/check-ui-neutral.sh "$repository")
  status=$?
  if [ "$status" -ne "$expected_status" ] || [ "$output" != "$expected" ]; then
    echo "$case: expected exit $expected_status with:"
    echo "$expected"
    echo "got exit $status with:"
    echo "$output"
    failed=1
  fi
}

check names-xaml 1 "$heading
crates/artic-core/src/lib.rs:2:/// Reads a XAML file."
check writes-directive 1 "$heading
crates/artic-view/src/lib.rs:1:pub const NAME: &str = \"x:Name\";"
check unlisted-facade-line 1 "$heading
crates/artic/Cargo.toml:3:xaml-preview = [\"xaml\"]"
check allowed-paths 0 ""
check facade-lines 0 ""

exit "$failed"
