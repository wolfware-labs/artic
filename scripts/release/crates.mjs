import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

import { commandLine } from "./cli.mjs";

const METADATA_MAX_BYTES = 64 * 1024 * 1024;

export class CargoMetadataError extends Error {
  name = "CargoMetadataError";
}

export function membersOf(metadata) {
  return metadata.packages.map(({ name, version, publish }) => ({
    name,
    version,
    publishable: (publish ?? null) === null || (Array.isArray(publish) && publish.includes("crates-io")),
  }));
}

export function publishableNames(members) {
  return members
    .filter((member) => member.publishable)
    .map((member) => member.name)
    .sort();
}

export function workspaceMembers(cwd, env = process.env) {
  let output;
  try {
    output = execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], {
      cwd,
      env,
      encoding: "utf8",
      maxBuffer: METADATA_MAX_BYTES,
      stdio: ["ignore", "pipe", "pipe"],
    });
  } catch (error) {
    throw new CargoMetadataError(`cargo metadata failed:\n${error.stderr ?? error.message}`, { cause: error });
  }
  return membersOf(JSON.parse(output));
}

if (import.meta.main) {
  const { positionals } = commandLine("crates.mjs <metadata.json>", {}, 1);
  try {
    const names = publishableNames(membersOf(JSON.parse(readFileSync(positionals[0], "utf8"))));
    process.stdout.write(names.map((name) => `${name}\n`).join(""));
  } catch (error) {
    console.error(`crates: ${error.message}`);
    process.exit(1);
  }
}
