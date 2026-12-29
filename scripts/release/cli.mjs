import { parseArgs } from "node:util";

const NUMBER = "(?:0|[1-9]\\d*)";
const IDENTIFIER = `(?:${NUMBER}|\\d*[A-Za-z-][0-9A-Za-z-]*)`;
const CORE = `${NUMBER}\\.${NUMBER}\\.${NUMBER}`;
const VERSION = new RegExp(`^${CORE}(?:-${IDENTIFIER}(?:\\.${IDENTIFIER})*)?$`);
const RELEASE_TAG = new RegExp(`^v${CORE}$`);

const safeNumber = (part) => !/^\d+$/.test(part) || Number.isSafeInteger(Number(part));

export function isVersion(text) {
  if (!VERSION.test(text)) {
    return false;
  }
  const dash = text.indexOf("-");
  const core = dash < 0 ? text : text.slice(0, dash);
  const identifiers = dash < 0 ? [] : text.slice(dash + 1).split(".");
  return [...core.split("."), ...identifiers].every(safeNumber);
}

export function isReleaseTag(text) {
  return RELEASE_TAG.test(text) && text.slice(1).split(".").every(safeNumber);
}

export const BRANCH = /^[A-Za-z0-9][A-Za-z0-9._/-]*$/;

export function commandLine(usage, options, positionals = 0) {
  let parsed;
  try {
    parsed = parseArgs({ options, allowPositionals: positionals > 0 });
  } catch (error) {
    usageError(usage, error.message);
  }
  if (parsed.positionals.length !== positionals) {
    usageError(usage, `expected ${positionals} arguments, got ${parsed.positionals.length}`);
  }
  return parsed;
}

export function usageError(usage, reason) {
  console.error(`${reason}\nusage: ${usage}`);
  process.exit(2);
}
