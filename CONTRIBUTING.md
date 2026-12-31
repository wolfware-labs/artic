# Contributing to artic

Everyone taking part in the project is expected to follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems privately, as described in [SECURITY.md](SECURITY.md), never in a public issue.

## Setup

1. Install [rustup](https://rustup.rs).
2. Clone the repository. The toolchain version is pinned in `rust-toolchain.toml`, and `rustup` installs it with `rustfmt` and `clippy` the first time you run `cargo` in the repo.
   To make `git blame` skip the formatting-only commits listed in `.git-blame-ignore-revs`, run `git config blame.ignoreRevsFile .git-blame-ignore-revs` once in your clone. The setting applies to every worktree of the clone, and in a branch started before the file existed `git blame` fails with `could not open object name list` until that branch is rebased onto `main`. To remove the setting, run `git config --unset blame.ignoreRevsFile`. GitHub's blame view reads the file by itself.
3. Install the extra tools used below:

   ```sh
   cargo install cargo-deny cargo-insta --locked
   ```

The crate layout and the rules for dependencies between crates are in [docs/architecture.md](docs/architecture.md). The design is in [docs/spec/technical_spec.md](docs/spec/technical_spec.md).

## Checks

CI runs these on every pull request. Run them locally before pushing:

| Check | Command | CI job |
| --- | --- | --- |
| Build | `cargo build --workspace --all-targets` | Test (Windows, macOS, Ubuntu) |
| Tests | `cargo test --workspace`; on Linux, as a non-root user: the facade's hot reload test of a subfolder the watcher missed, and the `xaml_hot_reload/rewatch` bench, hide a folder with mode 0, which root can still read, so they fail as root | Test (Windows, macOS, Ubuntu) |
| Benches (each bench runs once, in criterion's test mode; it times nothing, so compare speed locally, base against branch) | `cargo bench --workspace --bench '*' -- --test` | Benches |
| Formatting | `cargo fmt --all --check` | Lint |
| Lints | `cargo clippy --workspace --all-targets -- -D warnings` | Lint |
| Facade lints | `cargo clippy -p artic --all-targets --all-features -- -D warnings`, then the same without `--all-features` (the runtime loader without `view-compiler`), then `cargo clippy -p artic --features view-compiler -- -D warnings` and the same with `--features view-loader` (each back end's feature alone) | Lint |
| Facade features | `cargo test -p artic --all-features` | Test (Ubuntu) |
| An app with only `xaml` | `cargo clippy -p artic-xaml-hot-reload-caller --all-targets -- -D warnings`, the same with `--features hot-reload` (hot reload on in a debug build without `testing`, which the fixture app turns on together with hot reload), and `scripts/check-normal-deps.sh Cargo.toml artic-xaml-hot-reload-caller '' artic-view-loader artic-xaml-lang notify` (run each alone so the fixture app cannot enable the loader) | Lint |
| Hot reload off | `cargo test -p artic-xaml-compiler-fixture-app --no-default-features` and `cargo clippy -p artic-xaml-compiler-fixture-app --all-targets --no-default-features -- -D warnings` (the fixture app's default `hot-reload` feature turns the facade's `xaml-hot-reload` on in the workspace runs; without it the app builds the facade with hot reload off, as an app does by default) | Test (Ubuntu), Lint |
| Hot reload on a code type (a code type's `create` builds from the file that names it; the fixture app's tests and bench sit behind its default `hot-reload` feature, so the workspace runs include them) | `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, the bench with `cargo bench -p artic-xaml-compiler-fixture-app --bench hot_reload -- --test` | Test (Windows, macOS, Ubuntu), Lint, Benches |
| Hot reload in release (hot reload runs only in debug builds: a release test binary with the feature on holds no views path, a direct `HotReload::start` starts no watcher, and the benches' `testing::start` does) | `cargo test --release -p artic -p artic-xaml-compiler-fixture-app --test release --test xaml_hot_reload_release`, then the same test command with `--profile release-o0` in place of `--release` (the optimizer deletes a dead string at opt-level 3, so only the second run fails when a gate is gone), and the same with `cargo clippy --release` and `-- -D warnings` (no debug run builds them) | Test (Ubuntu), Lint |
| Template part lookups in release | `cargo test --locked --release -p artic-element --test template_release` and `cargo clippy --locked --release -p artic-element --test template_release -- -D warnings` | Test (Ubuntu), Lint |
| The generated project (`cargo artic new`; its snapshot and format check run in every Test job, and this one builds it, plain and with hot reload, against this workspace) | `cargo test --locked -p artic-cli --test new -- --ignored` | Test (Ubuntu) |
| Loaded example | `cargo test -p artic-examples --features xaml-runtime --example loaded` and the same with `--release`. Test this package alone so the facade's tests cannot enable extra features. | Test (Ubuntu) |
| Example lints with the runtime loader | `cargo clippy -p artic-examples --features xaml-runtime --all-targets -- -D warnings` | Lint |
| Host examples | `cargo run -p artic-examples --example smoke` (with `ARTIC_SMOKE_FRAMES=60`), `--example frames` and `--example hello` (with `ARTIC_HELLO_SECONDS=3`) | Test (Windows, macOS, Ubuntu: under X11 and Wayland) |
| Layering | `cargo test -p docs-check --test layers` and `cargo deny check bans` | Docs, Test, Deny |
| UI-language neutral | `scripts/check-ui-neutral.sh` and its self-test, `scripts/test-check-ui-neutral.sh` | Lint |
| Checkout credentials (every `actions/checkout` sets `persist-credentials: false`; needs [yq](https://github.com/mikefarah/yq)) | `scripts/check-checkout-credentials.sh` and its self-test, `scripts/test-check-checkout-credentials.sh` | Lint |
| Locked cargo and token permissions (every cargo call in a `.github` `run:` passes `--locked`, mutants as `--cargo-arg=--locked`, before any word with a character outside letters, digits and `_ . = + / : -` (a safe-character allowlist: variables, quotes, globs and splats may expand), so write it first (`cargo +${{ matrix.rust }} build --locked` is flagged, since an expanding word can move the flag past a `--`), and for run (and its alias `r`), rustc and rustdoc, alone or under a wrapper (`cargo llvm-cov --lcov r`, `cargo hack rustc`), before the program's first argument, unless it never resolves: fmt, version, help, cargo with only a toolchain of letters, digits and `_ . -`, `--version`, `-V`, `--help` or `-h`, and `cargo machete` with only plain paths (letters, digits, `_ . / : -`) and its `--skip-target-dir`, `--fix`, `--no-ignore`, `--version` or `--help` (any other option may be `--with-metadata`, which has no `--locked`, so it's flagged), and a `cargo fuzz run` or `cargo fuzz build` that is a whole line of one fixed shape (at most one `+toolchain`, plain target and corpus words, single-dash libFuzzer flags after a `--`, and the fuzz action's own redirect to `fuzz/artifacts/<name>.log` with its `|| { ...; exit "$code"; }` group), since cargo-fuzz has no lock flag; any other `cargo fuzz`, an option before `fuzz` or a chain around it is flagged, and the `cargo metadata --locked` step holds the fuzz lock; any call with an option, toolchain or subcommand word holding characters outside letters, digits and `_ . = + / : -` is flagged, exempt subcommands too; every step is read as bash and as sh, whatever its `shell:`, and flagged if either reading flags it, since `&>` and `>&` are redirects in bash while sh ends the command at the `&`; every workflow has a top-level `permissions:` that grants only read (`{}`, `read-all`, or `read` and `none` scopes), and a job widens what it needs; a cargo call inside quotes or a heredoc, a `working-directory:`, `cd` or `env -C` that moves cargo to another folder, and scripts a step calls, aren't read (except a quoted cargo word after `;`, `|`, `&` or `(`, which is flagged though the shell never runs it), and some shell forms are misread (the script's header lists them); needs [yq](https://github.com/mikefarah/yq)) | `scripts/check-cargo-locked.sh` and its self-test, `scripts/test-check-cargo-locked.sh` | Lint |
| Hot reload dependencies (the facade's normal dependencies, for every target, with `--no-default-features --features xaml-runtime,testing`, hold neither `notify` nor `log`) | `scripts/check-normal-deps.sh Cargo.toml artic xaml-runtime,testing notify log` and its self-test, `scripts/test-check-normal-deps.sh` | Lint |
| Hot-reload build gates (release with `xaml-hot-reload` alone omits the watcher name `artic-hot-reload` and the overlay name `artic-reload-overlay`. Adding `testing` retains both. Debug with `xaml-runtime` alone omits the overlay name.) | `scripts/check-hot-reload-release.sh` and its self-test, `scripts/test-check-hot-reload-release.sh`, and the stand-in it compiles in the service's place linted with `cargo clippy --release -p artic --features xaml-hot-reload -- -D warnings` and tested with `cargo test --release -p artic-xaml-compiler-fixture-app --no-default-features --features artic/xaml-hot-reload --test release` (a view's `create` uses its compiled `build`) | Lint, Test (Ubuntu) |
| Release scripts (stamp, plan, tag, recheck, registry reads and publish, each in a throwaway repository with its own signing key and a fake registry; needs `pnpm install --frozen-lockfile --ignore-scripts` in `scripts/release`) | `node --test scripts/release/*.test.mjs` | Lint |
| Publishable crates (each has its metadata, a `README.md` equal to the template the script renders from the crate's name and description, `LICENSE-MIT` and `LICENSE-APACHE`, and no dev-dependency on a workspace crate carries a version) | `scripts/check-package.sh --rules` and its self-test, `scripts/test-check-package.sh`; `scripts/check-package.sh` alone also packages every publishable crate with cargo, which `release.yml` runs | Lint, release |
| Release workflow guards (the `release` job keeps its `if:`, environment, concurrency, permissions and guard step, and no other workflow reaches them; needs [yq](https://github.com/mikefarah/yq)) | `scripts/check-release-workflow.sh` and its self-test, `scripts/test-check-release-workflow.sh` | Lint |
| Unused dependencies (a dependency only generated code or a document's code block names goes in `[package.metadata.cargo-machete] ignored`, with the reason) | `cargo machete` ([cargo-machete](https://github.com/bnjbvr/cargo-machete)) | Lint |
| Docs | `cargo doc --workspace --no-deps` and `cargo doc -p artic --no-deps --all-features`, with `RUSTDOCFLAGS=-D warnings` | Docs |
| Code in documents | `cargo test -p docs-check` | Docs |
| Links in documents | `lychee --offline --include-fragments --root-dir "$PWD" '*.md' 'docs/**/*.md'` | Docs |
| Fuzz targets (each target runs for a minute on the seeds, and daily for 20 minutes in `fuzz.yml`; the job runs `scripts/fuzz-ci.sh`, and the commands in [Fuzzing](#fuzzing) run one by hand) | `cargo +<pinned nightly> fuzz run <target> ...` (see [Fuzzing](#fuzzing)) | Fuzz |
| The fuzz script, under stubs (a clean run, a crash, a missing key, a stale lock, a deadline, TERM and INT sent to the script, TERM sent to the shell that runs the action's run line, leftovers, every failure of the encrypt step, and that the script's own temp folder is the only one cargo writes to and `RUNNER_TEMP` holds only the encrypted file afterwards; needs `setpriv` from util-linux and `timeout` from GNU coreutils) | `scripts/test-fuzz-ci.sh` | Lint |
| The workflow files hold no fuzz output (no `fuzz run`, `fuzz/artifacts` or `artifact_prefix` under `.github`, read with continued lines joined; no `always()` or bare `cancelled()` in any letter case around the fuzz action; and the fuzz step runs `scripts/fuzz-ci.sh` with `exec`, so its traps run on a cancel or a timeout) | `scripts/check-fuzz-workflows.sh` and its self-test, `scripts/test-check-fuzz-workflows.sh` | Lint |
| Fuzz crate format, lints and tests | `cargo fmt --manifest-path fuzz/Cargo.toml --check`, `cargo clippy --locked --manifest-path fuzz/Cargo.toml --all-targets -- -D warnings` and `cargo test --locked --manifest-path fuzz/Cargo.toml --lib` | Fuzz |
| Fuzz lock is up to date, and the self-test of the drift check | `cargo metadata --locked --format-version 1 --manifest-path fuzz/Cargo.toml > /dev/null`, `scripts/test-check-fuzz-lock.sh` (the self-test) | Lint, Fuzz |
| Fuzz lock on the versions of the root lock (runs daily, not on a pull request: a root dependency bump may leave the fuzz lock behind until the refresh steps in [Fuzzing](#the-fuzz-lock) run) | `scripts/check-fuzz-lock.sh` | Fuzz daily |
| Dependency policy | `cargo deny check`, then `cargo deny --manifest-path fuzz/Cargo.toml check` for the fuzz lock, both from the repository root so `deny.toml` applies | Deny |
| Mutation testing | `git diff origin/main... > pr.diff`, then `cargo mutants --in-diff pr.diff --in-place`, with `ARTIC_REQUIRE_GPU=1` and `ARTIC_REQUIRE_DISPLAY=1` on a machine with a GPU or lavapipe and an X server (Xvfb or XWayland), since a skipped golden or window test catches no mutant. On a private Xvfb, also set `ARTIC_PRIVATE_DISPLAY=$DISPLAY` for the mutation run so the window test checks keyboard delivery. | petri/mutants |

On Windows PowerShell, set the docs flag with `$env:RUSTDOCFLAGS="-D warnings"` before running `cargo doc`.

The required status checks for `main` are `Test (windows-latest)`, `Test (macos-latest)`, `Test (ubuntu-latest)`, `Lint`, `Wasm`, `Docs`, `Deny`, `Fuzz`, `Benches`, `Coverage gate`, `petri/mutants` and `Socket Security: Pull Request Alerts`. The XAML conformance suite runs in each of the three required `Test` jobs. `Fuzz` runs each fuzz target for a minute on the pinned nightly ([Fuzzing](#fuzzing)). `Wasm` checks that the crates app code uses still build for `wasm32-unknown-unknown`, the web host's target ([web portability](docs/design/web-portability.md)). Socket checks the dependencies a pull request adds or changes for known vulnerabilities and supply-chain risks. `petri/mutants` comes from petri, which mutates the lines a pull request changes on its own runners and fails when a mutant survives, that is when no test fails with it; a mutant that makes the tests hang is listed and passes. On a pull request from a fork, petri runs nothing until an organization admin or a code owner comments `/petri run <full head sha>` naming the head, and then runs it without any token of the repository. A weekly workflow, `mutants-full.yml`, mutates the whole workspace on GitHub's runners. The Ubuntu job's `Test` step runs on lavapipe, a Vulkan driver on the CPU, and Xvfb, a virtual X server, with `ARTIC_REQUIRE_GPU=1` and `ARTIC_REQUIRE_DISPLAY=1`, so the goldens and the window test run there instead of skipping. The Windows job runs the goldens on lavapipe too, from Mesa's Windows build, since vello refuses the runners' WARP adapter; the macOS job runs them on the runners' Metal adapter. On Ubuntu the host examples run under Xvfb and again under weston, a Wayland compositor with no screen, where `smoke`'s log must name the display server it got and `frames`' the lavapipe adapter.

## Load measurements

Run `stress` on an idle Linux desktop with a real GPU. The limits in
[`stress-budgets.json`](crates/artic-examples/stress-budgets.json) come from the
[performance guide's laptop](docs/guide/performance.md). It uses a Core i9-11950H, Intel UHD
Graphics (TGL GT1), Mesa 26.2.4 and KDE Plasma on Wayland at 60 Hz. The window is 1280 by 800
logical units, or 2560 by 1600 pixels at scale 2. Keep it visible and leave it at that size.
Software renderers such as llvmpipe and lavapipe run on the CPU and can't set GPU budgets.

```sh
cargo build --locked --release -p artic-examples --bin stress
env -u WGPU_POWER_PREF -u VK_DRIVER_FILES -u VK_ICD_FILENAMES -u VK_LOADER_DRIVERS_DISABLE \
    WGPU_BACKEND=vulkan WGPU_ADAPTER_NAME=Intel VK_LOADER_DRIVERS_SELECT=intel_icd.json \
    "${CARGO_TARGET_DIR:-target}/release/stress" --runs 5
```

Allow about seven minutes after the build. Each window warms up for 5 seconds, changes 200
labels and one background each frame for 60 seconds, then sits idle for 5 seconds. The first
window primes the page cache. The next measures cold startup with shader caches disabled.
The last four run with caches enabled. Startup ends at the first presentation. The table
shows the cold run and the median of the warm runs. `--runs` accepts 3 through 50 and defaults
to 5, excluding the priming run. If the harness exits, the child quits at the next
presentation or finishes its idle phase.

Frame times include display pacing. Render times exclude the wait for the next swapchain
image. GPU percentiles count only completed timings. GPU times cover the scene draw and
exclude the copy into the swapchain image and its presentation.
Compare `gpu_samples` with `frames`.
CPU use is a percentage of one logical CPU. The memory rows show bytes at first presentation,
after warm-up and after the busy phase. PSS divides shared pages among their users. GPU
memory is the space the allocator reserves when the backend reports it.

The harness checks the GPU adapter name, driver version, driver settings, scale and size
against the file. The first refresh rate reported by the end of warm-up must be within
0.5 Hz of the reference. A missing rate fails the check.
The command exits with an error on a mismatch, a failed run or a required figure that is
missing or over budget. CI runs the example's unit tests. Run the window workload locally.

To reset the limits, check the adapter, driver and display against `machine`, then run the
command above on a quiet machine. Record the machine and date in `machine` and `set`. Use the
per-run JSON lines to compute each warm median. Multiply the frame, layout, record, render and
GPU percentiles, busy CPU and warm startup by 1.5. Multiply cold startup by 1.5 using the cold
run alone. Keep idle CPU at 1% and PSS growth since warm-up at 5%. Write the results to
`budgets` and the factors or fixed limits to `margins`. The harness prints the margins and
compares against the stored budgets directly.

## Binary size

To measure the cost of enabling `xaml-runtime`, build `hello` with and without it. Both builds compile the view ahead of time. To measure an app that uses the loader, compare `loaded` with the default build of `hello`. Both examples show the same greeting. The second comparison includes differences in the example code, such as the fallback window.

The facade's feature docs round stripped differences to the nearest 10 KB and unstripped differences to the nearest 50 KB (1 KB = 1,000 bytes). A restack needs a new measurement only if it would change a rounded figure.

Pull request #548 measured these release builds with rustc 1.99.1 on `x86_64-unknown-linux-gnu`. Each difference uses the default build of `hello` as its baseline.

| Example | Unstripped bytes | Added bytes | Stripped bytes | Added bytes after stripping |
| --- | ---: | ---: | ---: | ---: |
| `hello` (default) | 29,339,600 | 0 | 22,131,872 | 0 |
| `hello` with `xaml-runtime` | 30,085,176 | 745,576 | 22,533,792 | 401,920 |
| `loaded` with `xaml-runtime` | 30,540,568 | 1,200,968 | 22,903,552 | 771,680 |

Run these commands from the workspace root on Linux with GNU `strip` and `stat`. Start with an empty target directory because `x11-dl` embeds the host library path it gets from `pkg-config`, so reusing a build from before a system change can shift the result by about 128 bytes. Build one example at a time so the features of other packages stay out of the measurement. Save each binary before the next build can replace it.

```sh
bash -e <<'EOF'
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}"
bin="$CARGO_TARGET_DIR/release/examples"
out="$CARGO_TARGET_DIR/size"
mkdir -p "$out"

cargo build --locked --release -p artic-examples --example hello
cp "$bin/hello" "$out/hello-off"
cargo build --locked --release -p artic-examples --features xaml-runtime --example hello
cp "$bin/hello" "$out/hello-on"
cargo build --locked --release -p artic-examples --features xaml-runtime --example loaded
cp "$bin/loaded" "$out/loaded"

for name in hello-off hello-on loaded; do
    strip -o "$out/$name-stripped" "$out/$name"
done
for suffix in "" "-stripped"; do
    base=$(stat -c %s "$out/hello-off$suffix")
    for name in hello-on loaded; do
        size=$(stat -c %s "$out/$name$suffix")
        printf '%s%s added %d bytes\n' "$name" "$suffix" "$((size - base))"
    done
done
EOF
```

Record the exact sizes and differences here. Include the Rust version, target, profile, pull request and rounded differences in the facade's feature docs.

## Golden images

Rendering tests compare an image against a PNG checked in beside the test. On a mismatch, `<name>.actual.png` and `<name>.diff.png` land beside the golden, and CI keeps them as an artifact of the failed job (`goldens-Linux`, `goldens-Windows` or `goldens-macOS`). When a change to rendering is intended, write the new goldens with `ARTIC_UPDATE_GOLDENS=1 cargo test --workspace` on a machine with a GPU or lavapipe, review the PNGs in the pull request, and commit them. One set of goldens serves all three platforms, and the tests draw text with the fonts in `artic-test-fonts`, not the system's, so a golden that passes on one platform and fails on another shows a renderer difference: look at that job's diff before writing anything.

## Snapshot tests

Parser and compiler tests use [insta](https://insta.rs) snapshots. When a change alters a snapshot, the test fails and writes a `.snap.new` file next to it. Review and accept the changes with:

```sh
cargo insta review
```

Commit the updated `.snap` files with the change that caused them. Never commit `.snap.new` files.

## Adding a XAML conformance fixture

- For parser input, add a `.xaml` file under `crates/artic-xaml/tests/fixtures/valid/` or
  `invalid/`. A valid file must parse. It can still fail when the back ends resolve its types,
  members, or values.
- For compiler input, add a `.xaml` file under `crates/artic-xaml-lang/tests/fixtures/`. The suite
  discovers files in both fixture folders.
- For a fixture app view, add it under `crates/artic-xaml-lang/fixtures/app/src/views/` and add
  an `APP` row that builds it and provides its named handles. Use the fixture app to exercise
  code types through both back ends.

The lists and app rows live in `crates/artic-xaml-lang/fixtures/conformance/tests/conformance.rs`.
Add the path of a resolving parser or compiler fixture to `RESOLVES`, starting with the crate
name. The suite compares its serialized trees. Leave a failing fixture off that list to compare
its full rendered diagnostics. If the fixture names a code type that no linked crate declares,
add its path to `SKIPS` with the reason.

Run `cargo test -p artic-xaml-conformance`. A mismatch shows the fixture path and either a unified
tree diff or both diagnostic texts. Review any parser and compiler snapshots the fixture changes.

## Fuzzing

`fuzz/` is a [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz) crate with three targets over untrusted XAML. `xaml_parse` feeds bytes to `artic_xaml::parse` and renders what it reports. `xaml_markup` writes the bytes into one attribute value of a fixed root, so every value that starts with `{` reaches the markup extension parser. `xaml_load` loads the bytes with `artic::xaml::Loader` over the real controls, and checks that a failed load leaves the tree empty and reports at most the capped number of problems. The crate is a workspace of its own, built with a pinned nightly toolchain that the install commands below name, so `rust-toolchain.toml` stays on the stable toolchain. Each target reads only UTF-8 bytes, as every entry point takes `&str`, and the loader target loads text it already holds through `Loader::load` and calls no API that reads a file, so no input makes it read one.

Install the tools once:

```sh
rustup toolchain install nightly-2026-10-01 --profile minimal
cargo install --locked cargo-fuzz@0.13.2
```

Run a target from the repository root. cargo-fuzz stops when a corpus folder it is given does not exist, so make it first. The fixture folders are read-only seeds behind the writable `fuzz/corpus/<target>` folder, and `fuzz/seeds/xaml_markup` holds the markup target's seeds, attribute values copied from the fixtures:

```sh
mkdir -p fuzz/corpus/xaml_parse
cargo +nightly-2026-10-01 fuzz run xaml_parse fuzz/corpus/xaml_parse \
  crates/artic-xaml/tests/fixtures crates/artic-xaml-lang/tests/fixtures \
  -- -max_total_time=60 -max_len=65536 -timeout=10 -rss_limit_mb=2048 -malloc_limit_mb=512
```

`xaml_load` takes the same folders with `fuzz/corpus/xaml_load`, and `xaml_markup` takes `fuzz/corpus/xaml_markup` and `fuzz/seeds/xaml_markup`. CI uses these limits for every run: an input of at most 64 KiB, 10 seconds per input, 2 GiB of memory, and one allocation over 512 MiB is a crash. New fixtures under the two fixture folders become seeds with no other change. `fuzz/corpus/`, `fuzz/artifacts/` and `fuzz/coverage/` are ignored by git.

CI's `Fuzz` job runs each target for 60 seconds, and the `Fuzz daily` workflow (`fuzz.yml`, not required) for 20 minutes. When a run fails, the inputs that crashed are in the artifact `fuzz-artifacts`, encrypted to the maintainers' keys ([Decrypting a crash](#decrypting-a-crash)).

### A crash becomes a fixture

A crash in the parser or the loader is a security problem. The job log of a failed run shows only which target failed and its exit status. The input and the full output are in the artifact `fuzz-artifacts` for 5 days, encrypted to the maintainers' keys: the crashing inputs in `fuzz/artifacts/<target>/` and each run's output in `fuzz/artifacts/<target>.log`, in one archive. A maintainer [decrypts it](#decrypting-a-crash) and reports it through [SECURITY.md](SECURITY.md)'s private vulnerability report, the repository's Security tab and "Report a vulnerability", never in a public issue or pull request. The fixture and the fix go in the advisory's temporary private fork, and the steps below run there.

1. Reproduce it: `cargo +<pinned nightly> fuzz run <target> <path to the crash file>`, the file under `artifacts/<target>/` of the decrypted archive (for a run that is not of reviewed code, in the isolated environment that step 4 of [Decrypting a crash](#decrypting-a-crash) describes, and copy the crash file out as the copy-out bullet says).
2. Add the input as a fixture, as [Adding a XAML conformance fixture](#adding-a-xaml-conformance-fixture) says, under `crates/artic-xaml/tests/fixtures/invalid/<construct>/` (or `valid/`) with its snapshot. A crash of `xaml_markup` is an attribute value, so its fixture is the document the target parsed: `<Border xmlns="https://artic.rs/ui" xmlns:x="https://artic.rs/markup" Tag="..."/>` with `&`, `<`, `"`, tab, line feed and carriage return in the value written as `&amp;`, `&lt;`, `&quot;`, `&#9;`, `&#10;` and `&#13;` (`artic_fuzz::markup_view` builds it).
3. A timeout or out-of-memory crash also gets a test that bounds the time, beside the ones in `crates/artic-xaml/tests/limits.rs`, since a snapshot passes however slow the input is. A crash that only the loader reaches gets a test in `crates/artic/tests/xaml_load.rs` too.
4. Run the new tests and see them fail, then fix the code, then run the target on the crash file again.

When `Fuzz` fails on a pull request, the job log shows only which target failed and its exit code. Name the failed run in the pull request, or in a private report, and never attach an input to a public issue or pull request. A maintainer decrypts the artifact within its 5 days, reproduces the crash (as steps 2 to 4 of [Decrypting a crash](#decrypting-a-crash) say) and replies privately.

### Decrypting a crash

CI runs `scripts/fuzz-ci.sh`, which writes the runs' output to files, encrypts them when a run fails, and deletes the plaintext before any later step. A failed run packs `fuzz/artifacts` and encrypts the archive with [age](https://github.com/FiloSottile/age) to the public keys in `.github/actions/fuzz/recipients.txt`, so only a maintainer can read the artifact. A maintainer installs age from the distribution (`apt install age` on Ubuntu) and makes a key pair with `age-keygen`, which prints the public key line. Keep the private key in a password manager, never in the repository, a log or a chat.

To read a crash:

1. On the host, download and decrypt into two fresh, empty folders outside any checkout, so the key stays there. `ls -A "$folder"` must list only `fuzz-artifacts.tar.gz.age`: if it lists anything else, stop and delete the folder. Put your vault, item and field in place of `VAULT`, `ITEM` and `FIELD`:

   ```sh
   folder=$(mktemp -d)
   gh run download <run id> -R wolfware-labs/artic -n fuzz-artifacts -D "$folder"
   ls -A "$folder"
   plain=$(mktemp -d)
   age -d -i <(op read 'op://VAULT/ITEM/FIELD') -o "$plain/fuzz-artifacts.tar.gz" "$folder/fuzz-artifacts.tar.gz.age"
   ```

   The `<( )` is process substitution, which hands age the key without writing a file. Never use zsh's `=( )`, which writes a temporary file.
2. Find out what kind of run it was: `gh run view <run id> -R wolfware-labs/artic --json event,headBranch,headSha`. It is a run of reviewed code only when the event is `push`, `schedule` or `workflow_dispatch`, the branch is `main`, and `git merge-base --is-ancestor <headSha> origin/main` succeeds in an up-to-date clone: a manual run can use any branch, and a fork's pull request can come from a branch named `main`. Every other run, a pull request's included, is untrusted: go to step 4.
3. For a run of reviewed code, list the archive with `tar -tvzf "$plain/fuzz-artifacts.tar.gz"`, extract it on the host with `tar -xzf "$plain/fuzz-artifacts.tar.gz" -C "$plain"`, and reproduce the crash from a plain checkout of `<headSha>` with `cargo +<pinned nightly> fuzz run <target> "$plain/artifacts/<target>/<crash file>"`, as [A crash becomes a fixture](#a-crash-becomes-a-fixture) says.
4. For any other run, the run built its own code (build scripts, proc macros, fuzz crate), so reproducing the crash runs it. Do everything after the decrypt inside a throwaway VM or container that shares nothing with the host: no credentials in it (no password-manager session, SSH agent, or cloud or GitHub tokens), and no home folder, host checkout, Docker socket or host network. One rule covers what comes back: the host sees bytes from that run only through `cat -v` (or `od -c`), never through a pager, its preprocessor or options, or a terminal. So the environment runs with no terminal attached: no `-t` on the container, stdin from `/dev/null`, and the output of the build and of `cargo fuzz` redirected to a file, which you read on the host with `docker exec <container> cat <log> | cat -v`. Never attach an interactive host terminal to it, and destroy it when you are done.
   - Move the archive in still packed, list it with `tar -tvzf`, extract it only there, and make the checkout of the run's commit there. Never open that commit in an editor or build it on the host.
   - Right after the extraction, before you build or run anything there, copy out only the crash file, so the run's own code cannot swap it: one file, never a folder or the extracted tree, under the fixed name `crash-input` and not the archive's member name, into the private fork's checkout. On the host, check it with `test -f` and `test ! -L`, and `stat -c %s` must equal the size `tar -tvzf` listed and be at most 65,536 bytes, the runs' `-max_len` in `scripts/fuzz-ci.sh`; a larger file is not copied out. Read it on the host only with `cat -v`.
   - Install the pinned nightly and `cargo install --locked cargo-fuzz@0.13.2`, then run `cargo +<pinned nightly> fetch --locked --manifest-path fuzz/Cargo.toml`. While the network is up it must reach only the internet, never the host or the LAN. Then cut the network and run `cargo fuzz` with `CARGO_NET_OFFLINE=true`.

To add a maintainer, append their public key line to `recipients.txt` in a pull request that a maintainer merges. A change to `recipients.txt` needs the maintainer's merge, since it decides who can read the artifacts. With no key in the file, every `Fuzz` run fails at its start with an `::error::` line. The encryption binds the runs of reviewed code that step 2 defines. Any other run executes its own code before the encrypt step, so its artifact is only as trustworthy as its author: step 4.

### The fuzz lock

cargo-fuzz has no `--locked`, so `fuzz/Cargo.lock` is held in two ways. `cargo metadata --locked --manifest-path fuzz/Cargo.toml` fails when the lock is stale, in Lint and as the first call of `scripts/fuzz-ci.sh`, before any `cargo fuzz`. `scripts/check-fuzz-lock.sh` fails when a package both locks hold is at a version or a source the root lock lacks, so the fuzzer tests the versions the product ships. It runs in the `Fuzz daily` workflow, with its self-test in Lint, so a pull request that bumps a shared crate on the root lock passes, and the fuzz lock may stay behind until the refresh steps below run. Dependabot moves only `libfuzzer-sys` and `arbitrary` in the fuzz lock.

After a change to the root `Cargo.lock`, refresh the fuzz lock:

1. Run `cargo metadata --manifest-path fuzz/Cargo.toml > /dev/null`, which adds and removes packages in `fuzz/Cargo.lock`.
2. Run `scripts/check-fuzz-lock.sh`. For each package it names, run `cargo update --manifest-path fuzz/Cargo.toml -p <crate>@<fuzz version> --precise <root version>`.
3. Run the script again, and commit `fuzz/Cargo.lock`.

### Bumping the pins

Dependabot moves neither the nightly nor cargo-fuzz. To bump one, change the nightly date or the cargo-fuzz version in `.github/actions/fuzz/action.yml` (the install step) and `scripts/fuzz-ci.sh` (the build and the three runs), and in this section (the install commands, the example run and the reproduce step) together, after running each target on its seeds with `-runs=0` on the new pair.

## Errors

An error's message says what failed at its own layer and never formats its cause. The cause is `#[source]` (or `#[from]`, or the whole error is `transparent`), so a chain reporter such as `anyhow` prints each cause once. When a panic, a log line or a `main` shows an error, use `artic_core::error::Chain(&error)` to print the message and then each `source()`. A launcher's `main` returns `Result<(), artic::Report>` so Rust prints the same chain on failure.

## Dependencies

`deny.toml` defines the dependency policy. Dependencies must use one of the allowed licenses, come from crates.io, and have no open security advisories, including unsound ones in dependencies of dependencies. A weekly workflow, `advisories.yml`, checks the lockfile as well, since advisories appear without any change here. A new dependency that fails `cargo deny check` needs a discussion in its pull request before the policy changes.

A new dependency between workspace crates must follow the layers in [docs/architecture.md](docs/architecture.md). Update that document in the same pull request.

A dev-dependency on a workspace crate is written path-only, with its features after the path: `artic-core = { path = "../artic-core", features = ["testing"] }`, never `workspace = true` (a test crate, `artic-test` or `artic-test-fonts`, is the exception, since its entry in `[workspace.dependencies]` has no version). Packaging strips a path-only dev-dependency, so a crate that dev-depends on one that depends back on it, itself included, still packages. `scripts/check-package.sh --rules` refuses the other spelling.

## Releasing

The `release` workflow (`.github/workflows/release.yml`) cuts every release: run it by hand from `main` ("Run workflow", branch `main`). Nothing else tags or publishes.

- **The version** comes from the Conventional Commits since the newest signed tag `v<version>`: `feat` bumps the minor version, `fix` the patch, and while the major version is 0 a breaking change bumps the minor too. A range with no such commit makes no release. The first release counts from the signed seed tag `v0.0.0` on e4b21974, and is 0.1.0 when a `feat` or a breaking change follows it, 0.0.1 for fixes alone. The version stays 0.x until the API is stable.
- **The stamp.** `main` carries the placeholder `0.0.0` in `[workspace.package]` and in the `=0.0.0` pins of `[workspace.dependencies]`. `scripts/release/stamp.mjs` writes the release version into `Cargo.toml` and into both lock files (`Cargo.lock` and `fuzz/Cargo.lock`), so every cargo call keeps `--locked`. Never edit these versions by hand.
- **A dry run** is any pull request and any dispatch on another branch. `Release plan` and `Release build` run on every pull request and every dispatch, with no path filter, since a skipped job would satisfy a required check. They run with a read-only token, no environment and no secret: they stamp `0.0.0-dryrun.<run id>` and package every publishable crate with `scripts/check-package.sh`. The first dry run needs the seed tag (the checklist below).
- **A release** adds the `release` job on `main`. It waits for a reviewer to approve the `release` environment, checks that `main` and the tags did not move since the plan, signs and pushes the tag, stamps the tagged commit, publishes the crates that crates.io does not list yet, and creates the GitHub release, marked a pre-release while the major version is 0. `scripts/check-release-workflow.sh` keeps these guards in place, in the pull request that changes them.
- **A failed run** is finished by "Re-run failed jobs" or a new dispatch: the newest tag resumes, and the crates and the GitHub release the registries already have are skipped. A tag before the newest that is still incomplete stops the plan and prints the steps to finish it by hand or to abandon it, by adding its version to `scripts/release/abandoned.txt` in a pull request. A version is abandoned only while nothing of it is published: the plan refuses any abandoned tag it can reach whose crates or GitHub release exist, and offers abandoning an incomplete tag only when nothing of it is published; otherwise the release must be finished.
- **The first publish of the crates** meets crates.io's limit on new crates: a burst of 5, then one per 10 minutes. The 21 crates take about five runs, each started about 50 minutes after the last, unless the maintainer asks crates.io for a higher limit first (the checklist). Later releases only update existing crates and fit the limit for updates.
- **The command waits for the crates its template names.** `cargo artic new` writes a manifest that names `artic` and `artic-launch`, which cargo does not make `artic-cli` wait for. `scripts/release/publish.mjs` publishes the other missing crates first and `artic-cli` only when both are listed at the version; otherwise the run fails after the others, so no GitHub release is made, and a later run publishes it. That keeps a name in the gap between the first runs from being taken and pointed at by a published command. `scripts/release/template-dependencies.txt` lists the crates, and a test in `crates/artic-cli/src/new.rs` and one in `publish.test.mjs` compare it with the template's manifest.
- **Publishable crates.** A crate publishes unless its manifest says `publish = false`; the stubs and the test crates say it. A new crate must meet `scripts/check-package.sh --rules` (metadata, a `README.md` that equals the template the script renders from the crate's name and description, `LICENSE-MIT` and `LICENSE-APACHE`, path-only dev-dependencies on workspace crates, and a versioned `=0.0.0` pin in `[workspace.dependencies]` that the stamp rewrites) or say `publish = false`. The license files are symlinks to the root texts, which cargo copies into the package. To package locally, run `scripts/check-package.sh`, which takes a while: it builds every crate from its own files. On Windows, clone with `git config core.symlinks true` (and the permission to create symlinks) first; without it the links check out as text files and the script's file check fails, while builds and tests are unaffected. The release checks ask crates.io only about the publishable crates of the tree they plan or of the tag they read, and GitHub about the release `v<version>`. So once a crate is published, removing it or setting `publish = false` is safe only while every tag and GitHub release of its versions stays: a version whose tag is deleted and whose GitHub release is missing is not caught for a crate the tree no longer publishes.

### The maintainer's checklist

These settings live outside the repository, and a release needs each of them. The state is what was read on 2026-12-26, except the seed tag's, read on 2026-12-27.

- [ ] **The `release` environment** with required reviewers and a deployment branch policy of `main` only. Set both before `RELEASE_SIGNING_KEY` or `CARGO_REGISTRY_TOKEN` is added: an environment that a workflow names before it exists is created without protection. For a change to `release.yml`, whose run uses the pull request's own copy of the workflow, they are the only barrier, since that copy can loosen the workflow's `if:` and its guard steps. State: missing; the repository's only environment is `copilot`.
- [ ] **A tag ruleset on `v*`** that lets only the release job create release tags, so nobody can move or forge one by hand. State: missing; the repository has only branch rulesets.
- [ ] **The `RELEASE_SIGNING_KEY` secret** of the `release` environment, holding the release key whose public half `.github/release-signers` carries. The key is shared with the pavia project, so a leak or a rotation touches both projects' releases: a rotation updates both environments' secrets and both `.github/release-signers` files. It adds the new key's line and keeps the retired key's line with `valid-before="<the rotation time, UTC>"` added to its options, so the tags the retired key signed before then still pass the plan's check. `valid-before` does not stop the retired key from signing: git checks the window at the tag's own date, which whoever signs writes. A leaked key is removed from the file outright, not given a `valid-before`; its tags then fail the check. Before the next plan, a repository admin re-signs each tag it signed, on the same commit with the new key and with the tag's message kept, and force-pushes it: `git tag -l --format='%(contents)' <tag> | sed '/^-----BEGIN SSH SIGNATURE-----$/,$d' | git tag -f -s --cleanup=verbatim -F - <tag> '<tag>^{commit}'`, then `git push --force origin refs/tags/<tag>`. A published tag is never deleted; the plan refuses a version that crates.io or GitHub already holds, so a deleted or moved published tag stops every plan until an admin restores or re-signs it. The plan checks only the newest tag, the incomplete tag just before it and the abandoned tag the next version counts from, not every tag, so the re-sign is required for those before the next plan and keeps the older tags verifiable. On a release run (a dispatch on main) the plan refuses the version it picked when crates.io or GitHub already holds it, whatever tags exist; a dry run (a pull request, or a dispatch on another branch) does not read the registries for it. The release job's recheck refuses it again after the approval and before any tag or publish, so the plan's refusal is early feedback and the recheck is the last stop. A fork that still holds a tag from before it was re-signed fails `Release plan`, since the plan reads the fork's own tags on GitHub; its owner updates the fork by fetching the base repository's tags with `git fetch --tags --force <base>` and pushing them with `git push --force <fork> 'refs/tags/v*'`, or deletes the stale tag on the fork. State: missing, since the environment is.
- [ ] **The crates.io owner logins** in `scripts/release/owners.txt`: a publish fails when a crate has an owner outside that list. The file lists the login copied from the sibling project; set it to the accounts that own these crates. State: to confirm.
- [ ] **A bootstrap `CARGO_REGISTRY_TOKEN`** in the `release` environment, scoped to publish new crates, for the first publish only, and removed after it: crates.io's trusted publishing needs the crate to exist first. State: missing.
- [ ] **A trusted-publishing entry for each crate** (owner `wolfware-labs`, repository `artic`, workflow `release.yml`, environment `release`) once each of the 21 exists, so later releases need no stored token. State: no crate exists yet.
- [x] **The signed seed tag `v0.0.0`** on e4b21974, signed with the release key and pushed before the first dry run and before the tag ruleset exists. The first release is 0.1.0 when a `feat` or a breaking change follows it, 0.0.1 for fixes alone. State: pushed on 2026-12-27, an annotated tag on e4b21974 signed with the release key; `git ls-remote origin 'refs/tags/v0.0.0*'` shows it.
- [ ] **`Release plan` and `Release build`** as required checks of the "Protect main" ruleset, after the pull request that adds them merges, so a failing dry run blocks a merge. Require both: `Release build` is skipped, and so reports success, when `Release plan` fails, so a ruleset that required only `Release build` would let a failed plan merge. Before the ruleset requires them, open a test pull request from a fork and check that it passes both checks; the checks stay unrequired until it does. State: not required yet.
- [ ] **A higher new-crate limit** from crates.io (help@crates.io) for the publishing account, before the first publish. Without it, expect the reruns above. State: not requested.

## Issues and labels

Issues carry these labels:

| Prefix | Meaning | Example |
| --- | --- | --- |
| `kind/` | Kind of work: `feature`, `bug`, `test`, `infra`, `docs`, `spike`, `decision` (a design choice recorded before code is written), and `tracking` for a milestone's tracking issue | `kind/feature` |
| `area/` | The component the work touches, named without `artic-`; `area/workspace` for repo-wide changes | `area/core` |
| `platform/` | Only when the work is specific to a platform | `platform/android` |
| `release/` | Only on a tracking issue: the milestone's stage, `mvp`, `feature-complete` or `1.0` | `release/mvp` |

Reports from the issue forms also get `needs-triage` until a maintainer reviews them. Questions and ideas belong in [Discussions](https://github.com/wolfware-labs/artic/discussions).

Issues are grouped into milestones. Each milestone has one tracking issue, titled like the milestone, with the milestone's issues as its sub-issues and their suggested order. Its `release/` label names the milestone's stage. The roadmap on artic.rs keeps its own stage list in `src/data/stages.ts` in the artic-docs repository. Moving a milestone to another stage changes its tracker's label, the table in [the spec's Milestones section](docs/spec/technical_spec.md#milestones) and that list. The "Depends on" line in an issue lists what has to land first.

Closing an issue as completed asks [artic-docs](https://github.com/wolfware-labs/artic-docs) to file a docs issue for it, unless it is `kind/bug`, `kind/infra`, `kind/test` or `kind/tracking`. Add `docs-workaround` to an issue whose workaround or changed behavior users have to read about, before or after it closes. It then files a docs issue for a bug too, and for an issue closed as not planned, but never for `kind/infra`, `kind/test` or `kind/tracking`, or for an issue closed as a duplicate. An issue closed by its own author files nothing unless the author is on the team (a `wolfware-labs` member or a collaborator on artic) or the issue has `docs-workaround`. GitHub reports a member as on the team only when their membership is public.

## Pull requests

- Write the pull request title as a conventional commit (see below). Pull requests are squash merged, and the title becomes the commit on `main`.
- Keep one issue per pull request, and put `Closes #<number>` in the description.
- Keep unrelated changes out, including drive-by formatting.
- Add or update tests for the behavior you change.
- Update the docs and the spec when the change affects them.
- Make sure every check above passes.

## Commit messages

Pull request titles and commits follow [Conventional Commits](https://www.conventionalcommits.org):

```text
<type>(<scope>): <summary>
```

- `type` is one of `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `style` or `chore`.
- `scope` is the crate without the `artic-` prefix (`core`, `xaml`, `controls`), and can be left out for repo-wide changes.
- The summary is in the imperative mood ("add", "fix", "remove"), lowercase, at most 72 characters, with no trailing period.
- Add a body after a blank line when the change needs explaining: what changed and why, wrapped at 72 characters.
- Reference issues in the pull request description, not in the subject line.

```text
feat(layout): add Grid star sizing

Distribute the remaining space across star rows and columns in
proportion to their weights, after Auto and fixed sizes are measured.
```

Commits inside a pull request can be less formal, since only the title reaches `main`, but the same format keeps the history easy to read.

## Contributor License Agreement

Every contributor signs the [Contributor License Agreement](CLA.md) once. You keep the copyright to your contribution.

When you open your first pull request, a bot comments with a link to the agreement. Reply with the sentence it asks for, and the check passes. Pull requests cannot be merged until every author has signed.

## License

By contributing, you agree that your contributions are dual licensed under the MIT and Apache 2.0 licenses, as described in the [README](README.md#license).
