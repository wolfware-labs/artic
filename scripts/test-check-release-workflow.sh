#!/usr/bin/env bash
# Runs check-release-workflow.sh on copies of the real .github/workflows/release.yml, each changed
# by one yq edit that drops or loosens one guard of the release job (the trigger list, the
# permissions, the job list, the `if:`, the environment, the concurrency group, the guard step, the
# plan check, the checkout's pinned ref, no secret in it but the two release secrets) or one rule
# on the other jobs (no secrets context, the dry-run version), or lets another file or the
# workflow's own env or defaults reach the publishing job's environment, login or secrets. The
# real shape passes; each edit prints its own message and exits 1. A missing workflow and one yq
# cannot read exit 2.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
real=.github/workflows/release.yml
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0

prepare() {
  dir=$work/$1
  mkdir -p "$dir/workflows" && cp "$real" "$dir/workflows/release.yml" || {
    echo "$1: setting up its copy of $real failed"
    failed=1
    return 1
  }
}

expect() {
  local name=$1 dir=$2 want_status=$3 want_output=$4 output status
  output=$(scripts/check-release-workflow.sh "$dir")
  status=$?
  if [ "$status" -ne "$want_status" ] || [ "$output" != "$want_output" ]; then
    echo "$name: expected exit $want_status with:"
    echo "$want_output"
    echo "got exit $status with:"
    echo "$output"
    failed=1
  fi
}

apply() {
  local name=$1 expression=$2
  prepare "$name" || return
  if ! yq eval --inplace "$expression" "$dir/workflows/release.yml"; then
    echo "$name: the yq edit failed"
    failed=1
    return 1
  fi
}

edit() {
  local name=$1 want=$2 expression=$3
  apply "$name" "$expression" || return
  expect "$name" "$dir" 1 "check-release-workflow: $want"
}

other() {
  local name=$1 want_status=$2 want=$3 path=$4 text=$5
  prepare "$name" || return
  mkdir -p "$(dirname "$dir/$path")"
  printf '%s\n' "$text" >"$dir/$path"
  expect "$name" "$dir" "$want_status" "$want"
}

prepare real-shape && expect "the real shape passes" "$dir" 0 ""

on="on must be exactly workflow_dispatch and pull_request"
edit "a push trigger" "$on" '.on.push = {}'
edit "a pull_request_target trigger" "$on" '.on.pull_request_target = {}'
edit "a workflow_run trigger" "$on" '.on.workflow_run = {}'
edit "a workflow_call trigger" "$on" '.on.workflow_call = {}'
edit "no pull_request trigger" "$on" 'del(.on.pull_request)'
edit "a trigger given as a string" "$on" '.on = "push"'

edit "write permissions at the top" "the workflow's permissions must be empty" '.permissions = {"contents": "write"}'
edit "no top-level permissions" "the workflow's permissions must be empty" 'del(.permissions)'

jobs="jobs must be exactly plan, build and release"
plan_checkout="plan's checkout step must be exactly the pinned step"
build_checkout="build's checkout step must be exactly the pinned step"
plan_steps="plan's steps must be exactly checkout, toolchain, setup-node, install, compute and upload, in that order"
build_steps="build's steps must be exactly checkout, toolchain, setup-node and package, in that order"
edit "an extra job" "$jobs" '.jobs.extra = .jobs.plan'
edit "no build job" "$jobs" 'del(.jobs.build)'

edit "an environment on plan" "plan must not have an environment" '.jobs.plan.environment = "release"'
edit "an environment on build" "build must not have an environment" '.jobs.build.environment = "copilot"'
edit "id-token on build" "build's permissions must be exactly contents: read
check-release-workflow: build names a secret, the crates.io login or an id-token" '.jobs.build.permissions.id-token = "write"'
edit "contents write on plan" "plan's permissions must be exactly contents: read" '.jobs.plan.permissions.contents = "write"'
edit "no permissions on plan" "plan's permissions must be exactly contents: read" 'del(.jobs.plan.permissions)'
secrets="names a secret, the crates.io login or an id-token"
edit "the whole secrets context in plan" "plan $secrets
check-release-workflow: $plan_checkout" '.jobs.plan.steps[0].env.KEY = "${{ toJSON(secrets) }}"'
edit "a bracketed secret in build" "build $secrets
check-release-workflow: $build_checkout" '.jobs.build.steps[0].env.KEY = "${{ secrets['"'"'OTHER'"'"'] }}"'
edit "a bracketed release secret in build" "build $secrets
check-release-workflow: $build_checkout" \
  '.jobs.build.steps[0].env.KEY = "${{ secrets['"'"'RELEASE_SIGNING_KEY'"'"'] }}"'
edit "a top-level env that names a secret" "the workflow must have no top-level env or defaults" \
  '.env.KEY = "${{ secrets.RELEASE_SIGNING_KEY }}"'
edit "a top-level env" "the workflow must have no top-level env or defaults" '.env.KEY = "value"'
edit "top-level defaults" "the workflow must have no top-level env or defaults" '.defaults.run.shell = "bash"'
version="build's VERSION must be exactly: \${{ needs.plan.outputs.release == 'true' && needs.plan.outputs.version || format('0.0.0-dryrun.{0}', github.run_id) }}"
edit "the old dry-run version spelling" "$version" \
  '.jobs.build.env.VERSION = "${{ needs.plan.outputs.version || format('"'"'0.0.0-dryrun.{0}'"'"', github.run_id) }}"'
edit "no build version" "$version" 'del(.jobs.build.env.VERSION)'
edit "a release secret in plan" "plan names a secret, the crates.io login or an id-token
check-release-workflow: $plan_checkout" \
  '.jobs.plan.steps[0].env.KEY = "${{ secrets.RELEASE_SIGNING_KEY }}"'
edit "the crates.io login in build" "build names a secret, the crates.io login or an id-token
check-release-workflow: $build_steps" \
  '.jobs.build.steps += [{"uses": "rust-lang/crates-io-auth-action@v1"}]'

if_plan="plan must have no if: it runs on every pull request and dispatch"
if_build="build must have no if: it runs on every pull request and dispatch"
edit "a changes job added back" "$jobs" '.jobs.changes = {"runs-on": "ubuntu-latest", "steps": []}'
edit "an if on plan" "$if_plan" '.jobs.plan.if = "true"'
edit "a path skip on plan" "$if_plan" \
  '.jobs.plan.if = "${{ contains(github.event.pull_request.title, '"'"'release'"'"') }}"'
edit "an If key on build" "$if_build" '.jobs.build.If = "true"'
edit "a plan that needs a job" "plan must need no job" '.jobs.plan.needs = ["release"]'
edit "a build that needs nothing" "build must need plan" 'del(.jobs.build.needs)'
edit "a build that needs another job" "build must need plan" '.jobs.build.needs = ["plan", "release"]'
edit "a plan that continues on error" "plan must not set continue-on-error" '.jobs.plan.continue-on-error = true'
edit "a build that continues on error in mixed case" "build must not set continue-on-error" \
  '.jobs.build.Continue-On-Error = true'

plan_keys="plan's keys must be exactly name, runs-on, timeout-minutes, permissions, outputs and steps"
build_keys="build's keys must be exactly name, needs, runs-on, timeout-minutes, permissions, env and steps"
edit "a shell default on build" "$build_keys" '.jobs.build.defaults = {"run": {"shell": "true {0}"}}'
edit "a working directory default on plan" "$plan_keys" '.jobs.plan.defaults = {"run": {"working-directory": "/tmp"}}'
edit "a BASH_ENV on build" "build's env must hold only VERSION" '.jobs.build.env.BASH_ENV = "/tmp/x"'
edit "an env on plan" "$plan_keys" '.jobs.plan.env = {"X": "y"}'
edit "a container on build" "$build_keys" '.jobs.build.container = "ubuntu:24.04"'
edit "a strategy on plan" "$plan_keys" '.jobs.plan.strategy = {"matrix": {"x": [1]}}'
edit "services on build" "$build_keys" '.jobs.build.services = {"db": {"image": "postgres"}}'
edit "an unknown key on plan" "$plan_keys" '.jobs.plan.foo = 1'
edit "a re-cased Defaults on build" "$build_keys" '.jobs.build.Defaults = {"run": {"shell": "true {0}"}}'
edit "a re-cased Timeout-Minutes on plan" "$plan_keys
check-release-workflow: plan's timeout-minutes must be exactly 10" \
  '.jobs.plan.Timeout-Minutes = .jobs.plan.timeout-minutes | del(.jobs.plan.timeout-minutes)'

nopaths="the pull_request trigger must have no paths or paths-ignore"
edit "a pull_request paths filter" "$nopaths" '.on.pull_request.paths = ["scripts/**"]'
edit "a pull_request paths-ignore filter" "$nopaths" '.on.pull_request.paths-ignore = ["**.md"]'

edit "a loosened if" "release's if must be exactly: github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && needs.plan.outputs.release == 'true'" \
  '.jobs.release.if = "needs.plan.outputs.release == '"'"'true'"'"'"'
edit "no if" "release's if must be exactly: github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && needs.plan.outputs.release == 'true'" \
  'del(.jobs.release.if)'
edit "another environment" "release must use the release environment" '.jobs.release.environment = "staging"'
edit "no environment" "release must use the release environment" 'del(.jobs.release.environment)'
edit "cancelling concurrency" "release's concurrency must be group release without cancel-in-progress" \
  '.jobs.release.concurrency.cancel-in-progress = true'
edit "no concurrency" "release's concurrency must be group release without cancel-in-progress" 'del(.jobs.release.concurrency)'
edit "a release without id-token" "release's permissions must be exactly contents: write and id-token: write" \
  'del(.jobs.release.permissions.id-token)'
edit "a release with another permission" "release's permissions must be exactly contents: write and id-token: write" \
  '.jobs.release.permissions.actions = "write"'
edit "a release that does not need build" "release must need plan and build" '.jobs.release.needs = ["plan"]'
edit "a release that continues on error" "release must not set continue-on-error" '.jobs.release.continue-on-error = true'

guard="release's first step must be the guard step, exactly"
second="release's second step must be the plan check, exactly"
edit "no guard step" "$guard
check-release-workflow: $second" 'del(.jobs.release.steps[0])'
edit "a changed guard" "$guard" '.jobs.release.steps[0].run = "true"'
edit "a guard that may be skipped" "$guard" '.jobs.release.steps[0].if = "false"'
edit "a guard that continues on error" "$guard" '.jobs.release.steps[0].continue-on-error = true'
edit "no plan check" "$second" 'del(.jobs.release.steps[1])'
edit "a changed plan check" "$second" '.jobs.release.steps[1].run = "true"'
edit "a plan check that may be skipped" "$second" '.jobs.release.steps[1].if = "false"'

checkout="release must check out exactly once, with ref \${{ github.sha }}"
edit "a checkout of the planned head" "$checkout" '.jobs.release.steps[2].with.ref = "${{ needs.plan.outputs.head }}"'
edit "a checkout with no ref" "$checkout" 'del(.jobs.release.steps[2].with.ref)'
edit "a second checkout" "$checkout" '.jobs.release.steps += [.jobs.release.steps[2]]'

compute='(.jobs.plan.steps[] | select(.id == "compute") | .run)'
pinned="plan's compute step must be exactly the pinned step"
edit "a plan step that drops the release flag" "$pinned" "$compute"' |= sub("\n *plan_args\\+=\\(--release\\)"; "")'
edit "a plan step that drops the ref test" "$pinned" "$compute"' |= sub(" && \"\\$GITHUB_REF\" == refs/heads/main"; "")'
edit "a plan step that drops the event test" "$pinned" "$compute"' |= sub("\"\\$GITHUB_EVENT_NAME\" == workflow_dispatch && "; "")'
edit "a plan step that sets release again after the decision" "$pinned" "$compute"' |= sub("fi\n(scripts)"; "fi\nrelease=false\n$1")'
edit "a plan step that calls the plan without its arguments" "$pinned" "$compute"' |= sub("\\$\\{plan_args\\[@\\]\\}"; "$$BRANCH")'
edit "a plan step that calls the plan twice" "$pinned" "$compute"' |= sub("\nhead="; "\nscripts/release/plan.sh main\nhead=")'
edit "a plan step with a true before the plan_args assignment" "$pinned" "$compute"' |= sub("\nscripts/release/plan\\.sh"; "\ntrue; plan_args=(\"$$BRANCH\")\nscripts/release/plan.sh")'
edit "a plan step that unsets a plan argument" "$pinned" "$compute"' |= sub("\nscripts/release/plan\\.sh"; "\nunset '"'"'plan_args[1]'"'"'\nscripts/release/plan.sh")'
edit "a plan step that declares plan_args again" "$pinned" "$compute"' |= sub("\nscripts/release/plan\\.sh"; "\ndeclare -a plan_args=(\"$$BRANCH\")\nscripts/release/plan.sh")'
edit "a plan step that runs the plan directly" "$pinned" "$compute"' |= sub("\nscripts/release/plan\\.sh"; "\nnode scripts/release/next.mjs --branch main\nscripts/release/plan.sh")'
edit "a plan step that exports release" "$pinned" "$compute"' |= sub("\nscripts/release/plan\\.sh"; "\nexport release=false\nscripts/release/plan.sh")'
edit "a plan step with a comment line" "$pinned" "$compute"' |= sub("\nscripts/release/plan\\.sh"; "\n# note\nscripts/release/plan.sh")'
edit "a plan step without its final newline" "$pinned" "$compute"' |= sub("\n$"; "")'
edit "a plan with no compute step" "$pinned" '(.jobs.plan.steps[] | select(.id == "compute") | .id) = "other"'
step='(.jobs.plan.steps[] | select(.id == "compute")'
edit "a compute step that may be skipped" "$pinned" "$step | .if) = \"false\""
edit "a compute step that continues on error" "$pinned" "$step | .continue-on-error) = true"
edit "a compute step with another source repository" "$pinned" "$step | .env.SOURCE_REPO) = \"other/repo\""

package='(.jobs.build.steps[] | select(.name == "Stamp and package the crates")'
package_pinned="build's package step must be exactly the pinned step"
edit "a package step that may be skipped" "$package_pinned" "$package | .if) = \"false\""
edit "a package step that continues on error" "$package_pinned" "$package | .continue-on-error) = true"
edit "a package step that skips the packaging" "$package_pinned" "$package | .run) |= sub(\"scripts/check-package.sh\\n\"; \"\")"
edit "no package step" "$package_pinned" "$package | .name) = \"Package\""

plan_swap='.jobs.plan.steps = [.jobs.plan.steps[0], .jobs.plan.steps[2], .jobs.plan.steps[1], .jobs.plan.steps[3], .jobs.plan.steps[4], .jobs.plan.steps[5]]'
plan_insert='.jobs.plan.steps = [.jobs.plan.steps[0], .jobs.plan.steps[1], .jobs.plan.steps[2], .jobs.plan.steps[3], {"name": "x", "run": "true"}, .jobs.plan.steps[4], .jobs.plan.steps[5]]'
sha=3d3c42e5aac5ba805825da76410c181273ba90b1
edit "a step added before compute" "$plan_steps" "$plan_insert"
edit "a step removed from build" "$build_steps" 'del(.jobs.build.steps[2])'
edit "plan's toolchain and setup-node swapped" "plan's toolchain step must be exactly the pinned step
check-release-workflow: plan's setup-node step must be exactly the pinned step" "$plan_swap"
edit "a changed install command" "plan's install step must be exactly the pinned step" '.jobs.plan.steps[3].run |= sub(" --frozen-lockfile"; "")'
edit "a checkout of another ref on build" "$build_checkout" '.jobs.build.steps[0].with.ref = "${{ github.sha }}"'
edit "an upload without its if" "plan's upload step must be exactly the pinned step" 'del(.jobs.plan.steps[5].if)'
edit "a checkout pinned to a tag" "$plan_checkout" '.jobs.plan.steps[0].uses = "actions/checkout@v7"'
edit "a checkout of another action" "$plan_checkout" ".jobs.plan.steps[0].uses = \"someone/checkout@$sha\""
apply "a Dependabot SHA bump passes" '.jobs.plan.steps[0].uses = "actions/checkout@aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"' &&
  expect "a Dependabot SHA bump passes" "$dir" 0 ""
edit "a renamed plan with release taking Release plan" "plan's name must be exactly Release plan
check-release-workflow: release must not take the name of a required check" \
  '.jobs.plan.name = "Plan" | .jobs.release.name = "Release plan"'
edit "a renamed build with release taking Release build" "build's name must be exactly Release build
check-release-workflow: release must not take the name of a required check" \
  '.jobs.build.name = "Build" | .jobs.release.name = "Release build"'
edit "release taking a required name" "release must not take the name of a required check" '.jobs.release.name = "release build"'
edit "plan on another runner" "plan must run on ubuntu-latest" '.jobs.plan.runs-on = "self-hosted"'
edit "a changed build timeout" "build's timeout-minutes must be exactly 60" '.jobs.build.timeout-minutes = 5'
edit "a changed plan output" "plan's outputs must be exactly the pinned map" \
  '.jobs.plan.outputs.sha = "${{ steps.compute.outputs.head }}"'

release_secret="release names a secret other than RELEASE_SIGNING_KEY and CARGO_REGISTRY_TOKEN"
edit "another secret in release" "$release_secret" '.jobs.release.env.X = "${{ secrets.OTHER }}"'
edit "another secret in release in upper case" "$release_secret" '.jobs.release.env.X = "${{ SECRETS.OTHER }}"'
edit "the whole secrets context in release" "$release_secret" '.jobs.release.env.X = "${{ toJSON(secrets) }}"'
edit "a bracketed secret in release" "$release_secret" \
  '.jobs.release.env.X = "${{ secrets['"'"'RELEASE_SIGNING_KEY'"'"'] }}"'
edit "a longer secret name in release" "$release_secret" '.jobs.release.env.X = "${{ secrets.RELEASE_SIGNING_KEY_X }}"'
edit "a secrets key in release" "$release_secret" '.jobs.release.secrets = "inherit"'
edit "the word secrets in a release step name" "$release_secret" '.jobs.release.steps[3].name = "Read the secrets"'
apply "a re-cased release secret passes" '.jobs.release.env.X = "${{ SECRETS.Release_Signing_Key }}"' &&
  expect "a re-cased release secret passes" "$dir" 0 ""
# A control character before the word is an escape (\t, \n, \r) in JSON text, which has no word
# boundary before `secrets`; the value reaches yq through the environment so the byte is kept.
tab=$'${{\tsecrets.OTHER }}'
newline=$'echo ${{\nsecrets.OTHER }}'
cr=$'${{\rsecrets.OTHER }}'
step_edit='.jobs.JOB.steps += [{"name": "x", "run": strenv(V)}] | (.jobs.JOB.steps[-1].run | style) = "literal"'
V=$tab edit "a tab before secrets in release" "$release_secret" '.jobs.release.env.X = strenv(V)'
V=$newline edit "a newline before secrets in a release step" "$release_secret" "${step_edit//JOB/release}"
V=$cr edit "a carriage return before secrets in release" "$release_secret" '.jobs.release.env.X = strenv(V)'
V=$tab edit "a tab before secrets in plan" "plan $secrets
check-release-workflow: $plan_checkout" '.jobs.plan.steps[0].env.X = strenv(V)'
V=$newline edit "a newline before secrets in a build step" "build $secrets
check-release-workflow: $build_steps" "${step_edit//JOB/build}"
V=$cr edit "a carriage return before secrets in build" "build $secrets
check-release-workflow: $build_checkout" '.jobs.build.steps[0].env.X = strenv(V)'
V=$'${{\tsecrets.RELEASE_SIGNING_KEY }}' apply "a tab before an allowed release secret passes" '.jobs.release.env.X = strenv(V)' &&
  expect "a tab before an allowed release secret passes" "$dir" 0 ""

other "an environment release elsewhere" 1 "check-release-workflow: workflows/other.yml names the release environment" \
  workflows/other.yml $'jobs:\n  x:\n    environment: release\n    runs-on: ubuntu-latest\n    steps: []'
other "an environment mapping elsewhere" 1 "check-release-workflow: workflows/other.yml names the release environment" \
  workflows/other.yml $'jobs:\n  x:\n    environment:\n      name: Release\n    runs-on: ubuntu-latest\n    steps: []'
other "the login action elsewhere" 1 "check-release-workflow: workflows/other.yml uses the crates.io login action" \
  workflows/other.yml $'jobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: rust-lang/crates-io-auth-action@v1'
other "the signing key elsewhere" 1 "check-release-workflow: workflows/other.yml names a release secret" \
  workflows/other.yml $'jobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ secrets.RELEASE_SIGNING_KEY }}'
other "the registry token elsewhere" 1 "check-release-workflow: workflows/other.yml names a release secret" \
  workflows/other.yml $'jobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ secrets.CARGO_REGISTRY_TOKEN }}'
other "the login action in a composite action" 1 "check-release-workflow: actions/x/action.yml uses the crates.io login action" \
  actions/x/action.yml $'runs:\n  using: composite\n  steps:\n    - uses: rust-lang/crates-io-auth-action@v1'
other "another workflow taking Release plan" 1 "check-release-workflow: workflows/other.yml takes the name of a required check" \
  workflows/other.yml $'jobs:\n  x:\n    name: Release plan\n    runs-on: ubuntu-latest\n    steps: []'
other "another workflow taking release build with spaces" 1 "check-release-workflow: workflows/other.yml takes the name of a required check" \
  workflows/other.yml $'jobs:\n  x:\n    name: "  release build "\n    runs-on: ubuntu-latest\n    steps: []'
other "another environment elsewhere passes" 0 "" \
  workflows/other.yml $'jobs:\n  x:\n    environment: copilot\n    runs-on: ubuntu-latest\n    steps: []'

other "an ENVIRONMENT env variable elsewhere passes" 0 "" \
  workflows/other.yml $'jobs:\n  x:\n    env:\n      ENVIRONMENT: release\n    runs-on: ubuntu-latest\n    steps: []'
other "an environment action input elsewhere passes" 0 "" \
  workflows/other.yml $'jobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/setup-node@v6\n        with:\n          environment: release'

other "the signing key elsewhere in lower case" 1 "check-release-workflow: workflows/other.yml names a release secret" \
  workflows/other.yml $'jobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ secrets.release_signing_key }}'
other "the registry token elsewhere in lower case" 1 "check-release-workflow: workflows/other.yml names a release secret" \
  workflows/other.yml $'jobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ secrets.cargo_registry_token }}'
other "the login action elsewhere in mixed case" 1 "check-release-workflow: workflows/other.yml uses the crates.io login action" \
  workflows/other.yml $'jobs:\n  x:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: Rust-Lang/Crates-IO-Auth-Action@v1'
other "an Environment key elsewhere" 1 "check-release-workflow: workflows/other.yml names the release environment" \
  workflows/other.yml $'jobs:\n  x:\n    Environment: release\n    runs-on: ubuntu-latest\n    steps: []'
other "an environment Name key elsewhere" 1 "check-release-workflow: workflows/other.yml names the release environment" \
  workflows/other.yml $'jobs:\n  x:\n    environment:\n      Name: release\n    runs-on: ubuntu-latest\n    steps: []'

edit "an upper-case secrets context in plan" "plan $secrets
check-release-workflow: $plan_checkout" '.jobs.plan.steps[0].env.KEY = "${{ SECRETS.OTHER }}"'
edit "the crates.io login in build in mixed case" "build $secrets
check-release-workflow: $build_steps" \
  '.jobs.build.steps += [{"uses": "Rust-Lang/Crates-IO-Auth-Action@v1"}]'
edit "an upper-case id-token on build" "build's permissions must be exactly contents: read
check-release-workflow: build $secrets" '.jobs.build.permissions.ID-TOKEN = "write"'
edit "an Environment key on plan" "plan must not have an environment" '.jobs.plan.Environment = "release"'
edit "an Environment key on build" "build must not have an environment" '.jobs.build.Environment = "release"'
edit "a pull_request Paths filter" "$nopaths" '.on.pull_request.Paths = ["x"]'
edit "a top-level Env" "the workflow must have no top-level env or defaults" '.Env.KEY = "value"'
edit "a release that continues on error in mixed case" "release must not set continue-on-error" \
  '.jobs.release.Continue-On-Error = true'
edit "a second checkout with an upper-case uses" "$checkout" '.jobs.release.steps += [{"Uses": "actions/checkout@v7"}]'

prepare missing && rm "$dir/workflows/release.yml" &&
  expect "a missing workflow" "$dir" 2 "check-release-workflow: $dir/workflows/release.yml is missing"
prepare unreadable && printf 'a: [\n' >"$dir/workflows/release.yml" &&
  expect "a workflow yq cannot read" "$dir" 2 "check-release-workflow: yq failed with status 1"
prepare empty && : >"$dir/workflows/release.yml" &&
  expect "an empty workflow" "$dir" 1 "check-release-workflow: on must be exactly workflow_dispatch and pull_request
check-release-workflow: the workflow's permissions must be empty
check-release-workflow: jobs must be exactly plan, build and release"

exit "$failed"
