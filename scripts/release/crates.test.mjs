import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, it } from "node:test";

import { CargoMetadataError, workspaceMembers } from "./crates.mjs";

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
