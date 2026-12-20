#!/usr/bin/env node
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { createRequire, registerHooks } from 'node:module';
import { createHash } from 'node:crypto';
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

const CONFIG_REL = 'ui/eslint.config.js';

async function makeEslint(root, index) {
  const url = pathToFileURL(path.join(root, CONFIG_REL)).href;
  // Load the indexed config with normal UI package resolution. Pass the result
  // directly to ESLint so an unstaged config can never replace it.
  const hook = index && registerHooks({
    resolve(specifier, context, next) {
      return specifier === url ? { url, shortCircuit: true } : next(specifier, context);
    },
    load(target, context, next) {
      return target === url
        ? { format: 'module', source: index.get(CONFIG_REL), shortCircuit: true }
        : next(target, context);
    },
  });
  let configModule;
  try {
    configModule = await import(url);
  } catch (err) {
    throw new Error(
      `cannot load ui/eslint.config.js (${err.message}); fix: restore ui/eslint.config.js (flat config with one rule tag per restricted message)`
    );
  } finally {
    hook?.deregister();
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
  return new ESLint({ cwd: uiDir, overrideConfigFile: true, overrideConfig: config });
}

function createAccumulator() {
  return { sites: {} };
}

// Match the diagnostic's syntax span independently of message text and line
// shifts. Parenthesized tags preserve the range gate's per-file count keys.
function siteKey(lines, message, tag) {
  if (!message.endLine || !message.endColumn) return tag;
  const span = lines.slice(message.line - 1, message.endLine);
  const last = span.length - 1;
  span[last] = span[last].slice(0, message.endColumn - 1);
  span[0] = span[0].slice(message.column - 1);
  const digest = createHash('sha256').update(span.join('\n').trim()).digest('hex');
  return `(${tag}) site:${digest.slice(0, 24)}`;
}

function recordMessage(acc, rel, message, lines) {
  let ruleId = message.ruleId;
  if (!ruleId) {
    if (message.severity >= 2) ruleId = 'fatal';
    else return;
  }
  if (!acc.sites[ruleId]) acc.sites[ruleId] = {};
  if (!acc.sites[ruleId][rel]) acc.sites[ruleId][rel] = [];
  const text = (message.message ?? '').replace(/\s+/g, ' ').trim();
  acc.sites[ruleId][rel].push({
    tag: eslintEntryIdentity(text),
    key: siteKey(lines, message, eslintEntryIdentity(text)),
    text,
    line: message.line ?? 0,
  });
}

function recordResult(acc, root, result) {
  const rel = toPosix(path.relative(root, result.filePath));
  if (!isCandidatePath(rel)) return;
  const lines = (result.source ?? '').split(/\r\n?|\n/);
  for (const message of result.messages) {
    recordMessage(acc, rel, message, lines);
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

// Pin every input to one index listing. A full scan covers config-only changes,
// deleted baseline entries and both sides of renames. Read blobs by object ID
// in one batch to avoid mixing snapshots or running one git per file.
function readIndex(root) {
  const listing = git(['ls-files', '--stage', '-z', '--', BASELINE_REL, CONFIG_REL, 'ui/src/features'], root);
  if (listing.status !== 0) throw new Error(listing.stderr || 'cannot list index');
  const files = [];
  for (const record of listing.stdout.split('\0').filter(Boolean)) {
    const tab = record.indexOf('\t');
    const [, oid, stage] = record.slice(0, tab).split(' ');
    const rel = record.slice(tab + 1);
    if (!isCandidatePath(rel) && rel !== CONFIG_REL && rel !== BASELINE_REL) continue;
    if (stage !== '0') throw new Error(`unmerged index path: ${rel}`);
    files.push({ rel, oid });
  }
  const batch = spawnSync('git', ['-C', root, 'cat-file', '--batch'], {
    input: files.map(({ oid }) => oid + '\n').join(''),
    maxBuffer: 64 * 1024 * 1024,
  });
  if (batch.status !== 0) throw new Error(batch.error?.message || 'cannot read indexed ESLint inputs');
  const index = new Map();
  let offset = 0;
  for (const { rel, oid } of files) {
    const end = batch.stdout.indexOf(10, offset);
    const [id, type, size] = batch.stdout.toString('ascii', offset, end).split(' ');
    if (id !== oid || type !== 'blob') throw new Error(`missing index blob: ${rel}`);
    offset = end + 1 + Number(size);
    index.set(rel, batch.stdout.toString('utf8', end + 1, offset));
    offset++;
  }
  for (const rel of [BASELINE_REL, CONFIG_REL]) {
    if (!index.has(rel)) throw new Error(`missing from index: ${rel}`);
  }
  return index;
}

async function scanStaged(root, index) {
  const eslint = await makeEslint(root, index);
  const acc = createAccumulator();
  for (const [rel, source] of index) {
    if (!isCandidatePath(rel)) continue;
    const results = await eslint.lintText(source, {
      filePath: path.join(root, rel),
      warnIgnored: false,
    });
    for (const result of results) recordResult(acc, root, result);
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

function sortedObject(obj) {
  const out = {};
  for (const key of Object.keys(obj).sort()) out[key] = obj[key];
  return out;
}

function siteIdentity(entry) {
  if (typeof entry !== 'string') return entry.key;
  return / site:[a-f0-9]{24}$/.test(entry) ? entry : eslintEntryIdentity(entry);
}

// Legacy tag-only slots can narrow to observed sites, but a site key cannot
// be spent on a different violation with the same tag.
function matchSites(baseList, nowEntries) {
  const remaining = baseList.map(siteIdentity);
  const kept = [];
  const added = [];
  for (const entry of nowEntries) {
    let i = remaining.indexOf(entry.key);
    if (i < 0) i = remaining.indexOf(entry.tag);
    if (i < 0) added.push(entry);
    else {
      remaining.splice(i, 1);
      kept.push(entry.key);
    }
  }
  return { kept: kept.sort(), added };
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

function compare(current, baseline) {
  const fails = [];
  const shrinks = [];
  const ruleIds = [
    ...new Set([...Object.keys(baseline), ...Object.keys(current.sites)]),
  ].sort();

  for (const ruleId of ruleIds) {
    const baseByFile = baseline[ruleId] || {};
    const nowByFile = current.sites[ruleId] || {};
    const files = [...new Set([...Object.keys(baseByFile), ...Object.keys(nowByFile)])].sort();

    for (const file of files) {
      const baseList = Array.isArray(baseByFile[file]) ? baseByFile[file] : [];
      const nowEntries = Array.isArray(nowByFile[file]) ? nowByFile[file] : [];
      const { kept, added } = matchSites(baseList, nowEntries);
      if (added.length > 0) {
        const lines = added.map((entry) => `L${entry.line}: ${entry.text}`);
        fails.push({
          rule: ruleId,
          file,
          base: baseList.length,
          now: nowEntries.length,
          lines,
        });
      }
      if (kept.length < baseList.length) {
        shrinks.push({
          rule: ruleId,
          file,
          base: baseList.length,
          now: kept.length,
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
  const index = flags.staged ? readIndex(root) : null;
  const baseline = index
    ? parseBaselineText(index.get(BASELINE_REL), BASELINE_REL)
    : loadBaseline(root);
  if (baseline === null) {
    console.error(
      `GATE FAIL: baseline missing at ${BASELINE_REL}; fix: run node tools/guards/eslint-gate.mjs --write-baseline`
    );
    return 1;
  }

  const current = index ? await scanStaged(root, index) : await scanTree(root);
  const { fails, shrinks } = compare(current, baseline);
  for (const shrink of shrinks) {
    console.log(formatShrink(shrink));
  }
  for (const fail of fails) {
    console.log(formatFail(fail));
  }
  if (shrinks.length > 0) {
    console.log('GATE FAIL: stale ESLint baseline; fix: node tools/guards/eslint-gate.mjs --shrink and stage the baseline');
  }
  if (fails.length > 0 || shrinks.length > 0) {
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
        list.some((entry) => siteIdentity(entry) !== entry)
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
          const mapped = list.map(siteIdentity).sort();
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
    if (eslintBaselineHasIncrease(existing, fresh) || compare(current, existing).fails.length > 0) {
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
      const { kept: keptList } = matchSites(baseList, nowEntries);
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
  if (eslintBaselineHasIncrease(existing, shrunk)) throw new Error('shrink would grow the baseline');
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
