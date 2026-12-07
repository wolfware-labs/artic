#!/usr/bin/env bash
# Fails when a crate below the XAML layer names XAML or writes one of its `x:` directives, such as
# `x:Name`. The XAML crates, the language server, the CLI, the facade's XAML modules (`xaml.rs` and
# its hot reload) and its XAML tests and benches, the lines of the facade's manifest and root that
# declare and document its `xaml`, `xaml-compiler`, `xaml-runtime` and `xaml-hot-reload` features,
# its XAML benches and the dev-dependency on itself that turns `testing`, `xaml-runtime` and
# `xaml-hot-reload` on for its own tests, the `cfg` lines and calls by which its `__private` and
# its runner hooks reach hot reload, docs-check's list of every document, and the hello example
# (its view, its build script and the build-dependency line that turns on `xaml-compiler`) are
# allowed to: an app is free to use XAML. Checks the repository, or the git repository given as
# the first argument (scripts/test-check-ui-neutral.sh passes its fixtures).
set -uo pipefail
cd "${1:-$(dirname "$0")/..}" || exit 2
allowed=(':!crates/artic-xaml/' ':!crates/artic-xaml-lang/' ':!crates/artic-lsp/' ':!crates/artic-cli/'
  ':!crates/artic/src/xaml*' ':!crates/artic/tests/xaml*' ':!crates/artic/benches/xaml*'
  ':!crates/docs-check/src/lib.rs' ':!crates/artic-examples/examples/hello/' ':!crates/artic-examples/build.rs')
names=$(git grep -n -i 'xaml' -- 'crates/' "${allowed[@]}")
names_status=$?
directives=$(git grep -n -E '(^|[^A-Za-z0-9_])x:[A-Z]' -- 'crates/' "${allowed[@]}")
directives_status=$?
for status in "$names_status" "$directives_status"; do
  if [ "$status" -gt 1 ]; then
    echo "git grep failed with status $status"
    exit "$status"
  fi
done
features='^(crates/artic-examples/Cargo\.toml:[0-9]+:artic = \{ workspace = true, features = \["xaml-compiler"\] \}$|crates/artic/(Cargo\.toml:[0-9]+:(xaml(-compiler|-runtime|-hot-reload)? = |artic-xaml(-lang)? = |name = "xaml_(load|hot_reload)"$|required-features = \["xaml-(runtime|hot-reload)"\]$|artic = \{ workspace = true, features = \["testing", "xaml-runtime", "xaml-hot-reload"\] \}$)|src/lib\.rs:[0-9]+:(//! - `xaml(-compiler|-runtime|-hot-reload)?`: |#\[cfg\(feature = "xaml"\)\]$|pub mod xaml;$)|src/(__private|hooks)\.rs:[0-9]+:#\[cfg\((feature = "xaml-hot-reload"|not\(feature = "xaml-hot-reload"\))\)\]$|src/__private\.rs:[0-9]+:[[:space:]]+crate::xaml::reload::create_view\(tree, build\)$|src/hooks\.rs:[0-9]+:([[:space:]]+crate::xaml::reload::register\(runner, build\);|pub\(crate\) use crate::xaml::reload::BuildGuard;)$))'
hits=$(printf '%s\n%s' "$names" "$directives" | grep -v -E "$features")
if [ $? -gt 1 ]; then
  echo "the facade's feature pattern is invalid"
  exit 2
fi
hits=$(printf '%s\n' "$hits" | sed '/^$/d')
if [ -n "$hits" ]; then
  echo "These lines name XAML or write its directives below the XAML layer:"
  echo "$hits"
  exit 1
fi
