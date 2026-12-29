import { parseArgs } from "node:util";

const NUMBER = "(?:0|[1-9]\\d*)";
const IDENTIFIER = `(?:${NUMBER}|\\d*[A-Za-z-][0-9A-Za-z-]*)`;
const CORE = `${NUMBER}\\.${NUMBER}\\.${NUMBER}`;
export const VERSION = new RegExp(`^${CORE}(?:-${IDENTIFIER}(?:\\.${IDENTIFIER})*)?$`);
export const RELEASE_TAG = new RegExp(`^v${CORE}$`);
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
