import assert from "node:assert/strict";
import { execFile, execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { after, describe, it } from "node:test";
import { promisify } from "node:util";

import { isVersion } from "./cli.mjs";

const CARGO = "Cargo.toml";
const LOCK = "Cargo.lock";
const FUZZ_LOCK = "fuzz/Cargo.lock";
const STAMP = fileURLToPath(new URL("./stamp.mjs", import.meta.url));

const TREE = {
  [CARGO]: `[workspace]
resolver = "3"
members = ["crates/*"]

[workspace.package]
version = "0.0.0"
edition = "2024"

[workspace.dependencies]
artic-a = { path = "crates/artic-a", version = "=0.0.0" }
artic-b = { path = "crates/artic-b", version = "=0.0.0" }
artic-stub = { path = "crates/artic-stub" }
artic-own = { path = "crates/artic-own" }
`,
  "crates/artic-a/Cargo.toml": `[package]
name = "artic-a"
version.workspace = true
edition.workspace = true
`,
  "crates/artic-a/src/lib.rs": "",
  "crates/artic-b/Cargo.toml": `[package]
name = "artic-b"
version.workspace = true
edition.workspace = true

[dependencies]
artic-a.workspace = true
`,
  "crates/artic-b/src/lib.rs": "",
  "crates/artic-stub/Cargo.toml": `[package]
name = "artic-stub"
version.workspace = true
edition.workspace = true
publish = false
`,
  "crates/artic-stub/src/lib.rs": "",
  "crates/artic-own/Cargo.toml": `[package]
name = "artic-own"
version = "0.3.0"
edition.workspace = true
publish = false
`,
  "crates/artic-own/src/lib.rs": "",
  "fuzz/Cargo.toml": `[package]
name = "fixture-fuzz"
version = "0.0.0"
edition = "2024"

[dependencies]
artic-a = { path = "../crates/artic-a" }

[workspace]
`,
  "fuzz/src/lib.rs": "",
};

const roots = [];
after(() => {
  for (const root of roots) {
    rmSync(root, { recursive: true, force: true });
  }
});

function generateLocks(root) {
  for (const manifest of [CARGO, "fuzz/Cargo.toml"]) {
    execFileSync("cargo", ["generate-lockfile", "--offline", "--manifest-path", join(root, manifest)], { stdio: "ignore" });
  }
}

function tree(overrides = {}, { locks = true } = {}) {
  const root = mkdtempSync(join(tmpdir(), "artic-stamp-"));
  roots.push(root);
  for (const [path, text] of Object.entries({ ...TREE, ...overrides })) {
    if (text === null) {
      continue;
    }
    mkdirSync(join(root, path, ".."), { recursive: true });
    writeFileSync(join(root, path), text);
  }
  if (locks) {
    generateLocks(root);
  }
  return root;
}

function snapshot(root, dir = root) {
  const files = {};
  for (const name of readdirSync(dir).sort()) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) {
      Object.assign(files, snapshot(root, path));
    } else {
      files[path.slice(root.length + 1)] = readFileSync(path, "utf8");
    }
  }
  return files;
}

const stamp = (root, ...args) => promisify(execFile)(process.execPath, [STAMP, ...args], { cwd: root });

function versions(root, manifest) {
  const metadata = JSON.parse(
    execFileSync("cargo", ["metadata", "--locked", "--offline", "--format-version", "1", "--manifest-path", join(root, manifest)], {
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    }),
  );
  return metadata.packages.map((p) => [p.name, p.version]).sort();
}

function changedLines(before, after) {
  const was = before.split("\n");
  const now = after.split("\n");
  assert.equal(now.length, was.length);
  return now.flatMap((line, index) => (line === was[index] ? [] : [[was[index], line]]));
}

describe("stamp.mjs", () => {
  it("replaces the workspace version and every pin in Cargo.toml and nothing else there", async () => {
    const root = tree();
    const { stdout } = await stamp(root, "1.2.3");
    const files = snapshot(root);
    assert.match(stdout, /1\.2\.3/);
    assert.equal(
      files[CARGO],
      TREE[CARGO].replace('version = "0.0.0"\nedition', 'version = "1.2.3"\nedition').replaceAll('version = "=0.0.0"', 'version = "=1.2.3"'),
    );
    assert.equal(files["crates/artic-a/Cargo.toml"], TREE["crates/artic-a/Cargo.toml"]);
  });

  it("writes each member's own manifest version into both locks, and no other line", async () => {
    const root = tree();
    const before = snapshot(root);
    await stamp(root, "1.2.3");
    const after = snapshot(root);
    const rootChanges = changedLines(before[LOCK], after[LOCK]);
    assert.deepEqual(rootChanges, [
      ['version = "0.0.0"', 'version = "1.2.3"'],
      ['version = "0.0.0"', 'version = "1.2.3"'],
      ['version = "0.0.0"', 'version = "1.2.3"'],
    ]);
    assert.deepEqual(changedLines(before[FUZZ_LOCK], after[FUZZ_LOCK]), [['version = "0.0.0"', 'version = "1.2.3"']]);
    assert.match(after[LOCK], /name = "artic-own"\nversion = "0\.3\.0"/);
  });

  it("leaves both manifests resolving with --locked", async () => {
    const root = tree();
    await stamp(root, "0.1.0-rc.1");
    assert.deepEqual(versions(root, CARGO), [
      ["artic-a", "0.1.0-rc.1"],
      ["artic-b", "0.1.0-rc.1"],
      ["artic-own", "0.3.0"],
      ["artic-stub", "0.1.0-rc.1"],
    ]);
    assert.deepEqual(versions(root, "fuzz/Cargo.toml"), [
      ["artic-a", "0.1.0-rc.1"],
      ["fixture-fuzz", "0.0.0"],
    ]);
  });

  for (const version of ["1.0", "v1.0.0", "1.0.0+meta", "", "1.0.0\n", "1.0.0 ", "1.0.0-", "1.0.0-a..b", "latest"]) {
    it(`refuses the version ${JSON.stringify(version)} and writes nothing`, async () => {
      const root = tree();
      const before = snapshot(root);
      await assert.rejects(stamp(root, version), (error) => {
        assert.equal(error.code, 2);
        assert.match(error.stderr, /not a version/);
        return true;
      });
      assert.deepEqual(snapshot(root), before);
    });
  }

  it("refuses without exactly one version argument", async () => {
    const root = tree();
    await assert.rejects(stamp(root), (error) => error.code === 2);
    await assert.rejects(stamp(root, "1.0.0", "2.0.0"), (error) => error.code === 2);
  });

  const cargo = (edit) => ({ [CARGO]: edit(TREE[CARGO]) });
  const lock = (root, path, edit) => writeFileSync(join(root, path), edit(readFileSync(join(root, path), "utf8")));
  const refusals = [
    [
      "no workspace version",
      cargo((t) => t.replace('version = "0.0.0"\nedition', "edition")),
      /Cargo\.toml.*\[workspace\.package\] version/,
    ],
    [
      "two workspace versions",
      cargo((t) => t.replace('version = "0.0.0"\nedition', 'version = "0.0.0"\nversion = "0.0.0"\nedition')),
      /Cargo\.toml.*\[workspace\.package\] version/,
    ],
    [
      "a workspace version that is not 0.0.0",
      cargo((t) => t.replace('version = "0.0.0"\nedition', 'version = "0.1.0"\nedition')),
      /Cargo\.toml.*0\.1\.0/,
    ],
    ["no pin for a publishable crate", cargo((t) => t.replace(/^artic-b = .*\n/m, "")), /Cargo\.toml.*artic-b/],
    [
      "a pin that is not =0.0.0",
      cargo((t) => t.replace(/^(artic-b = .*)=0\.0\.0/m, "$1=0.3.0")),
      /Cargo\.toml.*artic-b.*=0\.3\.0/,
    ],
    ["no Cargo.toml", { [CARGO]: null }, /Cargo\.toml/],
  ];
  for (const [name, overrides, message] of refusals) {
    it(`refuses ${name} and writes nothing`, async () => {
      const root = tree(overrides, { locks: false });
      const before = snapshot(root);
      await assert.rejects(stamp(root, "1.2.3"), (error) => {
        assert.equal(error.code, 1);
        assert.match(error.stderr, message);
        return true;
      });
      assert.deepEqual(snapshot(root), before);
    });
  }

  const lockRefusals = [
    ["a root lock entry at a version that is neither the placeholder nor the manifest's", LOCK, 'name = "artic-a"\nversion = "0.0.0"', 'name = "artic-a"\nversion = "0.9.0"', /Cargo\.lock.*artic-a.*0\.9\.0/],
    ["a stale lock entry of a member with a version of its own", LOCK, 'name = "artic-own"\nversion = "0.3.0"', 'name = "artic-own"\nversion = "0.2.0"', /Cargo\.lock.*artic-own.*0\.2\.0/],
    ["a fuzz lock entry that is already stamped", FUZZ_LOCK, 'name = "artic-a"\nversion = "0.0.0"', 'name = "artic-a"\nversion = "0.7.0"', /fuzz\/Cargo\.lock.*artic-a.*0\.7\.0/],
  ];
  for (const [name, path, from, to, message] of lockRefusals) {
    it(`refuses ${name}, and leaves Cargo.toml as it was`, async () => {
      const root = tree();
      lock(root, path, (text) => {
        assert.ok(text.includes(from), from);
        return text.replace(from, to);
      });
      const before = snapshot(root);
      await assert.rejects(stamp(root, "1.2.3"), (error) => {
        assert.equal(error.code, 1);
        assert.match(error.stderr, message);
        return true;
      });
      assert.deepEqual(snapshot(root), before);
    });
  }

  for (const path of [LOCK, FUZZ_LOCK]) {
    it(`refuses a tree with no ${path} and writes nothing`, async () => {
      const root = tree();
      rmSync(join(root, path));
      const before = snapshot(root);
      await assert.rejects(stamp(root, "1.2.3"), (error) => {
        assert.equal(error.code, 1);
        assert.match(error.stderr, new RegExp(`${path.replace("/", "\\/")}.*missing`));
        return true;
      });
      assert.deepEqual(snapshot(root), before);
    });
  }

  it("refuses a second stamp on a stamped tree", async () => {
    const root = tree();
    await stamp(root, "1.2.3");
    const before = snapshot(root);
    await assert.rejects(stamp(root, "1.2.4"), (error) => error.code === 1 && /1\.2\.3/.test(error.stderr));
    assert.deepEqual(snapshot(root), before);
  });
});

describe("VERSION", () => {
  it("accepts plain and pre-release versions only", () => {
    for (const ok of ["0.0.0", "1.2.3", "0.1.0-rc.1", "10.20.30-a-b.c.0"]) {
      assert.ok(isVersion(ok), ok);
    }
    for (const bad of ["1.0", "v1.0.0", "1.0.0+meta", "", "1.0.0\n", "1.0.0-", "9007199254740992.0.0"]) {
      assert.ok(!isVersion(bad), JSON.stringify(bad));
    }
  });
});
