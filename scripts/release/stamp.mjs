import { readFileSync, writeFileSync } from "node:fs";

import { VERSION, commandLine, usageError } from "./cli.mjs";

import { CargoMetadataError, workspaceMembers } from "./crates.mjs";

const PLACEHOLDER = "0.0.0";
const PIN_PLACEHOLDER = `=${PLACEHOLDER}`;

export const CARGO = "Cargo.toml";
export const LOCKS = ["Cargo.lock", "fuzz/Cargo.lock"];

export class StampError extends Error {
  name = "StampError";
}

function read(path) {
  try {
    return readFileSync(path, "utf8");
  } catch (error) {
    if (error.code === "ENOENT") {
      throw new StampError(`${path} is missing`);
    }
    throw error;
  }
}

function expectPlaceholder(path, what, found, placeholder = PLACEHOLDER) {
  if (found !== placeholder) {
    throw new StampError(`${path}: ${what} is ${found}, not ${placeholder}; a stamped tree is not stamped again`);
  }
}

function sectionRange(lines, header) {
  const starts = lines.flatMap((line, index) => (line.trim() === header ? [index] : []));
  if (starts.length !== 1) {
    throw new StampError(`${CARGO}: expected one ${header} section, found ${starts.length}`);
  }
  const start = starts[0] + 1;
  const length = lines.slice(start).findIndex((line) => line.startsWith("["));
  return [start, length === -1 ? lines.length : start + length];
}

export function stampCargo(text, version, listMembers) {
  const lines = text.split("\n");

  const [packageStart, packageEnd] = sectionRange(lines, "[workspace.package]");
  const versionLines = [];
  for (let index = packageStart; index < packageEnd; index += 1) {
    const match = /^(version\s*=\s*")([^"]*)(".*)$/.exec(lines[index]);
    if (match) {
      versionLines.push({ index, match });
    }
  }
  if (versionLines.length !== 1) {
    throw new StampError(`${CARGO}: expected one [workspace.package] version, found ${versionLines.length}`);
  }
  const [{ index: versionIndex, match: versionMatch }] = versionLines;
  expectPlaceholder(CARGO, "the [workspace.package] version", versionMatch[2]);

  const members = listMembers();
  const [depsStart, depsEnd] = sectionRange(lines, "[workspace.dependencies]");
  const names = new Set(members.map((member) => member.name));
  const pins = new Map();
  for (let index = depsStart; index < depsEnd; index += 1) {
    const match = /^([A-Za-z0-9_-]+)(\s*=\s*\{[^\n]*?(?<![-\w])version\s*=\s*")([^"]*)(")/.exec(lines[index]);
    if (match && names.has(match[1])) {
      pins.set(match[1], { index, match });
    }
  }
  for (const member of members.filter((m) => m.publishable)) {
    if (!pins.has(member.name)) {
      throw new StampError(`${CARGO}: no pin of ${member.name} with a version in [workspace.dependencies]`);
    }
  }
  for (const [name, { match }] of pins) {
    expectPlaceholder(CARGO, `the pin of ${name}`, match[3], PIN_PLACEHOLDER);
  }

  lines[versionIndex] = `${versionMatch[1]}${version}${versionMatch[3]}`;
  for (const { index, match } of pins.values()) {
    lines[index] = lines[index].replace(match[0], `${match[1]}${match[2]}=${version}${match[4]}`);
  }
  return lines.join("\n");
}

export function stampLock(path, text, members) {
  const wanted = new Map(members.map((member) => [member.name, member.version]));
  const lines = text.split("\n");
  let start = -1;
  const blocks = [];
  lines.forEach((line, index) => {
    if (line.startsWith("[")) {
      if (start !== -1) {
        blocks.push([start, index]);
      }
      start = line === "[[package]]" ? index : -1;
    }
  });
  if (start !== -1) {
    blocks.push([start, lines.length]);
  }
  for (const [from, to] of blocks) {
    const block = lines.slice(from, to);
    if (block.some((line) => line.startsWith("source = "))) {
      continue;
    }
    const name = /^name = "([^"]*)"$/.exec(block.find((line) => line.startsWith("name = ")) ?? "")?.[1];
    if (!wanted.has(name)) {
      continue;
    }
    const at = from + block.findIndex((line) => line.startsWith("version = "));
    const found = /^version = "([^"]*)"$/.exec(lines[at])?.[1];
    if (found !== PLACEHOLDER && found !== wanted.get(name)) {
      throw new StampError(
        `${path}: the entry of ${name} is at ${found}, not ${PLACEHOLDER} or its manifest's ${wanted.get(name)}`,
      );
    }
    lines[at] = `version = "${wanted.get(name)}"`;
  }
  return lines.join("\n");
}

export function stamp(cwd, version) {
  const cargoPath = `${cwd}/${CARGO}`;
  const original = read(cargoPath);
  const stamped = stampCargo(original, version, () => workspaceMembers(cwd));
  const locks = LOCKS.map((path) => [path, read(`${cwd}/${path}`)]);
  writeFileSync(cargoPath, stamped);
  let changes;
  try {
    const members = workspaceMembers(cwd);
    changes = locks.map(([path, text]) => [path, stampLock(path, text, members)]);
  } catch (error) {
    writeFileSync(cargoPath, original);
    throw error;
  }
  for (const [path, text] of changes) {
    writeFileSync(`${cwd}/${path}`, text);
  }
  return [CARGO, ...changes.map(([path]) => path)];
}

if (import.meta.main) {
  const usage = "stamp.mjs <version>";
  const { positionals } = commandLine(usage, {}, 1);
  const [version] = positionals;
  if (!VERSION.test(version)) {
    usageError(usage, `${JSON.stringify(version)} is not a version`);
  }
  try {
    const paths = stamp(process.cwd(), version);
    console.log(`stamped ${version}: ${paths.join(", ")}`);
  } catch (error) {
    if (!(error instanceof StampError || error instanceof CargoMetadataError)) {
      throw error;
    }
    console.error(`stamp: ${error.message}`);
    process.exit(1);
  }
}
