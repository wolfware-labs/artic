#!/usr/bin/env bash
# Tests scripts/check-package.sh on throwaway workspaces, offline. The base workspace has two
# publishable crates (alpha depends on beta with a path and a version) and one unpublished crate;
# each case changes one thing in a copy and expects the script's exact status, stdout and stderr.
# A case whose setup edit changes nothing fails: a broken pattern would leave a copy that passes.
# The cases cover the publishable allowlist, each metadata rule, each file rule (a missing file
# and a link that dangles), each dependency rule (a dev-dependency with a version, written either
# way, and a renamed dependency), a README that differs from the template (the library one, or
# the one of a crate with no library target), the order cargo packaged the crates in, a package
# cargo refuses that `--rules` never builds, a missing workspace, a workspace with no publishable
# crate and bad arguments.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
export CARGO_NET_OFFLINE=true

work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$work/target}
script=$PWD/scripts/check-package.sh
failed=0

readme_for() {
  printf '# %s\n\n%s\n\nPart of [artic](https://github.com/wolfware-labs/artic), a cross-platform UI framework. The [repository README](https://github.com/wolfware-labs/artic#readme) shows how the crates fit together, and the [API documentation](https://docs.rs/%s) covers this one.\n\n## License\n\nLicensed under either of the [MIT license](https://github.com/wolfware-labs/artic/blob/main/LICENSE-MIT) or the [Apache License, Version 2.0](https://github.com/wolfware-labs/artic/blob/main/LICENSE-APACHE), at your option.\n' "$1" "$2" "$1"
}

readme_bin_for() {
  printf '# %s\n\n%s\n\nPart of [artic](https://github.com/wolfware-labs/artic), a cross-platform UI framework. The [repository README](https://github.com/wolfware-labs/artic#readme) shows how the crates fit together. Install it with `cargo install %s`.\n\n## License\n\nLicensed under either of the [MIT license](https://github.com/wolfware-labs/artic/blob/main/LICENSE-MIT) or the [Apache License, Version 2.0](https://github.com/wolfware-labs/artic/blob/main/LICENSE-APACHE), at your option.\n' "$1" "$2" "$1"
}

case_of() {
  local rest=${1#"$work"/}
  printf '%s' "${rest%%/*}"
}

setup_changed() {
  local before=$1 file=$2 status
  cmp -s "$before" "$file"
  status=$?
  if [ "$status" -eq 0 ]; then
    echo "$(case_of "$file"): the edit changed nothing"
    failed=1
  elif [ "$status" -gt 1 ]; then
    echo "$(case_of "$file"): cmp failed with status $status"
    failed=1
  fi
}

edit() {
  local file=$1 expression=$2 before=$work/before
  if ! { cp "$file" "$before" && sed -i.bak "$expression" "$file" && rm "$file.bak"; }; then
    echo "$(case_of "$file"): the edit failed"
    failed=1
    return
  fi
  setup_changed "$before" "$file"
}

insert_after() {
  local file=$1 pattern=$2 text=$3 before=$work/before
  if ! { cp "$file" "$before" &&
    awk -v pattern="$pattern" -v text="$text" '{ print } $0 ~ pattern { print text }' "$file" >"$file.new" &&
    mv "$file.new" "$file"; }; then
    echo "$(case_of "$file"): the insertion failed"
    failed=1
    return
  fi
  setup_changed "$before" "$file"
}

add_crate() {
  local root=$1 name=$2
  mkdir -p "$root/crates/$name/src"
  : >"$root/crates/$name/src/lib.rs"
  readme_for "$name" "A crate of the throwaway workspace" >"$root/crates/$name/README.md"
  cat >"$root/crates/$name/Cargo.toml" <<EOF
[package]
name = "$name"
version = "0.0.0"
edition = "2024"
description = "A crate of the throwaway workspace"
license = "MIT OR Apache-2.0"
repository = "https://example.com/repository"
readme = "README.md"
keywords = ["example"]
categories = ["encoding"]

[dependencies]
EOF
  ln -s ../../LICENSE-MIT "$root/crates/$name/LICENSE-MIT"
  ln -s ../../LICENSE-APACHE "$root/crates/$name/LICENSE-APACHE"
}

add_bin_crate() {
  local root=$1 name=$2
  add_crate "$root" "$name"
  rm "$root/crates/$name/src/lib.rs"
  echo 'fn main() {}' >"$root/crates/$name/src/main.rs"
  readme_bin_for "$name" "A crate of the throwaway workspace" >"$root/crates/$name/README.md"
}

template=$work/template
mkdir -p "$template"
printf '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n' >"$template/Cargo.toml"
echo MIT >"$template/LICENSE-MIT"
echo Apache >"$template/LICENSE-APACHE"
for name in alpha beta internal; do
  add_crate "$template" "$name"
done
echo 'beta = { path = "../beta", version = "=0.0.0" }' >>"$template/crates/alpha/Cargo.toml"
insert_after "$template/crates/internal/Cargo.toml" '^readme = ' 'publish = false'
echo 'alpha = { path = "../alpha", version = "=0.0.0" }' >>"$template/crates/internal/Cargo.toml"

copy() {
  cp -R "$template" "$work/$1" && echo "$work/$1"
}

run() {
  local dir=$1
  shift
  cargo generate-lockfile --offline --quiet --manifest-path "$dir/Cargo.toml" >/dev/null 2>&1
  status=0
  CHECK_PACKAGE_MANIFEST=$dir/Cargo.toml "$script" "$@" >"$work/stdout" 2>"$work/stderr" || status=$?
  stdout=$(cat "$work/stdout")
  stderr=$(cat "$work/stderr")
}

keep_cargo_log() {
  if [ ! -s "$work/stderr" ]; then
    echo "$1: cargo's log is missing from stderr"
    failed=1
  fi
  stderr=""
}

expect() {
  local case=$1 want_status=$2 want_stdout=$3 want_stderr=$4
  if [ "$status" -ne "$want_status" ] || [ "$stdout" != "$want_stdout" ] || [ "$stderr" != "$want_stderr" ]; then
    echo "$case:"
    echo "  want exit $want_status, stdout [$want_stdout], stderr [$want_stderr]"
    echo "  got  exit $status, stdout [$stdout], stderr [$stderr]"
    failed=1
  fi
}

ordered="check-package: cargo packaged in this order: beta alpha
check-package: ok"

dir=$(copy clean)
run "$dir"
expect "a publishable pair and an unpublished crate pass, in dependency order" 0 "$ordered" ""
run "$dir" --rules
expect "--rules passes the same workspace without packaging" 0 "check-package: ok" ""

dir=$(copy colored)
CARGO_TERM_COLOR=always run "$dir"
expect "forced color in cargo's output does not hide the order" 0 "$ordered" ""

dir=$(copy empty-list)
edit "$dir/crates/internal/Cargo.toml" 's/^publish = false$/publish = []/'
run "$dir"
expect "a crate with an empty publish list is skipped" 0 "$ordered" ""

dir=$(copy registry-list)
edit "$dir/crates/internal/Cargo.toml" 's/^publish = false$/publish = ["other"]/'
edit "$dir/crates/internal/Cargo.toml" '/^description = /d'
run "$dir"
expect "a crate restricted to another registry is skipped" 0 "$ordered" ""

dir=$(copy crates-io-list)
edit "$dir/crates/internal/Cargo.toml" 's/^publish = false$/publish = ["crates-io"]/'
edit "$dir/crates/internal/Cargo.toml" '/^description = /d'
run "$dir" --rules
expect "a crate whose publish list names crates-io is publishable" 1 "check-package: internal has no description" ""

dir=$(copy mirror-list)
edit "$dir/crates/internal/Cargo.toml" 's/^publish = false$/publish = ["crates-io-mirror"]/'
edit "$dir/crates/internal/Cargo.toml" '/^description = /d'
run "$dir"
expect "a crate whose publish list names a crates-io mirror is skipped" 0 "$ordered" ""

dir=$(copy restricted-normal)
edit "$dir/crates/internal/Cargo.toml" 's/^publish = false$/publish = ["other"]/'
echo 'internal = { path = "../internal", version = "=0.0.0" }' >>"$dir/crates/beta/Cargo.toml"
run "$dir" --rules
expect "a normal dependency on a crate restricted to another registry fails" 1 "check-package: beta depends on internal, which is not published" ""

dir=$(copy stale-readme)
edit "$dir/crates/beta/Cargo.toml" 's/^description = .*/description = "A changed description"/'
run "$dir" --rules
expect "a description changed while its README did not fails" 1 "check-package: beta: README.md differs from the template" ""

dir=$(copy edited-readme)
echo 'A hand-written line.' >>"$dir/crates/beta/README.md"
run "$dir" --rules
expect "a hand-edited README fails" 1 "check-package: beta: README.md differs from the template" ""

dir=$(copy bin-only)
add_bin_crate "$dir" gamma
run "$dir" --rules
expect "a crate with only a binary target takes the README that has no API documentation link" 0 "check-package: ok" ""

dir=$(copy bin-only-library-readme)
add_bin_crate "$dir" gamma
readme_for gamma "A crate of the throwaway workspace" >"$dir/crates/gamma/README.md"
run "$dir" --rules
expect "a crate with only a binary target does not take the library README" 1 "check-package: gamma: README.md differs from the template" ""

dir=$(copy lib-and-bin)
echo 'fn main() {}' >"$dir/crates/beta/src/main.rs"
run "$dir" --rules
expect "a crate with a library and a binary keeps the library README" 0 "check-package: ok" ""

dir=$(copy lib-and-bin-bin-readme)
echo 'fn main() {}' >"$dir/crates/beta/src/main.rs"
readme_bin_for beta "A crate of the throwaway workspace" >"$dir/crates/beta/README.md"
run "$dir" --rules
expect "a crate with a library and a binary does not take the binary README" 1 "check-package: beta: README.md differs from the template" ""

dir=$(copy no-description)
edit "$dir/crates/beta/Cargo.toml" '/^description = /d'
run "$dir" --rules
expect "a crate with no description fails" 1 "check-package: beta has no description" ""

dir=$(copy no-license)
edit "$dir/crates/beta/Cargo.toml" '/^license = /d'
run "$dir" --rules
expect "a crate with no license fails" 1 "check-package: beta has no license" ""

dir=$(copy no-repository)
edit "$dir/crates/beta/Cargo.toml" '/^repository = /d'
run "$dir" --rules
expect "a crate with no repository fails" 1 "check-package: beta has no repository" ""

dir=$(copy readme-off)
edit "$dir/crates/beta/Cargo.toml" 's|^readme = .*|readme = false|'
run "$dir" --rules
expect "a crate that turns its README off fails" 1 "check-package: beta needs readme = \"README.md\"" ""

dir=$(copy readme-default)
edit "$dir/crates/beta/Cargo.toml" '/^readme = /d'
run "$dir" --rules
expect "a crate without the readme key packages cargo's default README.md" 0 "check-package: ok" ""

dir=$(copy other-readme)
edit "$dir/crates/beta/Cargo.toml" 's|^readme = .*|readme = "../../LICENSE-MIT"|'
run "$dir" --rules
expect "a crate whose readme is another file fails" 1 "check-package: beta needs readme = \"README.md\"" ""

dir=$(copy no-keywords)
edit "$dir/crates/beta/Cargo.toml" '/^keywords = /d'
run "$dir" --rules
expect "a crate with no keywords fails" 1 "check-package: beta has no keywords" ""

dir=$(copy many-keywords)
edit "$dir/crates/beta/Cargo.toml" 's/^keywords = .*/keywords = ["a", "b", "c", "d", "e", "f"]/'
run "$dir" --rules
expect "six keywords fail" 1 "check-package: beta has more than 5 keywords" ""

dir=$(copy long-keyword)
edit "$dir/crates/beta/Cargo.toml" 's/^keywords = .*/keywords = ["abcdefghijklmnopqrstu"]/'
run "$dir" --rules
expect "a 21-character keyword fails" 1 "check-package: beta has a keyword longer than 20 characters" ""

dir=$(copy no-categories)
edit "$dir/crates/beta/Cargo.toml" '/^categories = /d'
run "$dir" --rules
expect "a crate with no categories fails" 1 "check-package: beta has no categories" ""

dir=$(copy no-readme-file)
rm "$dir/crates/beta/README.md"
run "$dir" --rules
expect "a crate with no README.md file fails" 1 "check-package: beta lacks README.md" ""

dir=$(copy no-mit-link)
rm "$dir/crates/beta/LICENSE-MIT"
run "$dir" --rules
expect "a crate with no LICENSE-MIT fails" 1 "check-package: beta lacks LICENSE-MIT" ""

dir=$(copy no-apache-link)
rm "$dir/crates/alpha/LICENSE-APACHE"
run "$dir" --rules
expect "a crate with no LICENSE-APACHE fails" 1 "check-package: alpha lacks LICENSE-APACHE" ""

dir=$(copy dangling-link)
rm "$dir/LICENSE-MIT"
run "$dir" --rules
expect "a license link that points nowhere fails for each crate" 1 "check-package: alpha lacks LICENSE-MIT
check-package: beta lacks LICENSE-MIT" ""

dir=$(copy versioned-dev)
edit "$dir/crates/alpha/Cargo.toml" '/^beta = /d'
printf '\n[dev-dependencies]\nbeta = { path = "../beta", version = "=0.0.0" }\n' >>"$dir/crates/alpha/Cargo.toml"
run "$dir" --rules
expect "a dev-dependency on a workspace crate with a version fails" 1 "check-package: alpha dev-depends on beta with a version" ""

dir=$(copy versioned-dev-on-unpublished)
printf '\n[dev-dependencies]\ninternal = { path = "../internal", version = "=0.0.0" }\n' >>"$dir/crates/alpha/Cargo.toml"
run "$dir" --rules
expect "a dev-dependency on an unpublished crate with a version fails" 1 "check-package: alpha dev-depends on internal with a version" ""

dir=$(copy workspace-dev)
printf '[workspace.dependencies]\nbeta = { path = "crates/beta", version = "=0.0.0" }\n' >>"$dir/Cargo.toml"
edit "$dir/crates/alpha/Cargo.toml" '/^beta = /d'
printf '\n[dev-dependencies]\nbeta = { workspace = true }\n' >>"$dir/crates/alpha/Cargo.toml"
run "$dir" --rules
expect "a workspace = true dev-dependency that carries the pin fails" 1 "check-package: alpha dev-depends on beta with a version" ""

dir=$(copy path-only-cycle)
edit "$dir/crates/alpha/Cargo.toml" '/^beta = /d'
printf '\n[dev-dependencies]\nbeta = { path = "../beta" }\n' >>"$dir/crates/alpha/Cargo.toml"
echo 'alpha = { path = "../alpha", version = "=0.0.0" }' >>"$dir/crates/beta/Cargo.toml"
run "$dir"
expect "path-only dev-dependencies, one closing a cycle and one on an unpublished crate, pass" 0 \
  "check-package: cargo packaged in this order: alpha beta
check-package: ok" ""

dir=$(copy unpublished-normal)
echo 'internal = { path = "../internal", version = "=0.0.0" }' >>"$dir/crates/beta/Cargo.toml"
run "$dir" --rules
expect "a normal dependency on an unpublished crate fails" 1 "check-package: beta depends on internal, which is not published" ""

dir=$(copy versionless)
edit "$dir/crates/alpha/Cargo.toml" 's|^beta = .*|beta = { path = "../beta" }|'
run "$dir" --rules
expect "a normal dependency with no version fails" 1 "check-package: alpha depends on beta without a version" ""

dir=$(copy renamed)
edit "$dir/crates/alpha/Cargo.toml" 's|^beta = .*|gamma = { package = "beta", path = "../beta" }|'
run "$dir" --rules
expect "a renamed dependency is judged by the crate it names" 1 "check-package: alpha depends on beta without a version" ""

dir=$(copy unpackable)
insert_after "$dir/crates/beta/Cargo.toml" '^readme = ' 'include = ["Cargo.toml", "README.md", "LICENSE-*"]'
run "$dir" --rules
expect "--rules passes a package cargo cannot build, since it runs no cargo package" 0 "check-package: ok" ""
run "$dir"
keep_cargo_log "the full run fails on a package cargo cannot build, after cargo's error"
expect "the full run fails on a package cargo cannot build, after cargo's error" 1 "check-package: cargo package failed" ""

dir=$(copy no-publishable)
insert_after "$dir/crates/alpha/Cargo.toml" '^readme = ' 'publish = false'
edit "$dir/crates/alpha/Cargo.toml" '/^beta = /d'
insert_after "$dir/crates/beta/Cargo.toml" '^readme = ' 'publish = false'
run "$dir" --rules
expect "a workspace with no publishable crate fails" 2 "check-package: the workspace has no publishable crate" ""

status=0
CHECK_PACKAGE_MANIFEST=$work/absent/Cargo.toml "$script" >"$work/stdout" 2>"$work/stderr" || status=$?
stdout=$(cat "$work/stdout")
keep_cargo_log "a manifest that does not exist fails as an error"
expect "a manifest that does not exist fails as an error" 2 "check-package: cargo metadata failed" ""

for arguments in "--bogus" "--rules extra" "extra"; do
  status=0
  read -r -a words <<<"$arguments"
  "$script" "${words[@]}" >"$work/stdout" 2>"$work/stderr" || status=$?
  stdout=$(cat "$work/stdout")
  stderr=$(cat "$work/stderr")
  expect "the arguments [$arguments] print the usage" 2 "" "usage: scripts/check-package.sh [--rules]"
done

exit "$failed"
