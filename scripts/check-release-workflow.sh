#!/usr/bin/env bash
# Fails unless .github/workflows/release.yml keeps every guard of the publishing job, and no other
# workflow or action reaches what that job holds. An allowlist: the workflow's triggers are exactly
# workflow_dispatch and pull_request, its permissions start empty, and it has no top-level env or
# defaults. Its jobs are exactly plan, build and release. Plan and build have read-only contents, no
# environment, no `if:` and no continue-on-error, so a dry run is never skipped and a skipped job
# never satisfies a required check; plan needs no job and build needs plan. The key set of plan and
# of build is an exact allowlist, and build's env holds only VERSION. They have no reference to the
# secrets context, the signing key, the registry token, the crates.io login or an id-token; build
# stamps the dry-run version unless a release was planned. Plan's compute step is pinned as a whole
# step, which includes the decision of `release` and the `--release` call, and build's package step
# is pinned as a whole step too. Release has the exact `if:`, the release environment, its
# concurrency group, contents and id-token write, the guard step and the plan check as its first two
# steps with their exact text, one checkout at ref `${{ github.sha }}`, and no secret but
# `secrets.RELEASE_SIGNING_KEY` and `secrets.CARGO_REGISTRY_TOKEN`. No other YAML file under .github
# names the release environment, uses the crates.io login action or names the signing key or the
# registry token. The exact strings are on purpose: a re-spelled but equal condition fails, and the
# fix is to keep the one spelling. The checks that refuse what they find match names and keys in any
# case, since GitHub reads secret names without regard to case, and they read the decoded strings
# and keys, not the YAML's serialized text, where a tab or newline escape hides the word boundary.
# Reads the YAML with yq (mikefarah) and jq. Checks .github, or the folder given as the first
# argument (scripts/test-check-release-workflow.sh). A missing workflow, a yq or jq failure exits 2.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2
github=${1:-.github}
workflow=$github/workflows/release.yml
if [ ! -f "$workflow" ]; then
  echo "check-release-workflow: $workflow is missing"
  exit 2
fi

work=$(mktemp -d) || exit 2
trap 'rm -rf "$work"' EXIT

to_json() {
  yq eval --output-format=json 'explode(.)' "$1" >"$work/json" 2>"$work/yq-error"
  local status=$?
  if [ "$status" -ne 0 ]; then
    echo "check-release-workflow: yq failed with status $status"
    exit 2
  fi
  [ -s "$work/json" ] || echo null >"$work/json"
}

if_text="github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && needs.plan.outputs.release == 'true'"
guard_text='[ "$GITHUB_EVENT_NAME" = workflow_dispatch ] && [ "$GITHUB_REF" = refs/heads/main ] || { echo "the release job runs only for a dispatch on main" >&2; exit 1; }'
guard_name="Refuse any other event or ref"
plan_text='[ "$PLANNED_HEAD" = "$GITHUB_SHA" ] || { echo "the plan was made for another commit" >&2; exit 1; }'
plan_name="Refuse a plan made for another commit"
sha_ref='${{ github.sha }}'
version_text="\${{ needs.plan.outputs.release == 'true' && needs.plan.outputs.version || format('0.0.0-dryrun.{0}', github.run_id) }}"
compute_name="Compute the version and notes"
compute_branch='${{ github.head_ref || github.ref_name }}'
compute_source='${{ github.event.pull_request.head.repo.full_name || github.repository }}'
compute_token='${{ github.token }}'
IFS= read -r -d '' compute_text <<'EOF' || true
git check-ref-format --branch "$BRANCH" > /dev/null
git switch -C "$BRANCH" HEAD
if [[ -n "$SOURCE_REPO" ]]; then
  git remote set-url origin "$GITHUB_SERVER_URL/$SOURCE_REPO.git"
fi
release=false
plan_args=("$BRANCH")
if [[ "$GITHUB_EVENT_NAME" == workflow_dispatch && "$GITHUB_REF" == refs/heads/main ]]; then
  release=true
  plan_args+=(--release)
fi
if [[ "$release" == true ]]; then
  tags=$(node scripts/release/recheck.mjs --snapshot)
  echo "tags=$tags" >> "$GITHUB_OUTPUT"
fi
scripts/release/plan.sh "${plan_args[@]}" > "$RUNNER_TEMP/next.json"
head=$(git rev-parse HEAD)
echo "head=$head" >> "$GITHUB_OUTPUT"
if jq -e '. == null' "$RUNNER_TEMP/next.json" > /dev/null; then
  echo "release=false" >> "$GITHUB_OUTPUT"
  exit 0
fi
jq -r '"version=\(.version)\nsha=\(.sha)\nresume=\(.resume)\nprerelease=\(.prerelease)"' "$RUNNER_TEMP/next.json" >> "$GITHUB_OUTPUT"
jq -j .notes "$RUNNER_TEMP/next.json" > "$RUNNER_TEMP/release-notes.md"
echo "release=$release" >> "$GITHUB_OUTPUT"
EOF
package_name="Stamp and package the crates"
IFS= read -r -d '' package_text <<'EOF' || true
node scripts/release/stamp.mjs "$VERSION"
cargo metadata --locked --format-version 1 > /dev/null
cargo metadata --locked --format-version 1 --manifest-path fuzz/Cargo.toml > /dev/null
scripts/check-package.sh
EOF
key_values='def key_values($name): if type == "object" then [to_entries[] | select(.key | ascii_downcase == $name) | .value] else [] end;'

to_json "$workflow"
problems=$(jq -r --arg if_text "$if_text" --arg guard_text "$guard_text" --arg guard_name "$guard_name" \
  --arg plan_text "$plan_text" --arg plan_name "$plan_name" --arg sha_ref "$sha_ref" \
  --arg version_text "$version_text" \
  --arg compute_text "$compute_text" --arg compute_name "$compute_name" --arg compute_branch "$compute_branch" \
  --arg compute_source "$compute_source" --arg compute_token "$compute_token" \
  --arg package_text "$package_text" --arg package_name "$package_name" "$key_values"'
  def say($text): "check-release-workflow: \($text)";
  def list: if type == "string" then [.] elif type == "array" then . else [] end;
  def has_key($name): key_values($name) | length > 0;
  def texts: [.. | strings] + [.. | objects | keys[]];
  def named($job):
    .jobs[$job] | any(texts[]; test("\\bsecrets\\b|RELEASE_SIGNING_KEY|CARGO_REGISTRY_TOKEN|crates-io-auth-action|id-token"; "i"));
  (if (.on | type) == "object" and ((.on | keys) == ["pull_request", "workflow_dispatch"]) then empty
   else say("on must be exactly workflow_dispatch and pull_request") end),
  (if (.on | type) == "object" and (.on.pull_request | type) == "object"
      and (.on.pull_request | has_key("paths") or has_key("paths-ignore"))
   then say("the pull_request trigger must have no paths or paths-ignore") else empty end),
  (if .permissions == {} then empty else say("the workflow'"'"'s permissions must be empty") end),
  (if type == "object" and (has_key("env") or has_key("defaults"))
   then say("the workflow must have no top-level env or defaults") else empty end),
  (if (.jobs | type) == "object" and ((.jobs | keys) == ["build", "plan", "release"]) then
     (
       ("plan", "build") as $job
       | (if .jobs[$job] | has_key("if") then say("\($job) must have no if: it runs on every pull request and dispatch") else empty end),
         (if .jobs[$job] | has_key("continue-on-error") then say("\($job) must not set continue-on-error") else empty end),
         (if .jobs[$job] | has_key("environment") then say("\($job) must not have an environment") else empty end),
         (if .jobs[$job].permissions == { contents: "read" } then empty
          else say("\($job)'"'"'s permissions must be exactly contents: read") end),
         (if named($job) then say("\($job) names a secret, the crates.io login or an id-token") else empty end),
         (if ([.jobs[$job] | keys[] | select(ascii_downcase as $k | ["if", "continue-on-error", "environment", "needs", "permissions"] | index($k) | not)] | sort)
              == ({ plan: ["name", "outputs", "runs-on", "steps", "timeout-minutes"],
                    build: ["env", "name", "runs-on", "steps", "timeout-minutes"] } | .[$job])
          then empty
          else say({ plan: "plan'"'"'s keys must be exactly name, runs-on, timeout-minutes, permissions, outputs and steps",
                     build: "build'"'"'s keys must be exactly name, needs, runs-on, timeout-minutes, permissions, env and steps" } | .[$job]) end)
     ),
     (if .jobs.plan | has_key("needs") then say("plan must need no job") else empty end),
     (if (.jobs.build.needs | list) == ["plan"] then empty else say("build must need plan") end),
     ([.jobs.plan.steps | arrays[] | objects | select(.id == "compute")] as $compute
      | if ($compute | length) != 1 then say("plan must have exactly one compute step")
        elif $compute[0] == { name: $compute_name, id: "compute",
                              env: { BRANCH: $compute_branch, SOURCE_REPO: $compute_source, GH_TOKEN: $compute_token },
                              run: $compute_text } then empty
        else say("plan'"'"'s compute step must be exactly the pinned step") end),
     ([.jobs.build.steps | arrays[] | objects | select(.name == $package_name)] as $package
      | if ($package | length) != 1 then say("build must have exactly one package step")
        elif $package[0] == { name: $package_name, run: $package_text } then empty
        else say("build'"'"'s package step must be exactly the pinned step") end),
     (if .jobs.build.env.VERSION == $version_text then empty
      else say("build'"'"'s VERSION must be exactly: \($version_text)") end),
     (if (.jobs.build.env | type) == "object" and ((.jobs.build.env | keys) - ["VERSION"] | length) > 0
      then say("build'"'"'s env must hold only VERSION") else empty end),
     (.jobs.release as $release
      | (if $release.if == $if_text then empty else say("release'"'"'s if must be exactly: \($if_text)") end),
        (if $release.environment == "release" then empty else say("release must use the release environment") end),
        (if $release.concurrency == { group: "release", "cancel-in-progress": false } then empty
         else say("release'"'"'s concurrency must be group release without cancel-in-progress") end),
        (if $release.permissions == { contents: "write", "id-token": "write" } then empty
         else say("release'"'"'s permissions must be exactly contents: write and id-token: write") end),
        (if $release.needs == ["plan", "build"] then empty else say("release must need plan and build") end),
        (if $release | has_key("continue-on-error") then say("release must not set continue-on-error") else empty end),
        (if ([$release | texts[] | match("\\bsecrets\\b[.\\w]*"; "gi") | .string | ascii_downcase]
              - ["secrets.release_signing_key", "secrets.cargo_registry_token"] | length) > 0
         then say("release names a secret other than RELEASE_SIGNING_KEY and CARGO_REGISTRY_TOKEN") else empty end),
        (if $release.steps[0] == { name: $guard_name, run: $guard_text } then empty
         else say("release'"'"'s first step must be the guard step, exactly") end),
        (if $release.steps[1] == { name: $plan_name, run: $plan_text } then empty
         else say("release'"'"'s second step must be the plan check, exactly") end),
        ([$release.steps[] | select(any(key_values("uses")[]; tostring | test("^actions/checkout@"; "i")))] as $checkouts
         | if ($checkouts | length) == 1 and $checkouts[0].with.ref == $sha_ref then empty
           else say("release must check out exactly once, with ref \($sha_ref)") end))
   else say("jobs must be exactly plan, build and release") end)
' "$work/json")
status=$?
if [ "$status" -ne 0 ]; then
  echo "check-release-workflow: jq failed with status $status"
  exit 2
fi

files=$(find "$github" -type f \( -name '*.yml' -o -name '*.yaml' \) | sort)
status=$?
if [ "$status" -ne 0 ]; then
  echo "check-release-workflow: find failed with status $status"
  exit 2
fi
while IFS= read -r file; do
  [ -n "$file" ] || continue
  [ "$file" != "$workflow" ] || continue
  relative=${file#"$github"/}
  to_json "$file"
  found=$(jq -r --arg file "$relative" "$key_values"'
    def say($text): "check-release-workflow: \($file) \($text)";
    ([key_values("jobs")[] | objects | .[] | key_values("environment")[] | if type == "object" then key_values("name")[] else . end]
     | map(tostring | ascii_downcase) | index("release")) as $environment
    | (if $environment != null then say("names the release environment") else empty end),
      (if [.. | strings | select(test("crates-io-auth-action"; "i"))] | length > 0
       then say("uses the crates.io login action") else empty end),
      (if [.. | strings | select(test("RELEASE_SIGNING_KEY|CARGO_REGISTRY_TOKEN"; "i"))] | length > 0
       then say("names a release secret") else empty end)
  ' "$work/json")
  status=$?
  if [ "$status" -ne 0 ]; then
    echo "check-release-workflow: jq failed with status $status"
    exit 2
  fi
  if [ -n "$found" ]; then
    problems=$(printf '%s\n%s' "$problems" "$found" | sed '/^$/d')
  fi
done <<<"$files"

if [ -n "$problems" ]; then
  echo "$problems"
  exit 1
fi
exit 0
