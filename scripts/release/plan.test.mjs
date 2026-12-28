import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

import { sandbox } from "./testing.mjs";

const box = sandbox();
const run = promisify(execFile);
const releaseDir = fileURLToPath(new URL(".", import.meta.url));
let env;
let signer;

before(() => { ({ env, signer } = box.identity("planner")); });
after(box.cleanup);

describe("plan.sh", () => {
  for (const [event, branch, ref] of [
    ["pull_request", "feature", "refs/pull/1/merge"],
    ["workflow_dispatch", "main", "refs/heads/main"],
  ]) {
    it(`plans the checked-out branch for ${event} with a read-only origin`, async () => {
      const repo = box.repository(env).write(".github/release-signers", signer + "\n").commit("chore: add signer").tag("v0.0.0").push();
      if (branch !== "main") repo.git("switch", "-c", branch);
      repo.commit("feat: add a flag").push(branch);
      writeFileSync(join(repo.origin, "hooks/pre-receive"), "#!/bin/sh\nexit 1\n", { mode: 0o700 });
      mkdirSync(join(repo.cwd, "scripts"));
      symlinkSync(releaseDir, join(repo.cwd, "scripts/release"));
      const payload = event === "pull_request" ? { pull_request: { number: 1, base: { ref: "main" } } } : {};
      const eventFile = join(repo.cwd, "event.json");
      const trace = join(repo.cwd, "git.trace");
      writeFileSync(eventFile, JSON.stringify(payload));
      const registry = await box.registry();
      const args = event === "workflow_dispatch" ? [branch, "--release"] : [branch];
      const { stdout } = await run(join(releaseDir, "plan.sh"), args, {
        cwd: repo.cwd,
        env: {
          ...env,
          ...registry.env,
          GITHUB_ACTIONS: "true",
          GITHUB_EVENT_NAME: event,
          GITHUB_REF: ref,
          GITHUB_BASE_REF: event === "pull_request" ? "main" : "",
          GITHUB_EVENT_PATH: eventFile,
          RUNNER_TEMP: box.dir,
          GIT_TRACE: trace,
        },
      });
      const release = JSON.parse(stdout);
      assert.equal(release?.version, "0.1.0");
      assert.equal(release.sha, repo.head());
      assert.match(readFileSync(trace, "utf8"), /git-receive-pack.*release-plan\./);
      assert.equal(repo.git("ls-remote", "--refs", "--tags", "origin").trim().split("\t")[1], "refs/tags/v0.0.0");
    });
  }

  async function heldVersion(event, branch) {
    const repo = box.repository(env).write(".github/release-signers", signer + "\n").commit("chore: add signer")
      .tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("fix: b").push();
    repo.git("tag", "-d", "v0.1.0");
    repo.git("push", "-q", "origin", ":refs/tags/v0.1.0");
    if (branch !== "main") repo.git("switch", "-c", branch);
    repo.push(branch);
    mkdirSync(join(repo.cwd, "scripts"));
    symlinkSync(releaseDir, join(repo.cwd, "scripts/release"));
    const eventFile = join(repo.cwd, "event.json");
    writeFileSync(eventFile, JSON.stringify(event === "pull_request" ? { pull_request: { number: 1, base: { ref: "main" } } } : {}));
    const registry = await box.registry();
    registry.publish("0.1.0");
    registry.release("0.1.0");
    return {
      cwd: repo.cwd,
      env: {
        ...env,
        ...registry.env,
        GITHUB_ACTIONS: "true",
        GITHUB_EVENT_NAME: event,
        GITHUB_REF: event === "pull_request" ? "refs/pull/1/merge" : "refs/heads/main",
        GITHUB_BASE_REF: event === "pull_request" ? "main" : "",
        GITHUB_EVENT_PATH: eventFile,
        RUNNER_TEMP: box.dir,
      },
    };
  }

  it("refuses a held version on a dispatch with --release", async () => {
    const options = await heldVersion("workflow_dispatch", "main");
    await assert.rejects(run(join(releaseDir, "plan.sh"), ["main", "--release"], options), (error) => {
      assert.equal(error.code, 1);
      assert.match(error.stderr, /v0\.1\.0 is already published/);
      return true;
    });
  });

  it("plans a held version on a pull request without --release", async () => {
    const options = await heldVersion("pull_request", "feature");
    const { stdout } = await run(join(releaseDir, "plan.sh"), ["feature"], options);
    assert.equal(JSON.parse(stdout)?.version, "0.1.0");
  });

  it("refuses an unknown second argument with a usage error", async () => {
    await assert.rejects(run(join(releaseDir, "plan.sh"), ["main", "--other"], { env }), (error) => {
      assert.equal(error.code, 2);
      assert.match(error.stderr, /usage: scripts\/release\/plan\.sh <branch> \[--release\]/);
      return true;
    });
  });
});
