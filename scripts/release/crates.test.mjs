import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, it } from "node:test";

import { CargoMetadataError, membersOf, publishableNames, workspaceMembers } from "./crates.mjs";
import { runScript } from "./testing.mjs";

const scratch = mkdtempSync(join(tmpdir(), "artic-release-crates-"));
after(() => rmSync(scratch, { recursive: true, force: true }));

function workspace(name, publishLines, versions = {}) {
  const root = join(scratch, name);
  const members = Object.keys(publishLines);
  mkdirSync(root);
  writeFileSync(join(root, "Cargo.toml"), `[workspace]\nresolver = "3"\nmembers = ${JSON.stringify(members)}\n`);
  for (const [member, line] of Object.entries(publishLines)) {
    mkdirSync(join(root, member, "src"), { recursive: true });
    writeFileSync(join(root, member, "src", "lib.rs"), "");
    writeFileSync(
      join(root, member, "Cargo.toml"),
      `[package]\nname = "${member}"\nversion = "${versions[member] ?? "0.0.0"}"\nedition = "2024"\n${line}\n`,
    );
  }
  return root;
}

describe("membersOf", () => {
  it("reads the publish key as an allowlist: null or a list holding crates-io", () => {
    const publishes = {
      absent: undefined,
      none: null,
      empty: [],
      crates: ["crates-io"],
      both: ["crates-io", "other-registry"],
      mirror: ["crates-io-mirror"],
      other: ["other-registry"],
      mirrorString: "crates-io-mirror",
      cratesString: "crates-io",
      closed: false,
    };
    const packages = Object.entries(publishes).map(([name, publish]) =>
      publish === undefined ? { name, version: "1.2.3" } : { name, version: "1.2.3", publish },
    );
    assert.deepEqual(
      membersOf({ packages }).map(({ name, publishable }) => [name, publishable]),
      [
        ["absent", true],
        ["none", true],
        ["empty", false],
        ["crates", true],
        ["both", true],
        ["mirror", false],
        ["other", false],
        ["mirrorString", false],
        ["cratesString", false],
        ["closed", false],
      ],
    );
  });

  it("keeps each package's name and version", () => {
    assert.deepEqual(membersOf({ packages: [{ name: "a", version: "0.3.0", publish: null, id: "x" }] }), [
      { name: "a", version: "0.3.0", publishable: true },
    ]);
  });
});

describe("publishableNames", () => {
  it("lists the publishable names in code-unit order", () => {
    const members = [
      { name: "b", version: "0.0.0", publishable: true },
      { name: "Z", version: "0.0.0", publishable: true },
      { name: "hidden", version: "0.0.0", publishable: false },
      { name: "a_b", version: "0.0.0", publishable: true },
      { name: "a-b", version: "0.0.0", publishable: true },
    ];
    assert.deepEqual(publishableNames(members), ["Z", "a-b", "a_b", "b"]);
  });
});

describe("the workspace's members", () => {
  it("reads each member with its version and its publishable flag", () => {
    const root = workspace(
      "flags",
      {
        open: "",
        closed: "publish = false",
        empty: "publish = []",
        listed: 'publish = ["other-registry"]',
        crates: 'publish = ["crates-io"]',
        both: 'publish = ["crates-io", "other-registry"]',
        mirror: 'publish = ["crates-io-mirror"]',
        yes: "publish = true",
      },
      { listed: "0.3.0" },
    );
    const members = workspaceMembers(root).sort((a, b) => a.name.localeCompare(b.name));
    assert.deepEqual(members, [
      { name: "both", version: "0.0.0", publishable: true },
      { name: "closed", version: "0.0.0", publishable: false },
      { name: "crates", version: "0.0.0", publishable: true },
      { name: "empty", version: "0.0.0", publishable: false },
      { name: "listed", version: "0.3.0", publishable: false },
      { name: "mirror", version: "0.0.0", publishable: false },
      { name: "open", version: "0.0.0", publishable: true },
      { name: "yes", version: "0.0.0", publishable: true },
    ]);
  });

  it("fails with cargo's own message when cargo metadata fails", () => {
    const root = join(scratch, "missing");
    mkdirSync(root);
    assert.throws(
      () => workspaceMembers(root),
      (error) => error instanceof CargoMetadataError && /cargo metadata failed:\n[\s\S]*Cargo\.toml/.test(error.message),
    );
  });
});

describe("crates.mjs", () => {
  it("prints the publishable crates of a metadata file, one a line", async () => {
    const root = workspace("cli", {
      open: "",
      closed: "publish = false",
      empty: "publish = []",
      listed: 'publish = ["other-registry"]',
      crates: 'publish = ["crates-io"]',
      both: 'publish = ["crates-io", "other-registry"]',
      mirror: 'publish = ["crates-io-mirror"]',
      yes: "publish = true",
    });
    const metadata = execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], {
      cwd: root,
      encoding: "utf8",
    });
    const file = join(scratch, "cli-metadata.json");
    writeFileSync(file, metadata);
    const { stdout, stderr } = await runScript("./crates.mjs", [file]);
    assert.equal(stdout, "both\ncrates\nopen\nyes\n");
    assert.equal(stderr, "");
  });

  it("exits 2 with the usage when it gets no file", async () => {
    await assert.rejects(runScript("./crates.mjs", []), (error) => {
      assert.equal(error.code, 2);
      assert.equal(error.stdout, "");
      assert.match(error.stderr, /usage: crates\.mjs <metadata\.json>/);
      return true;
    });
  });

  it("exits 1 with a crates: message when the file is not JSON", async () => {
    const file = join(scratch, "cli-broken.json");
    writeFileSync(file, "{");
    await assert.rejects(runScript("./crates.mjs", [file]), (error) => {
      assert.equal(error.code, 1);
      assert.equal(error.stdout, "");
      assert.match(error.stderr, /^crates: /);
      return true;
    });
  });
});
