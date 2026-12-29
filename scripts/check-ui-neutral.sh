#!/usr/bin/env bash
# Fails when a crate below the XAML layer names XAML or writes one of its `x:` directives, such as
# `x:Name`. The XAML crates, language server, CLI and the facade's XAML modules, tests and benches
# can use the language. The facade also names it in its feature declarations and docs, its test
# dependency on itself and the hooks that connect generated code and the runner to hot reload.
# docs-check lists every document. The hello and loaded examples use XAML, as do hello's build
# script and the three manifest lines that enable compiling and loading views.
# Checks this repository or the one passed as the first argument by scripts/test-check-ui-neutral.sh.
set -uo pipefail
cd "${1:-$(dirname "$0")/..}" || exit 2
allowed=(':!crates/artic-xaml/' ':!crates/artic-xaml-lang/' ':!crates/artic-lsp/' ':!crates/artic-cli/'
  ':!crates/artic/src/xaml*' ':!crates/artic/tests/xaml*' ':!crates/artic/benches/xaml*'
  ':!crates/docs-check/src/lib.rs' ':!crates/artic-examples/build.rs'
  ':!crates/artic-examples/examples/hello/' ':!crates/artic-examples/examples/loaded/')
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
features='^(crates/artic-examples/Cargo\.toml:[0-9]+:(artic = \{ workspace = true, features = \["xaml-compiler"\] \}|xaml-runtime = \["artic/xaml-runtime"\]|required-features = \["xaml-runtime"\])$|crates/artic/(Cargo\.toml:[0-9]+:(xaml(-compiler|-runtime|-hot-reload)? = |artic-xaml(-lang)? = |name = "xaml_(load|hot_reload)"$|required-features = \["xaml-(runtime|hot-reload)"\]$|artic = \{ path = "\.\./artic", features = \["testing", "xaml-runtime", "xaml-hot-reload"\] \}$)|src/lib\.rs:[0-9]+:(//! - `xaml(-compiler|-runtime|-hot-reload)?`: |#\[cfg\(feature = "xaml"\)\]$|pub mod xaml;$)|src/(__private|hooks)\.rs:[0-9]+:#\[cfg\((feature = "xaml-hot-reload"|not\(feature = "xaml-hot-reload"\))\)\]$|src/__private\.rs:[0-9]+:[[:space:]]+crate::xaml::reload::create_view\(tree, build\)$|src/hooks\.rs:[0-9]+:([[:space:]]+crate::xaml::reload::register\(runner, build\);|pub\(crate\) use crate::xaml::reload::BuildGuard;)$))'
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
