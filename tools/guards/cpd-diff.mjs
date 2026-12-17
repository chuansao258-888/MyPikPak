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
const PAIR_KEY_RE = /^[0-9a-f]{16}\|[0-9a-f]{16}$/;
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
    startColumn: Number(rawLoc?.startLoc?.column ?? 1),
    endColumn: Number(rawLoc?.endLoc?.column ?? 1),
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

function hashNormalized(text) {
  return createHash('sha256').update(normalizedFragment(text)).digest('hex').slice(0, 16);
}

function tokenHash(fragment) {
  const normalized = normalizedFragment(fragment);
  if (!normalized) {
    throw new Error(
      `jscpd report entry has an empty fragment; fix: re-run node tools/guards/cpd-diff.mjs --check with the pinned jscpd@4 install`
    );
  }
  return hashNormalized(normalized);
}

function fileInfo(root, rel, cache) {
  if (cache.has(rel)) return cache.get(rel);
  let info = null;
  try {
    const text = readFileSync(path.join(root, rel), 'utf8');
    const lineStarts = [0];
    for (let i = 0; i < text.length; i += 1) {
      if (text[i] === '\n') lineStarts.push(i + 1);
    }
    info = { text, lineStarts, lineCount: text.split(/\r?\n/).length };
  } catch {
    info = null;
  }
  cache.set(rel, info);
  return info;
}

function sliceFragment(info, loc) {
  if (!info) return null;
  if (!Number.isInteger(loc.start) || !Number.isInteger(loc.end)) return null;
  if (loc.start < 1 || loc.end < loc.start || loc.end > info.lineCount) return null;
  const startLine = info.lineStarts[loc.start - 1];
  const endLine = info.lineStarts[loc.end - 1];
  if (startLine === undefined || endLine === undefined) return null;
  const startIdx = startLine + Math.max(0, (loc.startColumn || 1) - 1);
  const endIdx = endLine + Math.max(0, (loc.endColumn || 1) - 1);
  if (endIdx <= startIdx || endIdx > info.text.length) return null;
  return info.text.substring(startIdx, endIdx);
}

function fragmentContentHash(root, loc, cache) {
  const fragment = sliceFragment(fileInfo(root, loc.file, cache), loc);
  if (fragment === null || !normalizedFragment(fragment)) return null;
  return hashNormalized(fragment);
}

function cloneKey(clone) {
  return clone.key;
}

function legacyCloneKey(clone) {
  return `${clone.first.file}#${clone.hash}|${clone.second.file}#${clone.hash}`;
}

function locText(loc) {
  return `${loc.file}:${loc.start}-${loc.end}`;
}

// A Rust trait method signature is mirrored by every impl's signature as the
// language requires: a pair where BOTH fragments are one fn signature (only
// comments/attributes before `fn`, at most one body line after the `{`/`;`
// that ends the signature) is not a clone. Copied logic in bodies still counts.
const RUST_FN_LINE_RE = /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+\w+/;
const RUST_PREAMBLE_RE = /^\s*(?:$|\/\/|#\[|#!\[|\}\s*$|(?:pub(?:\([^)]*\))?\s+)?(?:unsafe\s+)?(?:trait|impl)\b[^;]*\{\s*$)/;

function isSignatureOnlyFragment(root, loc, cache) {
  const info = fileInfo(root, loc.file, cache);
  if (!info) return false;
  const lines = info.text.split(/\r?\n/).slice(Math.max(0, loc.start - 1), loc.end);
  const fnAt = lines.findIndex((line) => RUST_FN_LINE_RE.test(line));
  if (fnAt < 0) return false;
  if (!lines.slice(0, fnAt).every((line) => RUST_PREAMBLE_RE.test(line))) return false;
  let endAt = -1;
  for (let i = fnAt; i < lines.length; i += 1) {
    if (/[{;]\s*$/.test(lines[i])) {
      endAt = i;
      break;
    }
  }
  if (endAt < 0) return true; // fragment ends inside the signature
  const bodyLines = lines.slice(endAt + 1).filter((line) => line.trim() !== '');
  return bodyLines.length <= 1;
}

// Two modules that implement the same port import the same types: a pair where
// BOTH fragments lie entirely inside Rust `use` statements (blank and comment
// lines aside) is an import list, not copied logic.
const RUST_USE_START_RE = /^\s*(?:pub(?:\([^)]*\))?\s+)?use\s/;

function rustUseLineMask(text) {
  const lines = text.split(/\r?\n/);
  const mask = new Array(lines.length).fill(false);
  let inUse = false;
  for (let i = 0; i < lines.length; i += 1) {
    if (!inUse && RUST_USE_START_RE.test(lines[i])) inUse = true;
    if (inUse) {
      mask[i] = true;
      if (/;\s*(?:\/\/.*)?$/.test(lines[i])) inUse = false;
    }
  }
  return mask;
}

function isImportOnlyFragment(root, loc, cache) {
  const info = fileInfo(root, loc.file, cache);
  if (!info) return false;
  info.useMask ??= rustUseLineMask(info.text);
  const lines = info.text.split(/\r?\n/);
  // jscpd token windows spill into the first token(s) after the imports: like
  // the signature mirror, one trailing non-import line is tolerated.
  let useLines = 0;
  let tail = 0;
  for (let i = Math.max(0, loc.start - 1); i < Math.min(loc.end, lines.length); i += 1) {
    const trimmed = lines[i].trim();
    if (trimmed === '' || trimmed.startsWith('//')) continue;
    if (info.useMask[i]) {
      if (tail > 0) return false;
      useLines += 1;
    } else {
      tail += 1;
    }
  }
  return useLines > 0 && tail <= 1;
}

function isTraitSignatureMirror(root, clone, cache) {
  if (!clone.first.file.endsWith('.rs') || !clone.second.file.endsWith('.rs')) return false;
  return (
    (isSignatureOnlyFragment(root, clone.first, cache) &&
      isSignatureOnlyFragment(root, clone.second, cache)) ||
    (isImportOnlyFragment(root, clone.first, cache) && isImportOnlyFragment(root, clone.second, cache))
  );
}

function normalizeClone(duplicate, root, cache) {
  const a = normalizeLoc(duplicate.firstFile, root);
  const b = normalizeLoc(duplicate.secondFile, root);
  const [first, second] = compareLoc(a, b) <= 0 ? [a, b] : [b, a];
  const fragmentHash = tokenHash(duplicate.fragment);
  const hashFirst = fragmentContentHash(root, first, cache) ?? fragmentHash;
  const hashSecond = fragmentContentHash(root, second, cache) ?? fragmentHash;
  const key = [hashFirst, hashSecond].sort().join('|');
  return {
    first,
    second,
    tokens: Number(duplicate.tokens ?? 0),
    hash: fragmentHash,
    key,
  };
}

function sortClones(clones) {
  const keyOf = (clone) => clone.key ?? legacyCloneKey(clone);
  return [...clones].sort((a, b) => keyOf(a).localeCompare(keyOf(b)));
}

function baselineClone(clone) {
  return {
    first: { file: clone.first.file, start: clone.first.start, end: clone.first.end },
    second: { file: clone.second.file, start: clone.second.start, end: clone.second.end },
    tokens: clone.tokens,
    hash: clone.hash,
    key: clone.key,
  };
}

function buildBaseline(clones) {
  return { clones: sortClones(clones.map(baselineClone)) };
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
    const cache = new Map();
    for (const duplicate of duplicates) {
      const clone = normalizeClone(duplicate, root, cache);
      if (clone.first.file === clone.second.file) continue;
      if (isTraitSignatureMirror(root, clone, cache)) continue;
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

function parseBaselineText(text, label, { allowLegacy = false } = {}) {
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
    let key = null;
    if (clone.key !== undefined) {
      if (typeof clone.key !== 'string' || !PAIR_KEY_RE.test(clone.key)) {
        throw new Error(
          `${label} clone entry ${clone.first.file}:${clone.first.start}-${clone.first.end} has an invalid pair content key; fix: regenerate it with node tools/guards/cpd-diff.mjs --shrink`
        );
      }
      key = clone.key;
    } else if (!allowLegacy) {
      throw new Error(
        `${label} clone entry ${clone.first.file}:${clone.first.start}-${clone.first.end} missing pair content key (legacy path-keyed baseline); fix: run node tools/guards/cpd-diff.mjs --shrink to convert the baseline`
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
      key,
    });
  }
  return { clones: sortClones(normalized) };
}

function loadBaseline(root, opts = {}) {
  const p = baselinePath(root);
  if (!existsSync(p)) return null;
  return parseBaselineText(readFileSync(p, 'utf8'), BASELINE_REL, opts);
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
  const baselineKeys = new Set(baseline.clones.map((clone) => clone.key));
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
  const existing = loadBaseline(root, { allowLegacy: true });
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
    const fresh = buildBaseline(runJscpd(root, minTokens));
    writeBaselineFile(root, fresh);
    console.log(
      `Baseline written: ${BASELINE_REL} (${fresh.clones.length} clone pairs)`
    );
    return 0;
  }

  const currentClones = runJscpd(root, minTokens);
  const currentByKey = new Map(
    currentClones.map((clone) => [cloneKey(clone), clone])
  );
  const currentByLegacyKey = new Map();
  for (const clone of currentClones) {
    const legacyKey = legacyCloneKey(clone);
    if (!currentByLegacyKey.has(legacyKey)) currentByLegacyKey.set(legacyKey, clone);
  }
  const keptByKey = new Map();
  let removed = 0;
  let refreshed = 0;
  let converted = 0;
  for (const clone of existing.clones) {
    let currentClone = null;
    if (clone.key) {
      currentClone = currentByKey.get(clone.key) ?? null;
    } else {
      currentClone = currentByLegacyKey.get(legacyCloneKey(clone)) ?? null;
      if (currentClone) converted += 1;
    }
    if (currentClone) {
      refreshed += 1;
      keptByKey.set(cloneKey(currentClone), currentClone);
    } else {
      removed += 1;
      console.log(
        `GATE SHRINK CPD ${locText(clone.first)} <-> ${locText(clone.second)}: removed`
      );
    }
  }
  const shrunk = buildBaseline([...keptByKey.values()]);
  writeBaselineFile(root, shrunk);
  const convertedNote = converted > 0 ? `, ${converted} converted` : '';
  console.log(
    `Baseline shrunk: ${BASELINE_REL} (${removed} removed, ${refreshed} refreshed${convertedNote}; ${shrunk.clones.length} clone pairs)`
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
