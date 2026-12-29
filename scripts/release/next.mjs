import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";

import { SIGNERS, tagProblem } from "./check-tag.mjs";
import { BRANCH, commandLine, isReleaseTag, isVersion, usageError } from "./cli.mjs";
import { missingForTag, publishedForTag } from "./missing.mjs";

export const ABANDONED = "scripts/release/abandoned.txt";

const SEED = "v0.0.0";
const SIGNATURE_START = /^-----BEGIN (SSH|PGP) SIGNATURE-----$/m;

function git(cwd, env, ...args) {
  return execFileSync("git", args, { cwd, env, encoding: "utf8" });
}

export function releaseTags(cwd, env, commit = "HEAD") {
  return git(cwd, env, "tag", "--list", "v*", "--merged", commit, "--sort=-v:refname")
    .split("\n")
    .filter((name) => isReleaseTag(name));
}

function presentItems(held, version) {
  return [...held.published, ...(held.githubRelease ? [] : [`GitHub release v${version}`])];
}

function handSteps(held, tag) {
  const items = [...held.crates];
  const steps = [];
  if (items.length > 0) steps.push("publish the missing packages from the tagged commit");
  if (held.githubRelease) {
    items.push(`GitHub release ${tag}`);
    steps.push(`run gh release create ${tag} --verify-tag`);
  }
  return { items, steps };
}

function endLine(text) {
  return `${text.trimEnd()}\n`;
}

export function isPrerelease(version) {
  return Number(version.split(".")[0]) === 0;
}

export function releaseRules(version) {
  return isPrerelease(version) ? [{ breaking: true, release: "minor" }] : [];
}

export function parseAbandoned(text, path) {
  if (text === "") {
    return [];
  }
  const lines = text.split("\n");
  if (lines.pop() !== "") {
    throw new Error(`${path}: the last line must end with a newline`);
  }
  lines.forEach((line, index) => {
    if (!isVersion(line)) {
      throw new Error(`${path} line ${index + 1}: ${JSON.stringify(line)} is not a version`);
    }
  });
  return lines;
}

export function readAbandoned(cwd, path = ABANDONED) {
  try {
    return parseAbandoned(readFileSync(`${cwd}/${path}`, "utf8"), path);
  } catch (error) {
    if (error.code === "ENOENT") {
      return [];
    }
    throw error;
  }
}

function tagNotes(cwd, env, tag) {
  const message = git(cwd, env, "for-each-ref", `refs/tags/${tag}`, "--format=%(contents)");
  const signature = SIGNATURE_START.exec(message);
  return endLine(signature ? message.slice(0, signature.index) : message);
}

function resumed({ cwd, env, tag, previous }) {
  const version = tag.slice(1);
  return {
    version,
    notes: tagNotes(cwd, env, tag),
    prerelease: isPrerelease(version),
    resume: true,
    sha: git(cwd, env, "rev-parse", "--verify", `refs/tags/${tag}^{commit}`).trim(),
    previous,
  };
}

function hasMissing({ crates, githubRelease }) {
  return crates.length > 0 || githubRelease;
}

export async function nextRelease({
  cwd, env, repositoryUrl, branch, abandoned, missing, published, release = false, signers = SIGNERS,
}) {
  const reachable = releaseTags(cwd, env);
  if (reachable.length === 0) {
    throw new Error(
      `no v* tag is reachable from HEAD; push the signed seed tag ${SEED} on a commit of main first ` +
      `(CONTRIBUTING.md, "Releasing"), so the first release is 0.1.0 when a feat or breaking change ` +
      `follows it, 0.0.1 for fixes alone`,
    );
  }
  function verifyTag(tag, state) {
    const commit = git(cwd, env, "rev-parse", "--verify", `refs/tags/${tag}^{commit}`).trim();
    const problem = tagProblem({ cwd, env, tag, commit, signers, branch });
    if (problem) {
      const messages = {
        incomplete:
          `${tag} fails the tag check: ${problem}. If the release job made it, a repository admin re-signs it on ` +
          `the same commit with a key in ${signers}; otherwise the admin deletes the protected tag, which is safe ` +
          `only while nothing of ${tag.slice(1)} is published.`,
        complete:
          `${tag} is not the signed release tag: ${problem}. A repository admin must restore the signed tag, ` +
          `or re-sign it on the same commit with a key in ${signers}.`,
        abandoned:
          `${tag} is listed in ${ABANDONED} but fails the tag check: ${problem}. A repository admin re-signs it ` +
          `on the same commit with a key in ${signers}, or, only while nothing of ${tag.slice(1)} is published, ` +
          `deletes it and removes ${tag.slice(1)} from ${ABANDONED} in a pull request.`,
      };
      throw new Error(messages[state]);
    }
  }

  function verifySeed() {
    const commit = git(cwd, env, "rev-parse", "--verify", `refs/tags/${SEED}^{commit}`).trim();
    const problem = tagProblem({ cwd, env, tag: SEED, commit, signers, branch });
    if (problem) {
      throw new Error(
        `the seed tag ${SEED} cannot start a release: ${problem}. A repository admin must delete the protected tag.`,
      );
    }
  }

  for (const version of abandoned) {
    if (git(cwd, env, "tag", "--list", `v${version}`).trim() === "") {
      throw new Error(`${ABANDONED}: ${version} has no tag v${version}`);
    }
  }
  const [newest, before] = reachable.filter((tag) => tag !== SEED && !abandoned.includes(tag.slice(1)));
  if (!newest && reachable.includes(SEED)) {
    verifySeed();
  }

  for (const tag of reachable.filter((name) => name !== SEED && abandoned.includes(name.slice(1)))) {
    const version = tag.slice(1);
    let held;
    try {
      held = await published({ version, ref: `refs/tags/${tag}` });
    } catch (error) {
      throw new Error(`reading the abandoned tag ${tag} listed in ${ABANDONED}: ${error.message}`, { cause: error });
    }
    const present = presentItems(held, version);
    if (present.length > 0) {
      const { steps } = handSteps(held, tag);
      const ending = steps.length > 0 ? `, then finish ${tag} by hand: ${steps.join(", then ")}.` : `; ${tag} is complete.`;
      throw new Error(
        `${tag} is listed in ${ABANDONED} but ${present.join(", ")} is already published; a version is ` +
        `abandoned only while nothing of it is published. Remove ${version} from ${ABANDONED} in a pull ` +
        `request${ending}`,
      );
    }
  }

  const newestIncomplete = newest && hasMissing(await missing({ version: newest.slice(1), ref: `refs/tags/${newest}` }));
  if (newest) {
    verifyTag(newest, newestIncomplete ? "incomplete" : "complete");
  }
  const unfinished = before && await missing({ version: before.slice(1), ref: `refs/tags/${before}` });
  if (unfinished && hasMissing(unfinished)) {
    verifyTag(before, "incomplete");
    const { items, steps } = handSteps(unfinished, before);
    const present = presentItems(unfinished, before.slice(1));
    const abandoning = present.length === 0
      ? `To abandon it, add ${before.slice(1)} to ${ABANDONED} in a pull request.`
      : `${present.join(", ")} is already published, so ${before.slice(1)} can only be finished, not abandoned.`;
    throw new Error(`${before} is missing ${items.join(", ")}. To finish it by hand, ${steps.join(", then ")}. ${abandoning}`);
  }
  if (newestIncomplete) {
    return resumed({ cwd, env, tag: newest, previous: before ? before.slice(1) : null });
  }

  if (reachable[0] !== newest && reachable[0] !== SEED) {
    verifyTag(reachable[0], "abandoned");
  }

  delete process.env.GH_TOKEN;
  const releaseEnv = { ...env };
  delete releaseEnv.GH_TOKEN;
  const { default: semanticRelease } = await import("semantic-release");
  const preset = "conventionalcommits";
  const result = await semanticRelease(
    {
      branches: [branch],
      repositoryUrl,
      tagFormat: "v${version}",
      dryRun: true,
      ci: false,
      plugins: [
        ["@semantic-release/commit-analyzer", { preset, releaseRules: releaseRules(reachable[0].slice(1)) }],
        ["@semantic-release/release-notes-generator", { preset }],
      ],
    },
    { cwd, env: releaseEnv, stdout: process.stderr, stderr: process.stderr },
  );
  if (!result || !result.nextRelease) {
    return null;
  }
  const { version, notes } = result.nextRelease;
  if (release) {
    const held = await missing({ version, ref: "HEAD" });
    const present = presentItems(held, version);
    if (present.length > 0) {
      throw new Error(
        `v${version} is already published (${present.join(", ")}) but no tag on this branch holds it: ` +
        `a release tag was deleted or moved. A repository admin restores the signed tag v${version} on the ` +
        `commit those packages came from, or re-signs it there with a key in ${signers}; ` +
        `a published tag is never deleted.`,
      );
    }
  }
  return {
    version,
    notes: endLine(notes),
    prerelease: isPrerelease(version),
    resume: false,
    sha: git(cwd, env, "rev-parse", "--verify", "HEAD").trim(),
    previous: newest ? newest.slice(1) : null,
  };
}

if (import.meta.main) {
  const usage = "next.mjs [--branch <name>] [--release]";
  const { values } = commandLine(usage, {
    branch: { type: "string", default: "main" },
    release: { type: "boolean", default: false },
  });
  if (!BRANCH.test(values.branch)) {
    usageError(usage, `${JSON.stringify(values.branch)} is not a branch name`);
  }
  const cwd = process.cwd();
  const env = process.env;
  const registryEnv = { ...env };
  try {
    const release = await nextRelease({
      cwd,
      env,
      repositoryUrl: git(cwd, env, "remote", "get-url", "origin").trim(),
      branch: values.branch,
      release: values.release,
      abandoned: readAbandoned(cwd),
      missing: ({ version, ref }) => missingForTag({ cwd, env: registryEnv, version, ref }),
      published: ({ version, ref }) => publishedForTag({ cwd, env: registryEnv, version, ref }),
    });
    process.stdout.write(`${JSON.stringify(release)}\n`);
  } catch (error) {
    console.error(`next: ${error.message}`);
    process.exit(1);
  }
}
