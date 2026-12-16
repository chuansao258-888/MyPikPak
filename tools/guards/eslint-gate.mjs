#!/usr/bin/env node
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const BUNDLED_UI_DIR = path.resolve(here, '..', '..', 'ui');
const BASELINE_REL = 'tools/guards/eslint-baseline.json';
const USAGE = 'node tools/guards/eslint-gate.mjs [--check] [--staged] [--write-baseline] [--shrink]';

function parseArgs(argv) {
  const flags = {
    check: false,
    writeBaseline: false,
    shrink: false,
    staged: false,
  };
  for (const arg of argv) {
    if (arg === '--check') flags.check = true;
    else if (arg === '--write-baseline') flags.writeBaseline = true;
    else if (arg === '--shrink') flags.shrink = true;
    else if (arg === '--staged') flags.staged = true;
    else {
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

function isCandidatePath(rel) {
  return (
    rel.startsWith('ui/src/features/') &&
    (rel.endsWith('.ts') || rel.endsWith('.tsx'))
  );
}

function walkFeatureFiles(root) {
  const featuresDir = path.join(root, 'ui', 'src', 'features');
  if (!existsSync(featuresDir)) return [];
  const files = [];
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (
        entry.isFile() &&
        (entry.name.endsWith('.ts') || entry.name.endsWith('.tsx'))
      ) {
        files.push(toPosix(path.relative(root, full)));
      }
    }
  };
  walk(featuresDir);
  files.sort();
  return files;
}

function loadEslintClass() {
  let eslintModule;
  try {
    const requireFromUi = createRequire(path.join(BUNDLED_UI_DIR, 'package.json'));
    eslintModule = requireFromUi('eslint');
  } catch (err) {
    throw new Error(
      `cannot load eslint from ui/node_modules (${err.message}); fix: run npm --prefix ui install so ui/node_modules contains eslint@9`
    );
  }
  if (!eslintModule || typeof eslintModule.ESLint !== 'function') {
    throw new Error(
      'loaded eslint package has no ESLint export; fix: install eslint@9 via npm --prefix ui install'
    );
  }
  return eslintModule.ESLint;
}

function resolveConfig(root) {
  const configPath = path.join(root, 'ui', 'eslint.config.js');
  if (!existsSync(configPath)) {
    throw new Error(
      'ui/eslint.config.js is missing; fix: restore ui/eslint.config.js (flat config with only no-restricted-syntax/no-restricted-imports) and re-run npm --prefix ui run lint:gate'
    );
  }
  return configPath;
}

async function makeEslint(root) {
  const ESLint = loadEslintClass();
  const uiDir = path.join(root, 'ui');
  const configPath = resolveConfig(root);
  return new ESLint({
    cwd: uiDir,
    overrideConfigFile: configPath,
  });
}

function createAccumulator() {
  return { counts: {}, lines: {} };
}

function recordMessage(acc, rel, message) {
  let ruleId = message.ruleId;
  if (!ruleId) {
    if (message.severity >= 2) ruleId = 'fatal';
    else return;
  }
  if (!acc.counts[ruleId]) acc.counts[ruleId] = {};
  acc.counts[ruleId][rel] = (acc.counts[ruleId][rel] ?? 0) + 1;
  if (!acc.lines[ruleId]) acc.lines[ruleId] = {};
  if (!acc.lines[ruleId][rel]) acc.lines[ruleId][rel] = [];
  const text = (message.message ?? '').replace(/\s+/g, ' ').trim();
  acc.lines[ruleId][rel].push(`L${message.line ?? 0}: ${text}`);
}

function recordResult(acc, root, result) {
  const rel = toPosix(path.relative(root, result.filePath));
  if (!isCandidatePath(rel)) return;
  for (const message of result.messages) {
    recordMessage(acc, rel, message);
  }
}

async function scanTree(root) {
  const eslint = await makeEslint(root);
  const files = walkFeatureFiles(root);
  const acc = createAccumulator();
  const results = await eslint.lintFiles(
    files.map((rel) => path.join(root, rel))
  );
  for (const result of results) {
    recordResult(acc, root, result);
  }
  return acc;
}

async function scanStaged(root) {
  const diff = git(['diff', '--cached', '--name-only', '--diff-filter=ACMR'], root);
  if (diff.status !== 0) {
    throw new Error(
      `git diff --cached failed (${diff.stderr.trim()}); fix: run ${USAGE} --staged inside the git worktree`
    );
  }
  const staged = diff.stdout
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean)
    .filter(isCandidatePath)
    .sort();
  const acc = createAccumulator();
  acc.stagedFiles = new Set(staged);
  if (staged.length === 0) return acc;
  const eslint = await makeEslint(root);
  for (const rel of staged) {
    const show = git(['show', `:${rel}`], root);
    if (show.status !== 0) {
      throw new Error(
        `git show :${rel} failed (${show.stderr.trim()}); fix: re-stage ${rel} and run ${USAGE} --staged`
      );
    }
    const results = await eslint.lintText(show.stdout, {
      filePath: path.join(root, rel),
      warnIgnored: false,
    });
    for (const result of results) {
      recordResult(acc, root, result);
    }
  }
  return acc;
}

function baselinePath(root) {
  return path.join(root, BASELINE_REL);
}

function loadBaseline(root) {
  const p = baselinePath(root);
  if (!existsSync(p)) return null;
  const parsed = JSON.parse(readFileSync(p, 'utf8'));
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error(
      `${BASELINE_REL} must be a JSON object; fix: regenerate it with node tools/guards/eslint-gate.mjs --write-baseline`
    );
  }
  return parsed;
}

function sortedObject(obj) {
  const out = {};
  for (const key of Object.keys(obj).sort()) out[key] = obj[key];
  return out;
}

function normalizeCounts(counts) {
  const out = {};
  for (const ruleId of Object.keys(counts).sort()) {
    const byFile = counts[ruleId];
    const files = {};
    for (const file of Object.keys(byFile).sort()) {
      if (byFile[file] > 0) files[file] = byFile[file];
    }
    if (Object.keys(files).length > 0) out[ruleId] = files;
  }
  return out;
}

function compare(current, baseline, restrictToFiles) {
  const fails = [];
  const shrinks = [];
  const ruleIds = [
    ...new Set([...Object.keys(baseline), ...Object.keys(current.counts)]),
  ].sort();

  for (const ruleId of ruleIds) {
    const baseByFile = baseline[ruleId] || {};
    const nowByFile = current.counts[ruleId] || {};
    const files = restrictToFiles
      ? [...restrictToFiles].sort()
      : [
          ...new Set([...Object.keys(baseByFile), ...Object.keys(nowByFile)]),
        ].sort();

    for (const file of files) {
      const base = baseByFile[file] ?? 0;
      const now = nowByFile[file] ?? 0;
      if (now > base) {
        fails.push({
          rule: ruleId,
          file,
          base,
          now,
          lines: current.lines[ruleId]?.[file] || [],
        });
      } else if (now < base) {
        shrinks.push({ rule: ruleId, file, base, now });
      }
    }
  }
  return { fails, shrinks };
}

function formatShrink(entry) {
  return `GATE SHRINK ${entry.rule} ${entry.file}: baseline ${entry.base} → now ${entry.now}`;
}

function formatFail(entry) {
  const head = `GATE FAIL ${entry.rule} ${entry.file}: baseline ${entry.base} → now ${entry.now}`;
  const detail = entry.lines.map((line) => `  ${line}`);
  return [head, ...detail].join('\n');
}

function writeBaselineFile(root, baseline) {
  const p = baselinePath(root);
  mkdirSync(path.dirname(p), { recursive: true });
  writeFileSync(p, `${JSON.stringify(baseline, null, 2)}\n`, 'utf8');
}

async function runCheck(root, flags) {
  const baseline = loadBaseline(root);
  if (baseline === null) {
    console.error(
      `GATE FAIL: baseline missing at ${BASELINE_REL}; fix: run node tools/guards/eslint-gate.mjs --write-baseline`
    );
    return 1;
  }

  let current;
  let restrictToFiles = null;
  if (flags.staged) {
    current = await scanStaged(root);
    restrictToFiles = current.stagedFiles;
  } else {
    current = await scanTree(root);
  }

  const { fails, shrinks } = compare(current, baseline, restrictToFiles);
  for (const shrink of shrinks) {
    console.log(formatShrink(shrink));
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

async function runWriteBaseline(root, flags) {
  const existing = loadBaseline(root);
  if (existing !== null && !flags.shrink) {
    console.error(
      `GATE REFUSE: ${BASELINE_REL} already exists; use --shrink to lower it\nfix: node tools/guards/eslint-gate.mjs --shrink`
    );
    return 1;
  }

  if (existing === null) {
    if (flags.shrink && !flags.writeBaseline) {
      console.error(
        `GATE REFUSE: ${BASELINE_REL} does not exist; run --write-baseline\nfix: node tools/guards/eslint-gate.mjs --write-baseline`
      );
      return 1;
    }
    const current = await scanTree(root);
    const fresh = normalizeCounts(current.counts);
    writeBaselineFile(root, fresh);
    const entries = Object.values(fresh).reduce(
      (sum, files) => sum + Object.keys(files).length,
      0
    );
    console.log(`Baseline written: ${BASELINE_REL} (${entries} entries)`);
    return 0;
  }

  const current = await scanTree(root);
  const shrunk = {};
  let changed = 0;
  for (const ruleId of Object.keys(existing).sort()) {
    const baseByFile = existing[ruleId] || {};
    const nowByFile = current.counts[ruleId] || {};
    const kept = {};
    for (const file of Object.keys(baseByFile).sort()) {
      const base = baseByFile[file];
      const now = nowByFile[file] ?? 0;
      if (now < base) {
        changed += 1;
        console.log(formatShrink({ rule: ruleId, file, base, now }));
        if (now > 0) kept[file] = now;
      } else {
        kept[file] = base;
      }
    }
    if (Object.keys(kept).length > 0) shrunk[ruleId] = sortedObject(kept);
  }
  writeBaselineFile(root, shrunk);
  console.log(`Baseline shrunk: ${BASELINE_REL} (${changed} lowered)`);
  return 0;
}

async function main() {
  const flags = parseArgs(process.argv.slice(2));
  const root = findRepoRoot(process.cwd());

  if (flags.writeBaseline || flags.shrink) {
    process.exitCode = await runWriteBaseline(root, flags);
    return;
  }
  process.exitCode = await runCheck(root, flags);
}

main().catch((err) => {
  const message = err && err.message ? err.message : String(err);
  const suffix = /fix:/.test(message) ? '' : `; fix: run ${USAGE}`;
  console.error(`GATE FAIL: ${message}${suffix}`);
  process.exitCode = 1;
});
