#!/usr/bin/env bash
# Fails when a workflow or action step runs a cargo command without `--locked` (or `--frozen`) after
# the subcommand, so CI always builds the committed Cargo.lock, and when a workflow's top-level
# `permissions:` is missing or grants more than read (`{}`, `read-all`, `read` and `none` pass), so
# every job's token starts read-only whatever the repository setting and a job widens it. It
# fails closed: every subcommand needs the flag except those that never resolve dependencies (fmt,
# version, help, cargo with no subcommand and only a toolchain of letters, digits
# and `_ . -`, `--version`, `-V`, `--help` or `-h`, and machete with nothing before a lone `--` but
# plain paths and its switches that read no metadata: `--skip-target-dir`, `--fix`, `--no-ignore`,
# `--version`, `--help`, where a path holds only letters, digits and `_ . / : -`, and a backtick,
# parenthesis or brace is a word of its own; any other option or word may expand to
# `--with-metadata`, which runs cargo metadata and has no `--locked`, so it's flagged). cargo-fuzz
# has no lock flag, so `cargo fuzz` passes only as one whole line, read before the text is split at
# `;`, `&` and `|`: once its blanks are squeezed it must match `fuzz_line`: `cargo`, at most one
# `+toolchain`, `fuzz run` or `fuzz build`, plain target and corpus words, optionally ` -- ` and
# single-dash libFuzzer flags whose value is plain or one quoted `"$NAME"`, and optionally the
# redirect to `fuzz/artifacts/<name>.log` with the `|| { code=$?; echo "::error::..."; exit
# "$code"; }` group. Any other `cargo fuzz` is flagged. The fuzz lock is held by the
# `cargo metadata --locked --manifest-path fuzz/Cargo.toml` step that runs first in the same job;
# `working-directory:`, `cd` and `env -C` are not read here, as for every other case. The flag
# counts only before any word that may expand, so write it first: an option, toolchain or subcommand
# word with a character outside letters, digits and `_ . = + / : -` flags the call whatever follows
# (`cargo +$TC test --locked` can run `cargo +x build -- test --locked`, and
# `cargo +${{ matrix.rust }} build --locked` is flagged for that reason), and after the subcommand
# any word with a character outside that set (a variable, quote, glob, splat or redirection) hides
# every flag after it (`cargo test --locked -p "$crate"` passes, `cargo build $ARGS --locked`
# doesn't). run (and its alias r), rustc and rustdoc, alone or under a wrapper, pass the program
# every word from their first argument that isn't an option or an option's value, so there the flag
# must come before it
# (`cargo run --locked -p app --example smoke`, not `cargo run -q a --locked`). mutants takes the
# flag as `--cargo-arg=--locked`. A flag after a lone `--` goes to the program cargo runs, and one
# before the subcommand reaches only cargo's built-in commands, so neither counts. Reads every YAML
# file under .github, or the files given, with yq (mikefarah), aliases expanded.
#
# It reads every step twice, as bash and as sh, whatever its `shell:`, and flags a line either
# reading flags: `&>` and `>&` are redirects in bash, while sh ends the command at the `&`, so
# `cargo build --locked &>log cargo update` runs a second cargo call under sh.
#
# It reads `run:` text a word at a time: `#` at a word's start outside quotes begins a comment
# (`strip_comments`), then a backslash at a line's end joins the next line; each line, and the text
# between `;`, `&&`, `||`, `|` and `&`, is a command, checked from its first word whose name after
# the last `/` or `\` is `cargo` or `cargo.exe` in any letter case, so a prefix (`VAR=value`,
# `if`, `timeout 600`, a `(` or `$(`) or a path (`~/.cargo/bin/cargo`, `.\tools\cargo`) doesn't
# hide it, and an unquoted `cargo build` in an `echo` counts too. Not read: a cargo command inside
# quotes or a heredoc, cargo called by a quoted path (`"$HOME/.cargo/bin/cargo" build`), and scripts
# a step calls. It reads plain commands, not every shell form: a `#` right after `)`, `;`, `&` or
# `|` isn't taken for a comment, while one after an escaped blank, inside `$'...'` or in `${x# #}`
# is, and an apostrophe in a heredoc body leaves a quote open for the rest of the step. Separators
# and grouping characters split the text before quotes are read, so a quoted cargo word after a
# `;`, `|`, `&` or `(` (`echo "cargo build; cargo test"`) is flagged though the shell never runs
# it, a false alarm, and a split inside a quoted option value (`cargo --config "a;b" build`) leaves
# cargo with no subcommand, which is flagged too. The closing `)` or backtick of a substitution is
# read as part of the cargo call, so `v=$(cargo -V)` is flagged, a false alarm; `cargo version`
# outside a substitution passes. Its job is to catch a missing `--locked`; it isn't a shell parser.
set -uo pipefail
set -f
cd "$(dirname "$0")/.."
if [ "$#" -gt 0 ]; then
  paths=("$@")
else
  # `:(glob)` keeps `**` meaning any depth whatever GIT_*_PATHSPECS says.
  files=$(git ls-files -- ':(glob).github/**/*.yml' ':(glob).github/**/*.yaml')
  status=$?
  if [ "$status" -ne 0 ]; then
    echo "git ls-files failed with status $status"
    exit "$status"
  fi
  if [ -z "$files" ]; then
    echo "git ls-files found no YAML file under .github"
    exit 2
  fi
  IFS=$'\n' read -r -d '' -a paths <<<"$files"
fi

# A workflow is a file with `jobs`; a composite action has none and no token of its own. Its
# top-level token is `{}`, `read-all` or only `read` and `none` scopes; a job widens what it needs.
unscoped=$(yq eval --header-preprocess=false --no-doc '
  select(tag == "!!map" and has("jobs"))
  | (select(has("permissions") | not) | filename + ": no top-level permissions block"),
    (select(has("permissions"))
      | select(.permissions | ((tag == "!!str" and . != "read-all")
        or (tag == "!!map" and ([.[] | select(. != "read" and . != "none")] | length) > 0)
        or (tag != "!!str" and tag != "!!map")))
      | filename + ": top-level permissions grant more than read")
' "${paths[@]}")
status=$?
if [ "$status" -ne 0 ]; then
  echo "yq failed with status $status"
  exit "$status"
fi

# One line per `run:` string, steps and action inputs alike: file, line and the text in base64.
runs=$(yq eval --header-preprocess=false --no-doc '
  explode(.) | .. | select(tag == "!!map" and has("run")) | .run | select(tag == "!!str")
  | filename + "\t" + (line | tostring) + "\t" + (. | @base64)
' "${paths[@]}")
status=$?
if [ "$status" -ne 0 ]; then
  echo "yq failed with status $status"
  exit "$status"
fi

# Removes shell comments from `run:` text on stdin: a `#` at the start of a line or after a blank,
# outside single and double quotes. A backslash escapes the next character outside quotes and inside
# double quotes, never inside single quotes; a quote stays open across lines.
strip_comments() {
  awk '
    {
      out = ""
      n = length($0)
      for (i = 1; i <= n; i++) {
        c = substr($0, i, 1)
        if (c == "\\" && quote != "\047") {
          out = out c substr($0, i + 1, 1)
          i++
          continue
        }
        if (quote == "") {
          if (c == "#" && (i == 1 || substr($0, i - 1, 1) ~ /[ \t]/)) break
          if (c == "\"" || c == "\047") quote = c
        } else if (c == quote) {
          quote = ""
        }
        out = out c
      }
      print out
    }
  '
}

# Characters a word may hold to be read as written, with nothing the shell expands, quotes or
# escapes; `-` stays last so it isn't read as a range.
toolchain_chars='A-Za-z0-9_.-'
path_chars='A-Za-z0-9_./:-'
option_chars='A-Za-z0-9_.=+/:-'

# The one shape of a whole line that runs `cargo fuzz` without being flagged: see the header. The
# redirect and the group are the composite action's own, whose text holds no quote, backtick,
# backslash or variable but `$code`.
fuzz_line='^cargo( \+[A-Za-z0-9_.-]+)? fuzz (run|build)( [A-Za-z0-9_./][A-Za-z0-9_./-]*)*( --( -[A-Za-z_]+(=([A-Za-z0-9_.]+|"\$[A-Z_]+"))?)*)?( > fuzz/artifacts/[a-z_]+\.log 2>&1 \|\| \{ code=\$\?; echo "::error::[A-Za-z0-9_ .,;:()-]*\$code[A-Za-z0-9_ .,;:()-]*"; exit "\$code"; \})?$'

# Prints the lines of `$1` that are not a whole `cargo fuzz` line of the fixed shape, after the
# blanks of each are squeezed to one space and its ends trimmed. A line that matches is a complete
# known call, so the splitter never reads it; every other line goes on as written.
drop_fuzz_lines() {
  local line squeezed
  while IFS= read -r line; do
    squeezed=${line//$'\t'/ }
    while [[ $squeezed == *"  "* ]]; do
      squeezed=${squeezed//  / }
    done
    squeezed=${squeezed# }
    squeezed=${squeezed% }
    [[ $squeezed =~ $fuzz_line ]] || printf '%s\n' "$line"
  done <<<"$1"
}

# Whether a word after the subcommand may stand for other words once a shell reads it: it holds a
# character outside `option_chars`, so a variable, quote, glob, splat or redirection is never taken
# as plain. A flag after such a word may not reach cargo.
expands() {
  case "$1" in
    *[!$option_chars]*) return 0 ;;
  esac
  return 1
}

# Whether the cargo command in `words`, from the word after `cargo`, may resolve without the
# lockfile: 0 (a hit) when it may, 1 when it can't.
unlocked() {
  local -a words=("$@")
  local i=0 sub word skip unsafe=0
  while [ "$i" -lt "${#words[@]}" ]; do
    case "${words[i]}" in
      -Z | -C | --config | --color) skip=2 ;;
      [+-]*) skip=1 ;;
      *) break ;;
    esac
    for word in "${words[@]:i:skip}"; do
      case "$word" in
        *[!$option_chars]*) unsafe=1 ;;
      esac
    done
    i=$((i + skip))
  done
  [ "$unsafe" = 0 ] || return 0
  sub=${words[i]:-}
  if [ -z "$sub" ]; then
    for word in "${words[@]}"; do
      case "$word" in
        +*[!$toolchain_chars]*) return 0 ;;
        +* | --version | -V | --help | -h) ;;
        *) return 0 ;;
      esac
    done
    return 1
  fi
  case "$sub" in
    *[!$option_chars]*) return 0 ;;
  esac
  i=$((i + 1))
  case "$sub" in
    fmt | version | help) return 1 ;;
    machete)
      for word in "${words[@]:i}"; do
        [ "$word" != -- ] || break
        case "$word" in
          --skip-target-dir | --fix | --no-ignore | --version | --help) ;;
          -* | *[!$path_chars]*) return 0 ;;
        esac
      done
      return 1
      ;;
    fuzz) return 0 ;;
    mutants)
      while [ "$i" -lt "${#words[@]}" ] && [ "${words[i]}" != -- ]; do
        ! expands "${words[i]}" || return 0
        case "${words[i]}" in
          --cargo-arg=--locked | --cargo-arg=--frozen | -C--locked | -C--frozen) return 1 ;;
          --cargo-arg | -C)
            case "${words[i + 1]:-}" in
              --locked | --frozen) return 1 ;;
            esac
            ;;
        esac
        i=$((i + 1))
      done
      return 0
      ;;
  esac
  # run (and its alias r), rustc and rustdoc, and the same words under a wrapper (`cargo llvm-cov
  # --lcov r`, `cargo hack rustc`) wherever they stand, hand the program every word from the first
  # one that is neither an option nor an option's value; the value-taking options are those
  # `cargo <sub> --help` lists (1.99.1). Any of those words turns the rule on, which fails closed
  # when it is only a test filter or an option's value.
  local program_args=0 value_next=0
  case "$sub" in
    run | r | rustc | rustdoc) program_args=1 ;;
  esac
  for word in "${words[@]:i}"; do
    [ "$word" != -- ] || break
    ! expands "$word" || return 0
    case "$word" in
      --locked | --frozen) return 1 ;;
    esac
    if [ "$program_args" = 0 ]; then
      case "$word" in
        run | r | rustc | rustdoc)
          program_args=1
          continue
          ;;
      esac
    fi
    [ "$program_args" = 1 ] || continue
    if [ "$value_next" = 1 ]; then
      value_next=0
      continue
    fi
    case "$word" in
      -p | --package | --bin | --example | --test | --bench | -F | --features | -j | --jobs | \
        --profile | --target | --target-dir | -m | --manifest-path | --message-format | --color | \
        --config | -Z | --print | --crate-type | --output-format) value_next=1 ;;
      -*) ;;
      *) return 0 ;;
    esac
  done
  return 0
}

# Prints the commands of the text `$2` as the shell `$1` reads them. bash takes `&>` and `>&` as
# redirects, so they do not end a command, while sh ends it at their `&`; the lint reads every step
# both ways, as it never reads `shell:`.
split_commands() {
  local redirects='s/^//'
  [ "$1" != bash ] || redirects='s/&>/>/g;s/>&/>/g'
  printf '%s\n' "$2" | sed -e 's/&&/\n/g' -e 's/||/\n/g' -e "$redirects" -e 's/[;|&]/\n/g' -e 's/[(){}`]/ & /g'
}

hits=()
hit_keys=()
while IFS=$'\t' read -r file line encoded; do
  [ -n "$file" ] || continue
  text=$(printf '%s' "$encoded" | base64 -d)
  text=$(printf '%s\n' "$text" | strip_comments | sed -e ':a' -e '/\\$/{N;s/\\\n/ /;ba' -e '}')
  text=$(drop_fuzz_lines "$text")
  for reading in bash sh; do
    commands=$(split_commands "$reading" "$text")
    while IFS= read -r command; do
      read -r -a words <<<"$command"
      i=0
      while [ "$i" -lt "${#words[@]}" ]; do
        case "${words[i]##*[/\\]}" in
          [Cc][Aa][Rr][Gg][Oo] | [Cc][Aa][Rr][Gg][Oo].[Ee][Xx][Ee]) break ;;
        esac
        i=$((i + 1))
      done
      [ "$i" -lt "${#words[@]}" ] || continue
      if unlocked "${words[@]:i+1}"; then
        # A line is named once, by the first reading and command that flag it.
        named=0
        for key in "${hit_keys[@]:-}"; do
          [ "$key" != "$file:$line" ] || named=1
        done
        if [ "$named" = 0 ]; then
          hit_keys+=("$file:$line")
          hits+=("$file:$line: $(printf '%s' "${words[*]:i}")")
        fi
      fi
    done <<<"$commands"
  done
done <<<"$runs"

failed=0
if [ -n "$unscoped" ]; then
  echo "$unscoped"
  failed=1
fi
if [ "${#hits[@]}" -gt 0 ]; then
  echo "These cargo commands may resolve dependencies; add \`--locked\` (mutants: \`--cargo-arg=--locked\`):"
  printf '%s\n' "${hits[@]}"
  failed=1
fi
exit "$failed"
