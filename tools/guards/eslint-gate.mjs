#!/usr/bin/env node
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { createRequire } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';
import {
  eslintBaselineHasIncrease,
  eslintEntryIdentity,
  validateEslintRestrictedMessages,
} from './foundation-gate.mjs';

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
  const configPath = resolveConfig(root);
  let configModule;
  try {
    configModule = await import(`${pathToFileURL(configPath).href}?t=${Date.now()}`);
  } catch (err) {
    throw new Error(
      `cannot load ui/eslint.config.js (${err.message}); fix: restore ui/eslint.config.js (flat config with one rule tag per restricted message)`
    );
  }
  const config = configModule.default ?? configModule;
  const errors = validateEslintRestrictedMessages(config);
  if (errors.length > 0) {
    throw new Error(
      `ui/eslint.config.js restricted messages must carry exactly one rule tag: ${errors.join('; ')}; fix: add exactly one stable tag such as (G7) or (UI-R30) to each restricted message`
    );
  }
  const ESLint = loadEslintClass();
  const uiDir = path.join(root, 'ui');
  return new ESLint({
    cwd: uiDir,
    overrideConfigFile: configPath,
  });
}

function createAccumulator() {
  return { sites: {} };
}

function normalizeMessageText(message) {
  return (message.message ?? '').replace(/\s+/g, ' ').trim();
}

function recordMessage(acc, rel, message) {
  let ruleId = message.ruleId;
  if (!ruleId) {
    if (message.severity >= 2) ruleId = 'fatal';
    else return;
  }
  if (!acc.sites[ruleId]) acc.sites[ruleId] = {};
  if (!acc.sites[ruleId][rel]) acc.sites[ruleId][rel] = [];
  const text = normalizeMessageText(message);
  acc.sites[ruleId][rel].push({
    tag: eslintEntryIdentity(text),
    text,
    line: message.line ?? 0,
  });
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

function parseBaselineText(text, label) {
  let parsed;
  try {
    parsed = JSON.parse(text);
  } catch (err) {
    throw new Error(
      `${label} is not valid JSON (${err.message}); fix: regenerate it with node tools/guards/eslint-gate.mjs --write-baseline`
    );
  }
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
    throw new Error(
      `${label} must be a JSON object mapping rule ids to per-file site identity lists; fix: regenerate it with node tools/guards/eslint-gate.mjs --write-baseline`
    );
  }
  for (const [ruleId, byFile] of Object.entries(parsed)) {
    if (!byFile || typeof byFile !== 'object' || Array.isArray(byFile)) {
      throw new Error(
        `${label} entry ${ruleId} must map files to site identity lists; fix: regenerate it with node tools/guards/eslint-gate.mjs --write-baseline`
      );
    }
    for (const [file, sites] of Object.entries(byFile)) {
      if (!Array.isArray(sites) || sites.some((site) => typeof site !== 'string')) {
        throw new Error(
          `${label} ${ruleId} ${file} must be an array of site identity strings (counts are not accepted); fix: regenerate it with node tools/guards/eslint-gate.mjs --write-baseline`
        );
      }
    }
  }
  return parsed;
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

function sortedObject(obj) {
  const out = {};
  for (const key of Object.keys(obj).sort()) out[key] = obj[key];
  return out;
}

function siteIdentity(entry) {
  return eslintEntryIdentity(entry);
}

function countSites(entries) {
  const counts = new Map();
  for (const entry of entries) {
    const identity = siteIdentity(entry);
    counts.set(identity, (counts.get(identity) ?? 0) + 1);
  }
  return counts;
}

function normalizeSites(sites) {
  const out = {};
  for (const ruleId of Object.keys(sites).sort()) {
    const byFile = sites[ruleId];
    const files = {};
    for (const file of Object.keys(byFile).sort()) {
      const list = byFile[file]
        .map((entry) => siteIdentity(entry))
        .sort();
      if (list.length > 0) files[file] = list;
    }
    if (Object.keys(files).length > 0) out[ruleId] = files;
  }
  return out;
}

function compare(current, baseline, restrictToFiles) {
  const fails = [];
  const shrinks = [];
  const ruleIds = [
    ...new Set([...Object.keys(baseline), ...Object.keys(current.sites)]),
  ].sort();

  for (const ruleId of ruleIds) {
    const baseByFile = baseline[ruleId] || {};
    const nowByFile = current.sites[ruleId] || {};
    const files = restrictToFiles
      ? [...restrictToFiles].sort()
      : [
          ...new Set([...Object.keys(baseByFile), ...Object.keys(nowByFile)]),
        ].sort();

    for (const file of files) {
      const baseList = Array.isArray(baseByFile[file]) ? baseByFile[file] : [];
      const nowEntries = Array.isArray(nowByFile[file]) ? nowByFile[file] : [];
      const baseCounts = countSites(baseList);
      const nowCounts = countSites(nowEntries);
      const added = [];
      for (const [identity, nowCount] of nowCounts) {
        const extra = nowCount - (baseCounts.get(identity) ?? 0);
        for (let i = 0; i < extra; i += 1) added.push(identity);
      }
      const removed = [];
      for (const [identity, baseCount] of baseCounts) {
        const gone = baseCount - (nowCounts.get(identity) ?? 0);
        for (let i = 0; i < gone; i += 1) removed.push(identity);
      }
      if (added.length > 0) {
        const addedSet = new Set(added);
        const lines = nowEntries
          .filter((entry) => addedSet.has(siteIdentity(entry)))
          .map((entry) => `L${entry.line}: ${entry.text ?? siteIdentity(entry)}`);
        fails.push({
          rule: ruleId,
          file,
          base: baseList.length,
          now: nowEntries.length,
          lines,
        });
      } else if (removed.length > 0) {
        shrinks.push({
          rule: ruleId,
          file,
          base: baseList.length,
          now: nowEntries.length,
        });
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
  const baseline = flags.staged
    ? loadBaselineFromIndex(root)
    : loadBaseline(root);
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
  const current = await scanTree(root);
  const fresh = normalizeSites(current.sites);

  if (existing === null) {
    if (flags.shrink && !flags.writeBaseline) {
      console.error(
        `GATE REFUSE: ${BASELINE_REL} does not exist; run --write-baseline\nfix: node tools/guards/eslint-gate.mjs --write-baseline`
      );
      return 1;
    }
    writeBaselineFile(root, fresh);
    const entries = Object.values(fresh).reduce(
      (sum, files) => sum + Object.keys(files).length,
      0
    );
    console.log(`Baseline written: ${BASELINE_REL} (${entries} entries)`);
    return 0;
  }

  if (flags.writeBaseline && !flags.shrink) {
    const hasLegacy = Object.values(existing).some((byFile) =>
      Object.values(byFile).some((list) =>
        list.some((entry) => eslintEntryIdentity(entry) !== entry)
      )
    );
    if (hasLegacy) {
      // Tag-form migration: old full-message entries map to the tag they carry,
      // preserving the multiset count per (file, ruleId, tag) exactly.
      const migrated = {};
      let normalizedFiles = 0;
      for (const ruleId of Object.keys(existing).sort()) {
        const byFile = existing[ruleId] || {};
        const files = {};
        for (const file of Object.keys(byFile).sort()) {
          const list = byFile[file];
          const mapped = list.map((entry) => eslintEntryIdentity(entry)).sort();
          if (mapped.some((value, index) => value !== list[index])) normalizedFiles += 1;
          files[file] = mapped;
        }
        if (Object.keys(files).length > 0) migrated[ruleId] = sortedObject(files);
      }
      if (
        eslintBaselineHasIncrease(existing, migrated) ||
        eslintBaselineHasIncrease(migrated, existing)
      ) {
        throw new Error(
          `${BASELINE_REL} tag migration changed (file, ruleId, tag) counts; fix: inspect the old message tags before rewriting`
        );
      }
      writeBaselineFile(root, migrated);
      const entries = Object.values(migrated).reduce(
        (sum, files) => sum + Object.keys(files).length,
        0
      );
      console.log(
        `Baseline written: ${BASELINE_REL} (${entries} entries; tag-form migration, ${normalizedFiles} file(s) normalized)`
      );
      return 0;
    }
    // Tag-form rewrite: the baseline may never grow.
    if (eslintBaselineHasIncrease(existing, fresh)) {
      console.error(
        `GATE REFUSE: ${BASELINE_REL} would increase; only lowering is allowed\nfix: node tools/guards/eslint-gate.mjs --shrink`
      );
      return 1;
    }
    writeBaselineFile(root, fresh);
    const entries = Object.values(fresh).reduce(
      (sum, files) => sum + Object.keys(files).length,
      0
    );
    console.log(`Baseline written: ${BASELINE_REL} (${entries} entries)`);
    return 0;
  }

  const shrunk = {};
  let changed = 0;
  for (const ruleId of Object.keys(existing).sort()) {
    const baseByFile = existing[ruleId] || {};
    const kept = {};
    for (const file of Object.keys(baseByFile).sort()) {
      const baseList = baseByFile[file];
      const nowEntries = current.sites[ruleId]?.[file] ?? [];
      const baseCounts = countSites(baseList);
      const nowCounts = countSites(nowEntries);
      const keptList = [];
      for (const identity of [...baseCounts.keys()].sort()) {
        const baseCount = baseCounts.get(identity);
        const keepCount = Math.min(baseCount, nowCounts.get(identity) ?? 0);
        for (let i = 0; i < keepCount; i += 1) keptList.push(identity);
      }
      if (keptList.length < baseList.length) {
        changed += 1;
        console.log(
          formatShrink({
            rule: ruleId,
            file,
            base: baseList.length,
            now: keptList.length,
          })
        );
      }
      if (keptList.length > 0) kept[file] = keptList;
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
