import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";

import { isPrerelease, releaseRules } from "./next.mjs";
import { runScript, sandbox, writeTag } from "./testing.mjs";

const CODEC = `[package]
name = "artic-codec"
version = "0.0.0"
edition = "2024"
description = "A crate of the throwaway repository"
license = "MIT"
`;

const box = sandbox();
let env;
let signer;

before(() => {
  ({ env, signer } = box.identity("release"));
});

after(box.cleanup);

const repository = () =>
  box.repository(env).write(".github/release-signers", signer + "\n").commit("chore: add signer");

async function registry(...versions) {
  const fake = await box.registry();
  fake.publish(...versions);
  fake.release(...versions);
  return fake;
}

async function next(repo, fake, ...args) {
  const { stdout } = await runScript("next.mjs", args, { cwd: repo.cwd, env: { ...env, ...fake.env } });
  return JSON.parse(stdout);
}

const addCodec = (repo) =>
  repo
    .write("crates/artic-codec/Cargo.toml", CODEC)
    .write("crates/artic-codec/src/lib.rs", "");

const UNPUBLISHED_CRATE = `[package]
name = "artic-proto"
version = "0.0.0"
edition = "2024"
description = "A crate of the throwaway repository"
license = "MIT"
`;

const RESIGN =
  "git tag -l --format='%(contents)' <tag> | sed '/^-----BEGIN SSH SIGNATURE-----$/,$d' | " +
  "git tag -f -s --cleanup=verbatim -F - <tag> '<tag>^{commit}'";

const abandon = (repo, ...versions) =>
  repo.write("scripts/release/abandoned.txt", versions.map((v) => `${v}\n`).join(""));

describe("releaseRules and isPrerelease", () => {
  it("make a breaking change a minor release before 1.0 only", () => {
    assert.deepEqual(releaseRules("0.4.2"), [{ breaking: true, release: "minor" }]);
    assert.deepEqual(releaseRules("1.0.0"), []);
    assert.deepEqual(releaseRules("10.2.0"), []);
  });

  it("mark every version below 1.0.0 as a pre-release", () => {
    assert.equal(isPrerelease("0.0.1"), true);
    assert.equal(isPrerelease("0.9.9"), true);
    assert.equal(isPrerelease("1.0.0"), false);
  });
});

describe("next.mjs", { concurrency: 2 }, () => {
  it("removes the job token before loading and calling semantic-release", async () => {
    const repo = repository().tag("v0.1.0").commit("feat: add a flag").push();
    const fake = await registry("0.1.0");
    const module = "node_modules/semantic-release";
    repo.write(`${module}/package.json`, JSON.stringify({ type: "module", exports: "./index.js" }));
    repo.write(`${module}/index.js`, `
      import { writeFileSync } from "node:fs";
      const atImport = Object.hasOwn(process.env, "GH_TOKEN");
      export default function (options, { env }) {
        writeFileSync("observed.json", JSON.stringify({ atImport, atCall: Object.hasOwn(env, "GH_TOKEN") }));
        return false;
      }
    `);
    for (const name of ["next.mjs", "cli.mjs", "missing.mjs", "owners.txt", "check-tag.mjs", "crates.mjs", "stamp.mjs"]) {
      copyFileSync(new URL(name, import.meta.url), join(repo.cwd, name));
    }
    await runScript(join(repo.cwd, "next.mjs"), [], { cwd: repo.cwd, env: { ...env, ...fake.env } });
    assert.deepEqual(
      JSON.parse(readFileSync(join(repo.cwd, "observed.json"), "utf8")),
      { atImport: false, atCall: false },
    );
  });

  for (const kind of ["lightweight", "unlisted signer"]) {
    it(`names re-signing or deleting a reachable ${kind} tag`, async () => {
      const repo = repository().tag("v0.0.0").commit("feat: add a flag");
      if (kind === "lightweight") {
        repo.git("update-ref", "refs/tags/v0.1.0", repo.head());
      } else {
        const other = box.identity("other-release");
        const key = join(other.env.HOME, "other-release-key.pub");
        repo.git("-c", `user.signingkey=${key}`, "tag", "-s", "-m", "v", "v0.1.0");
      }
      repo.push();
      await assert.rejects(next(repo, await registry()), (error) => {
        assert.match(error.stderr, /v0\.1\.0 fails the tag check/);
        assert.match(error.stderr, /re-signs it on the same commit/);
        assert.match(error.stderr, /deletes the protected tag/);
        return true;
      });
    });
  }

  for (const kind of ["lightweight", "unlisted signer"]) {
    it(`refuses a complete reachable ${kind} tag`, async () => {
      const repo = repository().tag("v0.0.0").commit("feat: add a flag");
      if (kind === "lightweight") {
        repo.git("update-ref", "refs/tags/v0.1.0", repo.head());
      } else {
        const other = box.identity("other-complete");
        const key = join(other.env.HOME, "other-complete-key.pub");
        repo.git("-c", `user.signingkey=${key}`, "tag", "-s", "-m", "v", "v0.1.0");
      }
      repo.push();
      await assert.rejects(next(repo, await registry("0.1.0")), (error) => {
        assert.match(error.stderr, /v0\.1\.0 is not the signed release tag/);
        assert.match(error.stderr, /restore the signed tag/);
        assert.match(error.stderr, /re-sign it on the same commit with a key in \.github\/release-signers/);
        return true;
      });
    });
  }

  it("refuses a released tag moved to a later commit", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").push();
    repo.commit("feat: b");
    repo.git("update-ref", "refs/tags/v0.1.0", writeTag(repo, "v0.1.0", repo.head()));
    repo.git("push", "-q", "--force", "origin", "main", "refs/tags/v0.1.0");
    await assert.rejects(next(repo, await registry("0.1.0")), (error) => {
      assert.match(error.stderr, /v0\.1\.0 is not the signed release tag/);
      assert.match(error.stderr, /no signature from a key in/);
      return true;
    });
  });

  describe("after a signing key rotation", () => {
    let retired;
    before(() => { retired = box.identity("retired"); });

    function rotatedRepository(taggedAt) {
      const retiredLine = retired.signer.replace('namespaces="git"', 'namespaces="git",valid-before="20210101Z"');
      const repo = box.repository(env).write(".github/release-signers", retiredLine + "\n");
      repo.commit("feat: add calls");
      const key = join(retired.env.HOME, "retired-key.pub");
      const tagEnv = taggedAt ? { ...repo.env, GIT_COMMITTER_DATE: taggedAt } : repo.env;
      execFileSync("git", ["-c", `user.signingkey=${key}`, "tag", "-s", "-m", "first release", "v0.1.0"], {
        cwd: repo.cwd,
        env: tagEnv,
      });
      return repo.write(".github/release-signers", `${retiredLine}\n${signer}\n`)
        .commit("chore: rotate signer").commit("feat: add flag");
    }

    const WHILE_VALID = "2020-06-01T00:00:00Z";

    it("plans past a completed release signed by the retired key", async () => {
      const repo = rotatedRepository(WHILE_VALID).push();
      const fake = await registry("0.1.0");
      const planned = await next(repo, fake);
      assert.equal(planned.version, "0.2.0");
      assert.equal(planned.resume, false);
      repo.tag("v0.2.0").push();
      const resumed = await next(repo, fake);
      assert.equal(resumed.version, "0.2.0");
      assert.equal(resumed.resume, true);
    });

    for (const [item, setting] of [
      ["crate", "ARTIC_CRATES_INDEX"],
      ["GitHub release", "GITHUB_API_URL"],
    ]) {
      it(`resumes a tag the retired key signed while valid when the ${item} is missing`, async () => {
        const repo = rotatedRepository(WHILE_VALID).push();
        const fake = await registry("0.1.0");
        const empty = await registry();
        fake.env[setting] = empty.url;
        const resumed = await next(repo, fake);
        assert.equal(resumed.version, "0.1.0");
        assert.equal(resumed.resume, true);
        repo.tag("v0.2.0").push();
        await assert.rejects(next(repo, fake), /v0\.1\.0 is missing/);
      });
    }

    it("refuses a complete tag the retired key signed after valid-before", async () => {
      const repo = rotatedRepository().push();
      await assert.rejects(next(repo, await registry("0.1.0")), (error) => {
        assert.match(error.stderr, /v0\.1\.0 is not the signed release tag/);
        assert.match(error.stderr, /no signature from a key in/);
        return true;
      });
    });

    it("re-signs a leaked key's tag on the same commit and plans again", async () => {
      const leaked = box.identity("leaked");
      const repo = box.repository(env).write(".github/release-signers", leaked.signer + "\n");
      repo.commit("feat: add calls");
      const key = join(leaked.env.HOME, "leaked-key.pub");
      repo.git("-c", `user.signingkey=${key}`, "tag", "-s", "-m", "first release", "v0.1.0");
      repo.write(".github/release-signers", signer + "\n").commit("chore: drop the leaked key").commit("feat: b").push();
      const fake = await registry("0.1.0");
      await assert.rejects(next(repo, fake), (error) => {
        assert.match(error.stderr, /v0\.1\.0 is not the signed release tag/);
        assert.match(error.stderr, /re-sign it on the same commit/);
        return true;
      });

      const message = (tag) => repo.git("cat-file", "tag", tag).split("-----BEGIN SSH SIGNATURE-----")[0].split("\n\n").slice(1).join("\n\n");
      const commit = repo.git("rev-parse", "v0.1.0^{commit}");
      const text = message("v0.1.0");
      const object = repo.git("rev-parse", "v0.1.0");
      execFileSync("sh", ["-c", RESIGN.replaceAll("<tag>", "v0.1.0")], { cwd: repo.cwd, env: repo.env });
      repo.git("push", "-q", "--force", "origin", "refs/tags/v0.1.0");
      assert.equal(repo.git("rev-parse", "v0.1.0^{commit}"), commit);
      assert.equal(message("v0.1.0"), text);
      assert.notEqual(repo.git("rev-parse", "v0.1.0"), object);

      const planned = await next(repo, fake);
      assert.equal(planned.version, "0.2.0");
      assert.equal(planned.resume, false);
    });
  });

  for (const kind of ["lightweight", "unlisted signer"]) {
    it(`refuses a ${kind} seed tag before counting from it`, async () => {
      const repo = repository();
      if (kind === "lightweight") {
        repo.git("update-ref", "refs/tags/v0.0.0", repo.head());
      } else {
        const other = box.identity("other-seed");
        const key = join(other.env.HOME, "other-seed-key.pub");
        repo.git("-c", `user.signingkey=${key}`, "tag", "-s", "-m", "v", "v0.0.0");
      }
      repo.commit("feat: add a flag").push();
      await assert.rejects(next(repo, await registry()), (error) => {
        assert.match(error.stderr, /the seed tag v0\.0\.0 cannot start a release: /);
        assert.match(error.stderr, kind === "lightweight" ? /v0\.0\.0 is not an annotated tag/ : /no signature from a key in/);
        return true;
      });
    });
  }

  it("refuses a repository with no v* tag, naming the seed step", async () => {
    const repo = repository().commit("feat: a").push();
    await assert.rejects(next(repo, await registry()), (error) => {
      assert.match(error.stderr, /seed tag v0\.0\.0/);
      assert.match(error.stderr, /so the first release is 0\.1\.0 when a feat or breaking change follows it, 0\.0\.1 for fixes alone/);
      return true;
    });
  });

  for (const [from, message, version, previous, text] of [
    ["v0.0.0", "fix: repair the frame", "0.0.1", null, "repair the frame"],
    ["v0.0.0", "feat: add a flag", "0.1.0", null, "add a flag"],
    ["v0.0.0", "feat!: drop a flag", "0.1.0", null, "drop a flag"],
    ["v0.1.0", "fix: repair the frame", "0.1.1", "0.1.0", "repair the frame"],
    ["v0.1.0", "feat!: drop a flag", "0.2.0", "0.1.0", "drop a flag"],
    ["v0.1.0", "fix: repair the frame\n\nBREAKING CHANGE: the frame is new", "0.2.0", "0.1.0", "repair the frame"],
    ["v0.1.0", "feat(cli): add a flag (#12)", "0.2.0", "0.1.0", "add a flag"],
    ["v1.0.0", "feat: add a flag", "1.1.0", "1.0.0", "add a flag"],
    ["v1.0.0", "feat!: drop a flag", "2.0.0", "1.0.0", "drop a flag"],
  ]) {
    it(`makes ${JSON.stringify(message.split("\n")[0])} after ${from} ${version}`, async () => {
      const repo = repository().tag(from).commit(message).push();
      const release = await next(repo, await registry(from.slice(1)));
      assert.equal(release.version, version);
      assert.equal(release.prerelease, isPrerelease(version));
      assert.equal(release.resume, false);
      assert.equal(release.previous, previous);
      assert.equal(release.sha, repo.head());
      assert.ok(release.notes.includes(text), release.notes);
      assert.ok(release.notes.endsWith("\n"));
    });
  }

  it("is null when nothing since the last release is releasable", async () => {
    const repo = repository().tag("v0.3.0").commit("chore: a").commit("docs: b").commit("ci: c").push();
    assert.equal(await next(repo, await registry("0.3.0")), null);
  });

  it("resumes a tag when its registry packages exist but its GitHub release is missing", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: add calls").tag("v0.1.0").push();
    const fake = await registry();
    fake.publish("0.1.0");
    const release = await next(repo, fake);
    assert.equal(release?.version, "0.1.0");
    assert.equal(release.resume, true);
    assert.equal(release.sha, repo.head());
    fake.release("0.1.0");
    assert.equal(await next(repo, fake), null);
  });

  it("is null with nothing since a published tag on HEAD", async () => {
    const repo = repository().commit("feat: a").tag("v0.1.0").push();
    assert.equal(await next(repo, await registry("0.1.0")), null);
  });

  it("computes a version on a feature branch named with --branch", async () => {
    const repo = repository().tag("v0.0.0").push();
    repo.git("checkout", "-q", "-b", "feature-x");
    repo.commit("feat: on the branch").push("feature-x");
    const release = await next(repo, await registry(), "--branch", "feature-x");
    assert.equal(release.version, "0.1.0");
    assert.equal(release.resume, false);
    assert.equal(release.sha, repo.head());
  });

  it("ignores tags that are not plain versions", async () => {
    const repo = repository().tag("v0.0.0").tag("vnext").tag("v0.9.0-rc.1").commit("feat: a").push();
    const release = await next(repo, await registry());
    assert.equal(release.version, "0.1.0");
    assert.equal(release.previous, null);
  });

  it("ignores a tag with a leading zero", async () => {
    const repo = repository().tag("v0.0.0").commit("chore: a").tag("v01.0.0").commit("feat: a").push();
    const release = await next(repo, await registry());
    assert.equal(release.version, "0.1.0");
    assert.equal(release.previous, null);
  });

  it("ignores a tag with an unsafe number", async () => {
    const repo = repository().tag("v0.0.0").commit("chore: a").tag("v9007199254740992.0.0").commit("feat: a").push();
    const release = await next(repo, await registry());
    assert.equal(release.version, "0.1.0");
    assert.equal(release.previous, null);
  });

  it("counts from the highest of two tags on one commit", async () => {
    const repo = repository().commit("feat: a").tag("v0.1.0").tag("v0.1.1").commit("fix: b").push();
    const release = await next(repo, await registry("0.1.0", "0.1.1"));
    assert.equal(release.version, "0.1.2");
    assert.equal(release.previous, "0.1.1");
  });

  it("resumes a tagged release the registries lack, at the tag's commit and with its notes", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").push();
    const fake = await registry();
    const first = await next(repo, fake);
    const tagged = repo.head();
    repo.tag(`v${first.version}`, first.notes).commit("feat: b").push();
    assert.deepEqual(await next(repo, fake), {
      version: "0.1.0",
      notes: first.notes,
      prerelease: true,
      resume: true,
      sha: tagged,
      previous: null,
    });
  });

  it("starts the next release once the tagged one is published", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").push();
    const release = await next(repo, await registry("0.1.0"));
    assert.equal(release.version, "0.2.0");
    assert.equal(release.resume, false);
    assert.equal(release.previous, "0.1.0");
  });

  it("judges a tagged release by the crates of the tagged commit, not of HEAD", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0");
    addCodec(repo).commit("feat: add the codec").push();
    const release = await next(repo, await registry("0.1.0"));
    assert.equal(release.version, "0.2.0");
    assert.equal(release.resume, false);
    assert.equal(release.previous, "0.1.0");
  });

  it("still counts a crate removed after an unpublished tag as missing", async () => {
    const repo = repository().tag("v0.0.0");
    addCodec(repo).commit("feat: add the codec").tag("v0.1.0");
    repo.git("rm", "-q", "-r", "crates/artic-codec");
    repo.commit("feat: drop the codec").push();
    const release = await next(repo, await registry("0.1.0"));
    assert.equal(release.version, "0.1.0");
    assert.equal(release.resume, true);
  });

  it("gives the next release when the unpublished tag is listed in abandoned.txt", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b");
    abandon(repo, "0.1.0").commit("chore: abandon 0.1.0").push();
    const release = await next(repo, await registry());
    assert.equal(release.version, "0.2.0");
    assert.equal(release.resume, false);
    assert.equal(release.previous, null);
  });

  const deleteTag = (repo, tag) => {
    repo.git("tag", "-d", tag);
    repo.git("push", "-q", "origin", `:refs/tags/${tag}`);
  };

  for (const [mainCommit, branchCommit, version] of [
    ["feat: b", "feat: on the branch", "0.2.0"],
    ["fix: b", "fix: on the branch", "0.1.1"],
  ]) {
    it(`plans ${JSON.stringify(branchCommit)} on a pull request branched before the newest release`, async () => {
      const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").push();
      repo.git("checkout", "-q", "-b", "pr");
      repo.commit(branchCommit).push("pr");
      const head = repo.head();
      repo.git("checkout", "-q", "main");
      repo.commit(mainCommit).tag(`v${version}`).push();
      repo.git("checkout", "-q", "pr");
      const release = await next(repo, await registry("0.1.0", version), "--branch", "pr");
      assert.equal(release.version, version);
      assert.equal(release.resume, false);
      assert.equal(release.sha, head);
    });
  }

  it("refuses a version whose published tag was deleted on a release run", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("fix: b").push();
    const fake = await registry("0.1.0");
    deleteTag(repo, "v0.1.0");
    await assert.rejects(next(repo, fake, "--release"), (error) => {
      assert.match(error.stderr, /v0\.1\.0 is already published \(artic-proto, GitHub release v0\.1\.0\)/);
      assert.match(error.stderr, /a published tag is never deleted/);
      return true;
    });
  });

  it("refuses an abandoned version with a crate published after its tag is deleted on a release run", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").tag("v0.2.0");
    abandon(repo, "0.2.0").commit("chore: abandon 0.2.0").push();
    const fake = await registry("0.1.0");
    fake.publish("0.2.0");
    deleteTag(repo, "v0.2.0");
    repo.write("scripts/release/abandoned.txt", "").commit("chore: restore 0.2.0").push();
    await assert.rejects(next(repo, fake, "--release"), /v0\.2\.0 is already published \(artic-proto\)/);
  });

  it("refuses a version whose GitHub release alone exists on a release run", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("fix: b").push();
    const fake = await box.registry();
    fake.release("0.1.0");
    deleteTag(repo, "v0.1.0");
    await assert.rejects(next(repo, fake, "--release"), /v0\.1\.0 is already published \(GitHub release v0\.1\.0\)/);
  });

  it("plans a held version on a dry run", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("fix: b").push();
    const fake = await registry("0.1.0");
    deleteTag(repo, "v0.1.0");
    const release = await next(repo, fake);
    assert.equal(release.version, "0.1.0");
    assert.equal(release.resume, false);
  });

  for (const [kind, pushed] of [["lightweight", true], ["unsigned", true], ["only in the clone", false]]) {
    it(`refuses a held version on a release run despite a ${kind} tag elsewhere`, async () => {
      const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("fix: b").push();
      const fake = await registry("0.1.0");
      deleteTag(repo, "v0.1.0");
      const orphan = repo.git("commit-tree", "HEAD^{tree}", "-m", "elsewhere").trim();
      repo.git("update-ref", "refs/tags/v0.1.0", kind === "unsigned" ? writeTag(repo, "v0.1.0", orphan) : orphan);
      if (pushed) repo.git("push", "-q", "origin", "refs/tags/v0.1.0");
      await assert.rejects(next(repo, fake, "--release"), /v0\.1\.0 is already published \(artic-proto, GitHub release v0\.1\.0\)/);
    });
  }

  it("refuses an unsigned abandoned tag above the newest", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b");
    repo.git("update-ref", "refs/tags/v0.2.0", writeTag(repo, "v0.2.0", repo.head()));
    abandon(repo, "0.2.0").commit("chore: abandon 0.2.0").commit("feat: c").push();
    await assert.rejects(next(repo, await registry("0.1.0")), (error) => {
      assert.match(error.stderr, /v0\.2\.0 is listed in scripts\/release\/abandoned\.txt but fails the tag check/);
      assert.match(error.stderr, /only while nothing of 0\.2\.0 is published/);
      assert.match(error.stderr, /no signature from a key in/);
      return true;
    });
  });

  it("refuses an unsigned abandoned tag above the seed", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a");
    repo.git("update-ref", "refs/tags/v0.1.0", writeTag(repo, "v0.1.0", repo.head()));
    abandon(repo, "0.1.0").commit("chore: abandon 0.1.0").push();
    await assert.rejects(next(repo, await registry()), (error) => {
      assert.match(error.stderr, /v0\.1\.0 is listed in scripts\/release\/abandoned\.txt but fails the tag check/);
      assert.match(error.stderr, /only while nothing of 0\.1\.0 is published/);
      assert.match(error.stderr, /no signature from a key in/);
      return true;
    });
  });

  it("plans past a signed abandoned tag above the newest", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").tag("v0.2.0");
    abandon(repo, "0.2.0").commit("chore: abandon 0.2.0").commit("feat: c").push();
    const release = await next(repo, await registry("0.1.0"));
    assert.equal(release.version, "0.3.0");
    assert.equal(release.resume, false);
  });

  const abandonedAbove = (...versions) => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0");
    for (const version of versions) repo.commit(`feat: ${version}`).tag(`v${version}`);
    return abandon(repo, ...versions).commit("chore: abandon").commit("feat: c").push();
  };

  it("refuses an abandoned tag above the newest whose crates are published", async () => {
    const repo = abandonedAbove("0.2.0");
    const fake = await registry("0.1.0");
    fake.publish("0.2.0");
    await assert.rejects(next(repo, fake), (error) => {
      assert.match(error.stderr, /v0\.2\.0 is listed in scripts\/release\/abandoned\.txt but artic-proto is already published/);
      assert.match(error.stderr, /Remove 0\.2\.0 from/);
      return true;
    });
  });

  it("refuses an abandoned tag above the newest whose GitHub release alone exists", async () => {
    const repo = abandonedAbove("0.2.0");
    const fake = await registry("0.1.0");
    fake.release("0.2.0");
    await assert.rejects(next(repo, fake), /but GitHub release v0\.2\.0 is already published/);
  });

  it("refuses a published abandoned tag below another abandoned one", async () => {
    const repo = abandonedAbove("0.2.0", "0.3.0");
    const fake = await registry("0.1.0");
    fake.publish("0.2.0");
    await assert.rejects(next(repo, fake), /v0\.2\.0 is listed in .* but artic-proto is already published/);
  });

  it("judges an abandoned tag by the crates of its own commit", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").tag("v0.2.0");
    abandon(repo, "0.2.0").commit("chore: abandon");
    repo.write("crates/artic-proto/Cargo.toml", `${UNPUBLISHED_CRATE}publish = false\n`).commit("chore: stop publishing");
    repo.commit("feat: c").push();
    const fake = await registry("0.1.0");
    fake.publish("0.2.0");
    await assert.rejects(next(repo, fake), /v0\.2\.0 is listed in .* but artic-proto is already published/);
  });

  it("refuses a published abandoned tag above the seed", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0");
    abandon(repo, "0.1.0").commit("chore: abandon 0.1.0").push();
    const fake = await registry();
    fake.publish("0.1.0");
    await assert.rejects(next(repo, fake), /v0\.1\.0 is listed in .* but artic-proto is already published/);
  });

  it("fails closed when an abandoned tag cannot be read", async () => {
    const repo = abandonedAbove("0.2.0");
    const fake = await box.registry({ "/repos/artic-test/artic/releases/tags/v0.2.0": 500 });
    fake.publish("0.1.0");
    fake.release("0.1.0");
    await assert.rejects(next(repo, fake), (error) => {
      assert.match(error.stderr, /answered 500/);
      assert.match(error.stderr, /reading the abandoned tag v0\.2\.0 listed in scripts\/release\/abandoned\.txt/);
      return true;
    });
  });

  for (const [packagesPresent, releasePresent, missing] of [
    [true, false, "GitHub release v0.1.0"],
    [false, true, "artic-proto"],
    [false, false, "artic-proto, GitHub release v0.1.0"],
  ]) {
    for (const newestComplete of [false, true]) {
      const newest = newestComplete ? "the newest tag is complete" : "the newest tag is incomplete";
      it(`names the missing items and recovery steps when the previous tag lacks ${missing} and ${newest}`, async () => {
        const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").tag("v0.2.0");
        if (newestComplete) repo.commit("feat: c");
        repo.push();
        const fake = await registry();
        if (packagesPresent) fake.publish("0.1.0");
        if (releasePresent) fake.release("0.1.0");
        if (newestComplete) {
          fake.publish("0.2.0");
          fake.release("0.2.0");
        }
        await assert.rejects(next(repo, fake), (error) => {
          assert.ok(error.stderr.includes(`v0.1.0 is missing ${missing}.`), error.stderr);
          assert.equal(error.stderr.includes("gh release create v0.1.0 --verify-tag"), !releasePresent);
          assert.equal(error.stderr.includes("publish the missing packages"), !packagesPresent);
          const offered = !packagesPresent && !releasePresent;
          assert.equal(/add 0\.1\.0 to scripts\/release\/abandoned\.txt/.test(error.stderr), offered);
          assert.equal(error.stderr.includes("can only be finished"), !offered);
          return true;
        });
      });
    }
  }

  it("resumes the newest tag when the one before it is abandoned", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").tag("v0.2.0");
    abandon(repo, "0.1.0").commit("chore: abandon 0.1.0").push();
    const release = await next(repo, await registry());
    assert.equal(release.version, "0.2.0");
    assert.equal(release.resume, true);
    assert.equal(release.previous, null);
  });

  it("refuses a partly published abandoned tag below an incomplete newest", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").tag("v0.2.0");
    abandon(repo, "0.1.0").commit("chore: abandon 0.1.0").push();
    const fake = await registry();
    fake.publish("0.1.0");
    await assert.rejects(next(repo, fake), (error) => {
      assert.match(error.stderr, /v0\.1\.0 is listed in scripts\/release\/abandoned\.txt but artic-proto is already published/);
      assert.ok(error.stderr.includes("gh release create v0.1.0 --verify-tag"), error.stderr);
      return true;
    });
  });

  it("refuses a partly published abandoned tag below a complete newest", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").tag("v0.2.0");
    abandon(repo, "0.1.0").commit("chore: abandon 0.1.0").commit("feat: c").push();
    const fake = await registry("0.2.0");
    fake.publish("0.1.0");
    await assert.rejects(next(repo, fake), (error) => {
      assert.match(error.stderr, /v0\.1\.0 is listed in scripts\/release\/abandoned\.txt but artic-proto is already published/);
      assert.ok(error.stderr.includes("gh release create v0.1.0 --verify-tag"), error.stderr);
      return true;
    });
  });

  it("says a fully published abandoned tag is complete", async () => {
    const repo = abandonedAbove("0.2.0");
    const fake = await registry("0.1.0", "0.2.0");
    await assert.rejects(next(repo, fake), /v0\.2\.0 is complete/);
  });

  it("plans past an unpublished abandoned tag below a complete newest", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").commit("feat: b").tag("v0.2.0");
    abandon(repo, "0.1.0").commit("chore: abandon 0.1.0").commit("feat: c").push();
    const release = await next(repo, await registry("0.2.0"));
    assert.equal(release.version, "0.3.0");
    assert.equal(release.resume, false);
  });

  it("plans with a foreign owner on an abandoned tag's crate", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0");
    abandon(repo, "0.1.0").commit("chore: abandon 0.1.0").commit("feat: c").push();
    const fake = await box.registry({}, ["someone-else"]);
    fake.publish("0.0.5");
    const release = await next(repo, fake);
    assert.equal(release.version, "0.2.0");
    assert.equal(release.resume, false);
  });

  for (const [name, content, problem] of [
    ["a line that is not a version", "v0.1.0\n", /abandoned\.txt.*line 1/],
    ["a blank line", "0.1.0\n\n", /abandoned\.txt.*line 2/],
    ["a version with metadata", "0.1.0+build\n", /abandoned\.txt.*line 1/],
    ["a version with no tag", "0.7.0\n", /abandoned\.txt.*0\.7\.0.*no tag/],
  ]) {
    it(`fails on ${name} in abandoned.txt`, async () => {
      const repo = repository().tag("v0.0.0");
      repo.write("scripts/release/abandoned.txt", content).commit("feat: a").push();
      await assert.rejects(next(repo, await registry()), (error) => problem.test(error.stderr));
    });
  }

  it("fails when the registry cannot be read", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").tag("v0.1.0").push();
    await assert.rejects(runScript("next.mjs", [], {
      cwd: repo.cwd,
      env: { ...env, ARTIC_CRATES_INDEX: "http://127.0.0.1:9" },
    }));
  });

  it("creates no tag and pushes nothing", async () => {
    const repo = repository().tag("v0.0.0").commit("feat: a").push();
    const before = repo.git("ls-remote", "--tags", repo.origin);
    await next(repo, await registry());
    assert.equal(repo.git("tag", "--list"), "v0.0.0\n");
    assert.equal(repo.git("ls-remote", "--tags", repo.origin), before);
  });

  it("signs every commit and tag the tests make", () => {
    const repo = repository().tag("v0.0.0").commit("feat: a");
    const unsigned = repo
      .git("rev-list", "--all")
      .trim()
      .split("\n")
      .filter((sha) => !repo.git("cat-file", "commit", sha).includes("-----BEGIN SSH SIGNATURE-----"));
    assert.deepEqual(unsigned, []);
    assert.match(repo.git("cat-file", "tag", "v0.0.0"), /-----BEGIN SSH SIGNATURE-----/);
  });
});
