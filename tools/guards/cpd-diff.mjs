#!/usr/bin/env node
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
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

function locKey(loc) {
  return `${loc.file}:${loc.start}-${loc.end}`;
}

function cloneKey(clone) {
  return `${locKey(clone.first)}|${locKey(clone.second)}`;
}

function locText(loc) {
  return `${loc.file}:${loc.start}-${loc.end}`;
}

function normalizeClone(duplicate, root) {
  const a = normalizeLoc(duplicate.firstFile, root);
  const b = normalizeLoc(duplicate.secondFile, root);
  const [first, second] = compareLoc(a, b) <= 0 ? [a, b] : [b, a];
  return { first, second, tokens: Number(duplicate.tokens ?? 0) };
}

function sortClones(clones) {
  return [...clones].sort((a, b) => cloneKey(a).localeCompare(cloneKey(b)));
}

function runJscpd(root) {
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
        '50',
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

function loadBaseline(root) {
  const p = baselinePath(root);
  if (!existsSync(p)) return null;
  const parsed = JSON.parse(readFileSync(p, 'utf8'));
  const clones = Array.isArray(parsed) ? parsed : parsed?.clones;
  if (!Array.isArray(clones)) {
    throw new Error(
      `${BASELINE_REL} must be a JSON object with a "clones" array; fix: regenerate it with node tools/guards/cpd-diff.mjs --write-baseline`
    );
  }
  const normalized = clones
    .filter(
      (clone) =>
        clone &&
        clone.first &&
        clone.second &&
        typeof clone.first.file === 'string' &&
        typeof clone.second.file === 'string'
    )
    .map((clone) => ({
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
    }));
  return { clones: sortClones(normalized) };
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
  const baseline = loadBaseline(root);
  if (baseline === null) {
    console.error(
      `GATE FAIL: baseline missing at ${BASELINE_REL}; fix: run node tools/guards/cpd-diff.mjs --write-baseline`
    );
    return 1;
  }
  const current = runJscpd(root);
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
    const fresh = { clones: runJscpd(root) };
    writeBaselineFile(root, fresh);
    console.log(
      `Baseline written: ${BASELINE_REL} (${fresh.clones.length} clone pairs)`
    );
    return 0;
  }

  const currentKeys = new Set(runJscpd(root).map((clone) => cloneKey(clone)));
  const kept = [];
  let removed = 0;
  for (const clone of existing.clones) {
    if (currentKeys.has(cloneKey(clone))) {
      kept.push(clone);
    } else {
      removed += 1;
      console.log(
        `GATE SHRINK CPD ${locText(clone.first)} <-> ${locText(clone.second)}: removed`
      );
    }
  }
  writeBaselineFile(root, { clones: sortClones(kept) });
  console.log(`Baseline shrunk: ${BASELINE_REL} (${removed} removed)`);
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
