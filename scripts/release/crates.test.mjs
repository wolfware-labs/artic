import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, it } from "node:test";

import { CargoMetadataError, workspaceMembers } from "./crates.mjs";

const scratch = mkdtempSync(join(tmpdir(), "artic-release-crates-"));
after(() => rmSync(scratch, { recursive: true, force: true }));

function workspace(name, publishLines) {
  const root = join(scratch, name);
  const members = Object.keys(publishLines);
  mkdirSync(root);
  writeFileSync(join(root, "Cargo.toml"), `[workspace]\nresolver = "3"\nmembers = ${JSON.stringify(members)}\n`);
  for (const [member, line] of Object.entries(publishLines)) {
    mkdirSync(join(root, member, "src"), { recursive: true });
    writeFileSync(join(root, member, "src", "lib.rs"), "");
    writeFileSync(
      join(root, member, "Cargo.toml"),
      `[package]\nname = "${member}"\nversion = "0.0.0"\nedition = "2024"\n${line}\n`,
    );
  }
  return root;
}

describe("the workspace's members", () => {
  it("reads each member with its publishable flag", () => {
    const root = workspace("flags", {
      open: "",
      closed: "publish = false",
      empty: "publish = []",
      listed: 'publish = ["other-registry"]',
    });
    const members = workspaceMembers(root).sort((a, b) => a.name.localeCompare(b.name));
    assert.deepEqual(members, [
      { name: "closed", publishable: false },
      { name: "empty", publishable: false },
      { name: "listed", publishable: true },
      { name: "open", publishable: true },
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
