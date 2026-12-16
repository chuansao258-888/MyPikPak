#!/usr/bin/env node
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { createHash } from 'node:crypto';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const JSCPD_BIN = path.resolve(
  here,
  '..',
  '..',
  'ui',
  'node_modules',
  'jscpd',
  'bin',
  'jscpd'
);
const BASELINE_REL = 'tools/guards/cpd-baseline.json';
const USAGE =
  'node tools/guards/cpd-diff.mjs [--check] [--staged | --base <ref>] [--write-baseline] [--shrink]';
const MIN_TOKENS = 50;
const MIN_TOKENS_ENV = 'CPD_MIN_TOKENS';
const TOKEN_HASH_RE = /^[0-9a-f]{16}$/;
const IGNORE_GLOBS = [
  '**/tests/**',
  'tests/**',
  '**/test/**',
  'test/**',
  '**/__tests__/**',
  '**/generated/**',
  'generated/**',
  '**/preview/**',
  'preview/**',
  '**/node_modules/**',
  'node_modules/**',
  '**/target/**',
  'target/**',
  '**/*.test.*',
  '**/*.test-*',
  '**/*.spec.*',
].join(',');

const CPD_FIX =
  'fix: extract one shared implementation into the owning entry point — ui/src/components/index.ts for UI primitives, ui/src/domain/** for shared logic, crates/<crate>/src/lib.rs for Rust pub items — and import it; do not add a parallel copy.';

function parseArgs(argv) {
  const flags = {
    check: false,
    staged: false,
    base: null,
    writeBaseline: false,
    shrink: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--check') flags.check = true;
    else if (arg === '--staged') flags.staged = true;
    else if (arg === '--write-baseline') flags.writeBaseline = true;
    else if (arg === '--shrink') flags.shrink = true;
    else if (arg === '--base') {
      const value = argv[i + 1];
      if (!value || value.startsWith('--')) {
        console.error(`Missing value for --base\nfix: ${USAGE}`);
        process.exit(2);
      }
      flags.base = value;
      i += 1;
    } else if (arg.startsWith('--base=')) {
      const value = arg.slice('--base='.length);
      if (!value) {
        console.error(`Missing value for --base\nfix: ${USAGE}`);
        process.exit(2);
      }
      flags.base = value;
    } else {
      console.error(`Unknown argument: ${arg}\nfix: ${USAGE}`);
      process.exit(2);
    }
  }
  return flags;
}

function validateThreshold(raw, label) {
  if (typeof raw === 'number') {
    if (!Number.isFinite(raw) || raw <= 0) {
      throw new Error(
        `${label} must be a finite positive number (got ${raw}); fix: set a positive numeric token threshold`
      );
    }
    return raw;
  }
  if (typeof raw !== 'string' || raw.trim() === '') {
    throw new Error(
      `${label} must be a finite positive number (got ${JSON.stringify(raw)}); fix: set a positive numeric token threshold`
    );
  }
  const value = Number(raw);
  if (!Number.isFinite(value) || value <= 0) {
    throw new Error(
      `${label} must be a finite positive number (got ${JSON.stringify(raw)}); fix: set a positive numeric token threshold`
    );
  }
  return value;
}

function resolveMinTokens(env = process.env) {
  if (Object.prototype.hasOwnProperty.call(env, MIN_TOKENS_ENV)) {
    // Invalid overrides fail closed; gated checks never honor a valid override.
    validateThreshold(env[MIN_TOKENS_ENV], MIN_TOKENS_ENV);
  }
  return validateThreshold(MIN_TOKENS, 'CPD MIN_TOKENS');
}

function git(args, cwd) {
  return spawnSync('git', ['-C', cwd, ...args], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
}

function findRepoRoot(startDir) {
  const res = git(['rev-parse', '--show-toplevel'], startDir);
  if (res.status === 0 && res.stdout.trim()) {
    return res.stdout.trim();
  }
  return startDir;
}

function toPosix(p) {
  return p.split(path.sep).join('/');
}

function parseNameList(text) {
  return text
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean)
    .map((s) => s.replace(/\\/g, '/'));
}

function normalizeLoc(rawLoc, root) {
  const rawName = String(rawLoc?.name ?? '');
  const normalizedRaw = rawName.replace(/\\/g, '/');
  const abs = path.resolve(root, normalizedRaw);
  return {
    file: toPosix(path.relative(root, abs)),
    start: Number(rawLoc?.start ?? 0),
    end: Number(rawLoc?.end ?? 0),
  };
}

function compareLoc(a, b) {
  if (a.file !== b.file) return a.file.localeCompare(b.file);
  if (a.start !== b.start) return a.start - b.start;
  return a.end - b.end;
}

function normalizedFragment(fragment) {
  return String(fragment ?? '').replace(/\s+/g, ' ').trim();
}

function tokenHash(fragment) {
  const normalized = normalizedFragment(fragment);
  if (!normalized) {
    throw new Error(
      `jscpd report entry has an empty fragment; fix: re-run node tools/guards/cpd-diff.mjs --check with the pinned jscpd@4 install`
    );
  }
  return createHash('sha256').update(normalized).digest('hex').slice(0, 16);
}

function cloneKey(clone) {
  return `${clone.first.file}#${clone.hash}|${clone.second.file}#${clone.hash}`;
}

function locText(loc) {
  return `${loc.file}:${loc.start}-${loc.end}`;
}

function normalizeClone(duplicate, root) {
  const a = normalizeLoc(duplicate.firstFile, root);
  const b = normalizeLoc(duplicate.secondFile, root);
  const [first, second] = compareLoc(a, b) <= 0 ? [a, b] : [b, a];
  return {
    first,
    second,
    tokens: Number(duplicate.tokens ?? 0),
    hash: tokenHash(duplicate.fragment),
  };
}

function sortClones(clones) {
  return [...clones].sort((a, b) => cloneKey(a).localeCompare(cloneKey(b)));
}

function runJscpd(root, minTokens) {
  if (!existsSync(JSCPD_BIN)) {
    throw new Error(
      `jscpd not found at ui/node_modules/jscpd; fix: run npm --prefix ui install (adds jscpd@4) and re-run node tools/guards/cpd-diff.mjs --check`
    );
  }
  const outDir = mkdtempSync(path.join(tmpdir(), 'cpd-diff-'));
  try {
    const res = spawnSync(
      process.execPath,
      [
        JSCPD_BIN,
        '--min-tokens',
        String(minTokens),
        '--format',
        'rust,typescript,tsx,css',
        '--ignore',
        IGNORE_GLOBS,
        '--reporters',
        'json',
        '--output',
        outDir,
        '--silent',
        '--noTips',
        '.',
      ],
      { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }
    );
    if (res.error) {
      throw new Error(
        `failed to launch jscpd (${res.error.message}); fix: run npm --prefix ui install and re-run node tools/guards/cpd-diff.mjs --check`
      );
    }
    if (res.status !== 0) {
      throw new Error(
        `jscpd exited ${res.status} (${(res.stderr || res.stdout || '').trim()}); fix: run node tools/guards/cpd-diff.mjs --check from the repository root with ui/node_modules installed`
      );
    }
    const reportPath = path.join(outDir, 'jscpd-report.json');
    if (!existsSync(reportPath)) {
      // jscpd writes no report when there are no candidate files after ignores.
      return [];
    }
    const report = JSON.parse(readFileSync(reportPath, 'utf8'));
    const duplicates = Array.isArray(report?.duplicates)
      ? report.duplicates
      : [];
    const byKey = new Map();
    for (const duplicate of duplicates) {
      const clone = normalizeClone(duplicate, root);
      if (clone.first.file === clone.second.file) continue;
      const key = cloneKey(clone);
      const previous = byKey.get(key);
      if (!previous || clone.tokens > previous.tokens) byKey.set(key, clone);
    }
    return sortClones([...byKey.values()]);
  } finally {
    rmSync(outDir, { recursive: true, force: true });
  }
}

function baselinePath(root) {
  return path.join(root, BASELINE_REL);
}

function parseBaselineText(text, label) {
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch (err) {
    throw new Error(
      `${label} is not valid JSON (${err.message}); fix: regenerate it with node tools/guards/cpd-diff.mjs --write-baseline`
    );
  }
  const clones = Array.isArray(parsed) ? parsed : parsed?.clones;
  if (!Array.isArray(clones)) {
    throw new Error(
      `${label} must be a JSON object with a "clones" array; fix: regenerate it with node tools/guards/cpd-diff.mjs --write-baseline`
    );
  }
  const normalized = [];
  for (const clone of clones) {
    if (
      !clone ||
      !clone.first ||
      !clone.second ||
      typeof clone.first.file !== 'string' ||
      typeof clone.second.file !== 'string'
    ) {
      continue;
    }
    const hash = typeof clone.hash === 'string' ? clone.hash : '';
    if (!TOKEN_HASH_RE.test(hash)) {
      throw new Error(
        `${label} clone entry ${clone.first.file}:${clone.first.start}-${clone.first.end} missing normalized token hash; fix: regenerate it with node tools/guards/cpd-diff.mjs --write-baseline`
      );
    }
    if (clone.first.file === clone.second.file) continue;
    normalized.push({
      first: {
        file: clone.first.file,
        start: Number(clone.first.start ?? 0),
        end: Number(clone.first.end ?? 0),
      },
      second: {
        file: clone.second.file,
        start: Number(clone.second.start ?? 0),
        end: Number(clone.second.end ?? 0),
      },
      tokens: Number(clone.tokens ?? 0),
      hash,
    });
  }
  return { clones: sortClones(normalized) };
}

function loadBaseline(root) {
  const p = baselinePath(root);
  if (!existsSync(p)) return null;
  return parseBaselineText(readFileSync(p, 'utf8'), BASELINE_REL);
}

function loadBaselineFromIndex(root) {
  const res = git(['show', `:${BASELINE_REL}`], root);
  if (res.status !== 0) {
    throw new Error(
      `baseline missing or unreadable in git index at ${BASELINE_REL} (${res.stderr.trim()}); fix: git add ${BASELINE_REL} and run ${USAGE} --staged`
    );
  }
  return parseBaselineText(res.stdout, `index:${BASELINE_REL}`);
}

function writeBaselineFile(root, baseline) {
  const p = baselinePath(root);
  mkdirSync(path.dirname(p), { recursive: true });
  writeFileSync(p, `${JSON.stringify(baseline, null, 2)}\n`, 'utf8');
}

function changedFiles(root, flags) {
  if (flags.staged) {
    const res = git(
      ['diff', '--cached', '--name-only', '--diff-filter=ACMR'],
      root
    );
    if (res.status !== 0) {
      throw new Error(
        `git diff --cached failed (${res.stderr.trim()}); fix: run ${USAGE} --staged inside the git worktree`
      );
    }
    return new Set(parseNameList(res.stdout));
  }
  if (flags.base) {
    const res = git(
      ['diff', '--name-only', '--diff-filter=ACMR', flags.base],
      root
    );
    if (res.status !== 0) {
      throw new Error(
        `git diff against base "${flags.base}" failed (${res.stderr.trim()}); fix: pass an existing git ref to --base <ref>, e.g. ${USAGE}`
      );
    }
    const untracked = git(['ls-files', '--others', '--exclude-standard'], root);
    if (untracked.status !== 0) {
      throw new Error(
        `git ls-files failed (${untracked.stderr.trim()}); fix: run ${USAGE} --base <ref> inside the git worktree`
      );
    }
    return new Set([
      ...parseNameList(res.stdout),
      ...parseNameList(untracked.stdout),
    ]);
  }
  return null;
}

function formatFail(clone) {
  const head = `GATE FAIL CPD ${locText(clone.first)} <-> ${locText(clone.second)}: baseline 0 → now 1 clone pair (tokens ${clone.tokens})`;
  return `${head}\n  ${CPD_FIX}`;
}

function runCheck(root, flags) {
  const minTokens = resolveMinTokens();
  const baseline = flags.staged
    ? loadBaselineFromIndex(root)
    : loadBaseline(root);
  if (baseline === null) {
    console.error(
      `GATE FAIL: baseline missing at ${BASELINE_REL}; fix: run node tools/guards/cpd-diff.mjs --write-baseline`
    );
    return 1;
  }
  const current = runJscpd(root, minTokens);
  const changed = changedFiles(root, flags);
  const baselineKeys = new Set(baseline.clones.map((clone) => cloneKey(clone)));
  const fails = [];
  for (const clone of current) {
    if (
      changed !== null &&
      !changed.has(clone.first.file) &&
      !changed.has(clone.second.file)
    ) {
      continue;
    }
    if (!baselineKeys.has(cloneKey(clone))) {
      fails.push(clone);
    }
  }
  for (const fail of fails) {
    console.log(formatFail(fail));
  }
  if (fails.length > 0) {
    return 1;
  }
  console.log('GATE OK');
  return 0;
}

function runWriteBaseline(root, flags) {
  const minTokens = resolveMinTokens();
  const existing = loadBaseline(root);
  if (existing !== null && !flags.shrink) {
    console.error(
      `GATE REFUSE: ${BASELINE_REL} already exists; use --shrink to lower it\nfix: node tools/guards/cpd-diff.mjs --shrink`
    );
    return 1;
  }
  if (existing === null) {
    if (flags.shrink && !flags.writeBaseline) {
      console.error(
        `GATE REFUSE: ${BASELINE_REL} does not exist; run --write-baseline\nfix: node tools/guards/cpd-diff.mjs --write-baseline`
      );
      return 1;
    }
    const fresh = { clones: runJscpd(root, minTokens) };
    writeBaselineFile(root, fresh);
    console.log(
      `Baseline written: ${BASELINE_REL} (${fresh.clones.length} clone pairs)`
    );
    return 0;
  }

  const currentByKey = new Map(
    runJscpd(root, minTokens).map((clone) => [cloneKey(clone), clone])
  );
  const kept = [];
  let removed = 0;
  let refreshed = 0;
  for (const clone of existing.clones) {
    const currentClone = currentByKey.get(cloneKey(clone));
    if (currentClone) {
      refreshed += 1;
      kept.push(currentClone);
    } else {
      removed += 1;
      console.log(
        `GATE SHRINK CPD ${locText(clone.first)} <-> ${locText(clone.second)}: removed`
      );
    }
  }
  writeBaselineFile(root, { clones: sortClones(kept) });
  console.log(
    `Baseline shrunk: ${BASELINE_REL} (${removed} removed, ${refreshed} refreshed)`
  );
  return 0;
}

function main() {
  const flags = parseArgs(process.argv.slice(2));
  const root = findRepoRoot(process.cwd());

  if (flags.writeBaseline || flags.shrink) {
    process.exitCode = runWriteBaseline(root, flags);
    return;
  }
  process.exitCode = runCheck(root, flags);
}

try {
  main();
} catch (err) {
  const message = err && err.message ? err.message : String(err);
  const suffix = /fix:/.test(message) ? '' : `; fix: run ${USAGE}`;
  console.error(`GATE FAIL: ${message}${suffix}`);
  process.exitCode = 1;
}
