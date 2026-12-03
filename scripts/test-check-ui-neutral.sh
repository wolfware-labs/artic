#!/usr/bin/env bash
# Runs check-ui-neutral.sh on its fixtures, each a folder of scripts/testdata/ui-neutral copied into a
# repository of its own (manifests are kept as Cargo.toml.in, so no tool takes them for packages): it
# names exactly the lines of names-xaml, writes-directive and unlisted-facade-line that name XAML or
# write a directive (a facade line that runs on past an allowed one included), passes allowed-paths and
# facade-lines, and exits 2 on a repository that doesn't exist. A case whose repository can't be set up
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
crates/artic-view/src/lib.rs:1:pub const NAME: &str = \"x:Name\";
crates/artic-view/src/lib.rs:3:x:Key = 1"
check unlisted-facade-line 1 "$heading
crates/artic-examples/Cargo.toml:2:artic = { workspace = true, features = [\"xaml-compiler\"] } # and more
crates/artic/Cargo.toml:3:xaml-preview = [\"xaml\"]
crates/artic/Cargo.toml:4:name = \"xaml_load\" # and more
crates/artic/Cargo.toml:5:required-features = [\"xaml-runtime\"] # and more
crates/artic/Cargo.toml:6:artic = { workspace = true, features = [\"xaml-runtime\"] } # and more
crates/artic/Cargo.toml:7:artic = { workspace = true, features = [\"xaml-runtime\"] }
crates/artic/Cargo.toml:8:name = \"xaml_hot_reload\" # and more
crates/artic/Cargo.toml:9:artic = { workspace = true, features = [\"xaml-runtime\", \"xaml-hot-reload\"] }
crates/artic/src/__private.rs:1:#[cfg(feature = \"xaml-hot-reload\")] // and more
crates/artic/src/__private.rs:2:  crate::xaml::reload::create_view(tree, file, other)
crates/artic/src/hooks.rs:1:#[cfg(not(feature = \"xaml-hot-reload\"))] fn register() {}
crates/artic/src/hooks.rs:2:  runner.hooks().after_drain(crate::xaml::reload::other);
crates/artic/src/lib.rs:1:pub mod xaml_preview;
crates/artic/src/lib.rs:2:#[cfg(feature = \"xaml\")] // and more
crates/artic/src/lib.rs:3:#[cfg(any(feature = \"view-compiler\", feature = \"xaml-runtime\"))]
crates/artic/src/lib.rs:4:pub mod xaml; // and more"
check allowed-paths 0 ""
check facade-lines 0 ""

scripts/check-ui-neutral.sh "$work/missing" 2>/dev/null
status=$?
if [ "$status" -ne 2 ]; then
  echo "a missing repository: expected exit 2, got exit $status"
  failed=1
fi

exit "$failed"
