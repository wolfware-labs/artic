import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, it } from "node:test";

import * as cli from "./cli.mjs";
import { runScript } from "./testing.mjs";

const cliUrl = new URL("./cli.mjs", import.meta.url).href;
const scratch = mkdtempSync(join(tmpdir(), "artic-release-cli-"));
after(() => rmSync(scratch, { recursive: true, force: true }));

function run(program, args) {
  const driver = join(scratch, "driver.mjs");
  writeFileSync(driver, `import * as cli from ${JSON.stringify(cliUrl)};\n${program}`);
  return spawnSync(process.execPath, [driver, ...args], { encoding: "utf8" });
}

describe("the release scripts' patterns", () => {
  for (const version of ["0.1.0", "10.20.30", "0.0.0-dryrun.123", "1.0.0-rc.1", "1.2.3-0a", "1.2.3-0", "0.0.0", "1.2.3-x.0.10",
    "9007199254740991.0.0", "0.9007199254740991.0", "0.0.9007199254740991", "1.2.3-9007199254740991",
    "1.2.3-rc.9007199254740991", "1.2.3-9007199254740992a",
  ]) {
    it(`accepts the version ${version}`, () => {
      assert.ok(cli.isVersion(version), version);
    });
  }

  for (const version of [
    "v0.1.0", "1.0", "1.0.0+build", "1.0.0-", "1.0.0-a..b", " 1.0.0", "1.0.0\n",
    "01.2.3", "1.02.3", "1.2.03", "1.2.3-01", "1.2.3-rc.01",
    "9007199254740992.0.0", "0.9007199254740992.0", "0.0.9007199254740992", "1.2.3-9007199254740992",
    "1.2.3-rc.9007199254740992", "99999999999999999999.9.10-beta1",
  ]) {
    it(`refuses the version ${JSON.stringify(version)}`, () => {
      assert.ok(!cli.isVersion(version), JSON.stringify(version));
    });
  }

  it("takes only a plain tag of three numbers as a release tag", () => {
    for (const tag of ["v0.1.0", "v0.0.0", "v10.20.30", "v9007199254740991.0.0", "v0.0.9007199254740991"]) {
      assert.ok(cli.isReleaseTag(tag), tag);
    }
    for (const tag of [
      "0.1.0", "v0.1", "v0.1.0-rc.1", "v0.1.0\n", "xv0.1.0", "v01.2.3", "v1.02.3", "v1.2.03",
      "v9007199254740992.0.0", "v0.0.9007199254740992", "v9.10.99999999999999999999",
    ]) {
      assert.ok(!cli.isReleaseTag(tag), JSON.stringify(tag));
    }
  });

  it("takes only a plain branch name", () => {
    for (const branch of ["main", "release/1.x", "a.b_c-d"]) {
      assert.match(branch, cli.BRANCH, branch);
    }
    for (const branch of ["", "-x", "has space", ".hidden", "a\nb"]) {
      assert.doesNotMatch(branch, cli.BRANCH, JSON.stringify(branch));
    }
  });
});

describe("the release scripts' command line", () => {
  it("returns the parsed options and the positionals", () => {
    const result = run(
      `const { values, positionals } = cli.commandLine("usage", { flag: { type: "string" } }, 1);
      console.log(JSON.stringify({ values, positionals }));`,
      ["--flag", "value", "one"],
    );
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(JSON.parse(result.stdout), { values: { flag: "value" }, positionals: ["one"] });
  });

  for (const [name, argv, reason] of [
    ["an unknown option", ["--bogus"], /Unknown option '--bogus'/],
    ["a missing positional", [], /expected 1 arguments, got 0/],
    ["an extra positional", ["one", "two"], /expected 1 arguments, got 2/],
  ]) {
    it(`exits 2 with the usage line for ${name}`, () => {
      const result = run('cli.commandLine("scripts/release/x.mjs <one>", {}, 1);', argv);
      assert.equal(result.status, 2);
      assert.match(result.stderr, reason);
      assert.match(result.stderr, /\nusage: scripts\/release\/x\.mjs <one>\n$/);
    });
  }
});

describe("the release scripts' usage errors", () => {
  for (const [script, ...args] of [
    ["next.mjs", "--bogus"],
    ["next.mjs", "extra"],
    ["next.mjs", "--branch", "-x"],
    ["next.mjs", "--branch", ""],
    ["next.mjs", "--branch", "has space"],
    ["check-tag.mjs", "v0.1.0"],
    ["check-tag.mjs", "v0.1.0", "abc", "--bogus"],
    ["check-tag.mjs", "v0.1.0", "abc", "extra"],
    ["stamp.mjs"],
    ["stamp.mjs", "1.0.0", "2.0.0"],
    ["stamp.mjs", "1.0"],
    ["stamp.mjs", "9007199254740992.0.0"],
    ["publish.mjs", "unknown", "0.1.0", "input"],
    ["publish.mjs", "crates", "v0.1.0", "input"],
    ["publish.mjs", "crates", "9007199254740992.0.0", "input"],
    ["missing.mjs", "crates"],
    ["missing.mjs", "docker", "0.1.0"],
    ["missing.mjs", "crates", "v0.1.0"],
    ["missing.mjs", "crates", "9007199254740992.0.0"],
  ]) {
    it(`exits 2 for ${script} ${JSON.stringify(args)}`, async () => {
      await assert.rejects(runScript(script, args, { cwd: scratch }), (error) => {
        assert.equal(error.code, 2);
        assert.match(error.stderr, new RegExp(`usage: ${script}`));
        return true;
      });
    });
  }
});
