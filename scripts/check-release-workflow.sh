#!/usr/bin/env bash
# Fails unless .github/workflows/release.yml keeps every guard of the publishing job, and no other
# workflow or action reaches what that job holds. An allowlist: the workflow's triggers are exactly
# workflow_dispatch and pull_request, its permissions start empty, its jobs are exactly plan, build and
# release, plan and build have read-only contents and no environment, and release has the exact `if:`,
# the release environment, its concurrency group, contents and id-token write, and the guard step as its
# first step, with the exact text. No other YAML file under .github names the release environment, uses the
# crates.io login action or names the signing key or the registry token. The exact strings are on purpose: a
# re-spelled but equal condition fails, and the fix is to keep the one spelling.
# Reads the YAML with yq (mikefarah) and jq. Checks .github, or the folder given as the first argument
# (scripts/test-check-release-workflow.sh). A missing workflow, a yq or jq failure exits 2.
set -uo pipefail
cd "$(dirname "$0")/.."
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

to_json "$workflow"
problems=$(jq -r --arg if_text "$if_text" --arg guard_text "$guard_text" --arg guard_name "$guard_name" '
  def say($text): "check-release-workflow: \($text)";
  def named($job): .jobs[$job] | tostring | test("secrets\\.|RELEASE_SIGNING_KEY|CARGO_REGISTRY_TOKEN|crates-io-auth-action|id-token");
  (if (.on | type) == "object" and ((.on | keys) == ["pull_request", "workflow_dispatch"]) then empty
   else say("on must be exactly workflow_dispatch and pull_request") end),
  (if .permissions == {} then empty else say("the workflow'"'"'s permissions must be empty") end),
  (if (.jobs | type) == "object" and ((.jobs | keys) == ["build", "plan", "release"]) then
     (
       ("plan", "build") as $job
       | (if .jobs[$job] | has("environment") then say("\($job) must not have an environment") else empty end),
         (if .jobs[$job].permissions == { contents: "read" } then empty
          else say("\($job)'"'"'s permissions must be exactly contents: read") end),
         (if named($job) then say("\($job) names a secret, the crates.io login or an id-token") else empty end)
     ),
     (.jobs.release as $release
      | (if $release.if == $if_text then empty else say("release'"'"'s if must be exactly: \($if_text)") end),
        (if $release.environment == "release" then empty else say("release must use the release environment") end),
        (if $release.concurrency == { group: "release", "cancel-in-progress": false } then empty
         else say("release'"'"'s concurrency must be group release without cancel-in-progress") end),
        (if $release.permissions == { contents: "write", "id-token": "write" } then empty
         else say("release'"'"'s permissions must be exactly contents: write and id-token: write") end),
        (if $release.needs == ["plan", "build"] then empty else say("release must need plan and build") end),
        (if $release | has("continue-on-error") then say("release must not set continue-on-error") else empty end),
        (if $release.steps[0] == { name: $guard_name, run: $guard_text } then empty
         else say("release'"'"'s first step must be the guard step, exactly") end))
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
  found=$(jq -r --arg file "$relative" '
    def say($text): "check-release-workflow: \($file) \($text)";
    ([.. | objects | select(has("environment")) | .environment | if type == "object" then .name else . end]
     | map(tostring | ascii_downcase) | index("release")) as $environment
    | (if $environment != null then say("names the release environment") else empty end),
      (if [.. | strings | select(test("crates-io-auth-action"))] | length > 0
       then say("uses the crates.io login action") else empty end),
      (if [.. | strings | select(test("RELEASE_SIGNING_KEY|CARGO_REGISTRY_TOKEN"))] | length > 0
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
