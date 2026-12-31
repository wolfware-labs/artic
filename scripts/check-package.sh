#!/usr/bin/env bash
# Checks that the workspace's publishable crates can be packaged for crates.io. A crate is
# publishable when its `publish` key is absent or a list that names `crates-io`; `publish = false`,
# `publish = []` and a list naming only another registry are not. Each publishable crate needs a
# description, a license, a repository, a README.md as its readme (cargo's default when the file
# exists), one to five keywords of at most 20 characters, categories, and the files README.md,
# LICENSE-MIT and LICENSE-APACHE in its folder (a link must resolve to a file). Its README.md must
# equal, byte for byte, the template this script renders from the crate's name and description; a
# crate with no library or proc-macro target gets a template with an install line in place of the
# link to its API documentation. A normal or build dependency on a workspace crate has a version
# and names a publishable crate; a dev-dependency on a workspace crate has none, so packaging
# strips it.
# `--rules` stops after those rules. Without it, `cargo package --locked --allow-dirty` then
# packages every publishable crate with one `-p` each, which builds each package from its own
# files, and the order cargo packaged them in is printed. Cargo's output is printed (to stderr)
# only on a failure; every `check-package:` message goes to stdout.
# CHECK_PACKAGE_MANIFEST names another workspace's Cargo.toml (the self-test uses it).
# A broken rule or a package cargo refuses exits 1. A failed `cargo metadata`, a workspace with no
# publishable crate or a bad argument exits 2.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2

usage() {
  echo "usage: scripts/check-package.sh [--rules]" >&2
  exit 2
}

rules_only=0
case "$#:${1:-}" in
  0:) ;;
  1:--rules) rules_only=1 ;;
  *) usage ;;
esac

manifest=()
if [ -n "${CHECK_PACKAGE_MANIFEST:-}" ]; then
  manifest=(--manifest-path "$CHECK_PACKAGE_MANIFEST")
fi

work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT

if ! cargo metadata --locked --no-deps --format-version 1 ${manifest[@]+"${manifest[@]}"} \
  >"$work/metadata.json" 2>"$work/errors"; then
  cat "$work/errors" >&2
  echo "check-package: cargo metadata failed"
  exit 2
fi

render_readme() {
  printf '# %s\n\n%s\n\nPart of [artic](https://github.com/wolfware-labs/artic), a cross-platform UI framework. The [repository README](https://github.com/wolfware-labs/artic#readme) shows how the crates fit together, and the [API documentation](https://docs.rs/%s) covers this one.\n\n## License\n\nLicensed under either of the [MIT license](https://github.com/wolfware-labs/artic/blob/main/LICENSE-MIT) or the [Apache License, Version 2.0](https://github.com/wolfware-labs/artic/blob/main/LICENSE-APACHE), at your option.\n' "$1" "$2" "$1"
}

render_readme_bin() {
  printf '# %s\n\n%s\n\nPart of [artic](https://github.com/wolfware-labs/artic), a cross-platform UI framework. The [repository README](https://github.com/wolfware-labs/artic#readme) shows how the crates fit together. Install it with `cargo install %s`.\n\n## License\n\nLicensed under either of the [MIT license](https://github.com/wolfware-labs/artic/blob/main/LICENSE-MIT) or the [Apache License, Version 2.0](https://github.com/wolfware-labs/artic/blob/main/LICENSE-APACHE), at your option.\n' "$1" "$2" "$1"
}

publishable='def publishable: .publish == null or ((.publish | type) == "array" and (.publish | index("crates-io")) != null);'

problems=$(jq -r "$publishable"'
  def blank: . == null or . == "";
  . as $metadata
  | ($metadata.packages | map({ key: .name, value: . }) | from_entries) as $by
  | $metadata.packages
  | sort_by(.name)
  | map(select(publishable))[]
  | . as $package
  | (
      (if .description | blank then "\(.name) has no description" else empty end),
      (if .license | blank then "\(.name) has no license" else empty end),
      (if .repository | blank then "\(.name) has no repository" else empty end),
      (if .readme != "README.md" then "\(.name) needs readme = \"README.md\"" else empty end),
      (if (.keywords | length) == 0 then "\(.name) has no keywords" else empty end),
      (if (.keywords | length) > 5 then "\(.name) has more than 5 keywords" else empty end),
      (if any(.keywords[]; length > 20) then "\(.name) has a keyword longer than 20 characters" else empty end),
      (if (.categories | length) == 0 then "\(.name) has no categories" else empty end),
      (
        .dependencies[]
        | select(.path != null and $by[.name] != null)
        | if .kind == "dev" then
            if .req != "*" then "\($package.name) dev-depends on \(.name) with a version" else empty end
          elif ($by[.name] | publishable | not) then
            "\($package.name) depends on \(.name), which is not published"
          elif .req == "*" then
            "\($package.name) depends on \(.name) without a version"
          else empty end
      )
    )
' "$work/metadata.json")
status=$?
if [ "$status" -ne 0 ]; then
  echo "check-package: jq failed with status $status"
  exit 2
fi

fail=0
if [ -n "$problems" ]; then
  while IFS= read -r problem; do
    echo "check-package: $problem"
  done <<<"$problems"
  fail=1
fi

listing=$(jq -r "$publishable"'
  .packages
  | sort_by(.name)[]
  | select(publishable)
  | [.name, (.manifest_path | sub("/Cargo.toml$"; ""))]
  | @tsv
' "$work/metadata.json")
status=$?
if [ "$status" -ne 0 ]; then
  echo "check-package: jq failed with status $status"
  exit 2
fi

packages=()
while IFS=$'\t' read -r name directory; do
  [ -n "$name" ] || continue
  packages+=(-p "$name")
  for file in README.md LICENSE-MIT LICENSE-APACHE; do
    if [ ! -f "$directory/$file" ]; then
      echo "check-package: $name lacks $file"
      fail=1
    fi
  done
  if [ -f "$directory/README.md" ]; then
    description=$(jq -j --arg name "$name" '.packages[] | select(.name == $name) | .description // ""' \
      "$work/metadata.json")
    status=$?
    if [ "$status" -ne 0 ]; then
      echo "check-package: jq failed with status $status"
      exit 2
    fi
    library=$(jq -r --arg name "$name" \
      '.packages[] | select(.name == $name) | any(.targets[].kind[]; . == "lib" or . == "proc-macro")' \
      "$work/metadata.json")
    status=$?
    if [ "$status" -ne 0 ]; then
      echo "check-package: jq failed with status $status"
      exit 2
    fi
    if [ -n "$description" ]; then
      if [ "$library" = true ]; then
        render_readme "$name" "$description" >"$work/readme"
      else
        render_readme_bin "$name" "$description" >"$work/readme"
      fi
      cmp -s "$directory/README.md" "$work/readme"
      status=$?
      if [ "$status" -eq 1 ]; then
        echo "check-package: $name: README.md differs from the template"
        fail=1
      elif [ "$status" -ne 0 ]; then
        echo "check-package: cmp failed with status $status"
        exit 2
      fi
    fi
  fi
done <<<"$listing"

if [ "${#packages[@]}" -eq 0 ]; then
  echo "check-package: the workspace has no publishable crate"
  exit 2
fi
if [ "$fail" -ne 0 ]; then
  exit 1
fi
if [ "$rules_only" -eq 1 ]; then
  echo "check-package: ok"
  exit 0
fi

if ! cargo package --locked --allow-dirty --color never ${manifest[@]+"${manifest[@]}"} "${packages[@]}" \
  >"$work/package.log" 2>&1; then
  cat "$work/package.log" >&2
  echo "check-package: cargo package failed"
  exit 1
fi
order=$(sed -n 's/^ *Packaging \([^ ]*\) v.*/\1/p' "$work/package.log" | tr '\n' ' ')
status=$?
if [ "$status" -ne 0 ] || [ -z "$order" ]; then
  cat "$work/package.log" >&2
  echo "check-package: cargo's log names no packaged crate"
  exit 2
fi
echo "check-package: cargo packaged in this order: ${order% }"
echo "check-package: ok"
