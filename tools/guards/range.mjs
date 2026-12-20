#!/usr/bin/env node
// CI range gate: compare the current tree against a trusted base commit.
// Findings here are hard failures: waivers in branch commit messages are
// self-authorized and are never accepted by this gate.
import { existsSync, readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  UI_ALLOWLIST_DIR_RE,
  FIX_G13,
  FIX_G16,
  FIX_WAIVER,
  entryListHasIncrease,
  eslintBaselineHasIncrease,
  hasIncrease,
  isDedicatedRustTestPath,
  isGuardedBaselinePath,
  isRustSourcePath,
  isUiTestPath,
  newDependencyFindings,
  parseAllowlistItems,
  parseCargoDeps,
  remapAllowlistItem,
  scanSecretsForLines,
  stripUiAllowlistProse,
  testWeakeningFindings,
} from './foundation-gate.mjs';

const USAGE = 'node tools/guards/range.mjs --base <sha>';

function git(root, args) {
  return spawnSync('git', ['-C', root, ...args], {
    encoding: 'utf8',
    maxBuffer: 256 * 1024 * 1024,
  });
}

function findRepoRoot(startDir) {
  const res = git(startDir, ['rev-parse', '--show-toplevel']);
  if (res.status === 0 && res.stdout.trim()) return res.stdout.trim();
  return startDir;
}

function parseArgs(argv) {
  let base = null;
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--base') {
      const value = argv[i + 1];
      if (!value || value.startsWith('--')) {
        console.error(`GATE FAIL: range requires --base <sha>\nfix: ${USAGE}`);
        process.exit(2);
      }
      base = value;
      i += 1;
    } else if (arg.startsWith('--base=')) {
      const value = arg.slice('--base='.length);
      if (!value || value.startsWith('--')) {
        console.error(`GATE FAIL: range requires --base <sha>\nfix: ${USAGE}`);
        process.exit(2);
      }
      base = value;
    } else {
      console.error(`GATE FAIL: unknown argument ${arg}\nfix: ${USAGE}`);
      process.exit(2);
    }
  }
  if (!base) {
    console.error(`GATE FAIL: range requires --base <sha>\nfix: ${USAGE}`);
    process.exit(2);
  }
  return { base };
}

function validateBase(root, base) {
  if (!base || base.startsWith('-') || /\s/.test(base)) {
    throw new Error(`invalid --base ref ${JSON.stringify(base)}; pass a commit SHA/ref`);
  }
  const res = git(root, ['rev-parse', '--verify', '--quiet', `${base}^{commit}`]);
  if (res.error || res.status !== 0 || !res.stdout.trim()) {
    throw new Error(`invalid --base ref ${JSON.stringify(base)}; pass an existing commit SHA/ref`);
  }
  return res.stdout.trim();
}

function parseNameStatus(text) {
  const parts = text.split('\0');
  const entries = [];
  let i = 0;
  while (i < parts.length) {
    const rawStatus = parts[i];
    if (!rawStatus) {
      i += 1;
      continue;
    }
    const status = rawStatus[0];
    if (status === 'R' || status === 'C') {
      const oldPath = parts[i + 1];
      const newPath = parts[i + 2];
      i += 3;
      if (newPath) entries.push({ status, rawStatus, oldPath, path: newPath });
    } else {
      const p = parts[i + 1];
      i += 2;
      if (p) entries.push({ status, rawStatus, path: p });
    }
  }
  return entries;
}

function rangeEntries(root, base) {
  const res = git(root, ['diff', '--name-status', '-z', '-M', base]);
  if (res.error || res.status !== 0) {
    const detail = (res.stderr || res.error?.message || 'git diff failed').trim();
    throw new Error(`git diff against base failed: ${detail}`);
  }
  return parseNameStatus(res.stdout);
}

function baseContent(root, base, rel) {
  const res = git(root, ['show', `${base}:${rel}`]);
  if (res.error || res.status !== 0) return null;
  return res.stdout;
}

function currentContent(root, rel) {
  const full = path.join(root, rel);
  try {
    if (!existsSync(full)) return null;
    return readFileSync(full, 'utf8');
  } catch {
    return null;
  }
}

function walkJsonFiles(root) {
  const baseDir = path.join(root, 'ui', 'tests', 'unit', 'guards');
  const files = [];
  if (!existsSync(baseDir)) return files;
  const walk = (dir, relPrefix) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      const rel = `${relPrefix}/${entry.name}`;
      if (entry.isDirectory()) walk(full, rel);
      else if (entry.isFile() && entry.name.endsWith('.json')) files.push(rel);
    }
  };
  walk(baseDir, 'ui/tests/unit/guards');
  return files.sort();
}

function baseUiGuardJsonFiles(root, base) {
  const res = git(root, ['ls-tree', '-r', '--name-only', base, '--', 'ui/tests/unit/guards']);
  if (res.error || res.status !== 0) {
    const detail = (res.stderr || res.error?.message || 'git ls-tree failed').trim();
    throw new Error(`cannot list base allowlists: ${detail}`);
  }
  return res.stdout
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.startsWith('ui/tests/unit/guards/') && line.endsWith('.json'))
    .sort();
}

function isRuleAllowlistPath(rel, rule) {
  if (!rel) return false;
  const split = UI_ALLOWLIST_DIR_RE.exec(rel);
  if (split) return split[1] === rule;
  const rootPrefix = `ui/tests/unit/guards/${rule}-`;
  return rel.startsWith(rootPrefix) && rel.endsWith('.json') && !rel.slice(rootPrefix.length).includes('/');
}

function collectAllowlistItems(files, readText, renames, findings) {
  const items = [];
  for (const rel of files) {
    const text = readText(rel);
    if (text === null) continue;
    let parsed;
    try {
      parsed = parseAllowlistItems(text);
    } catch (err) {
      findings.push({
        rule: 'WAIVER',
        file: rel,
        message: `allowlist is not valid JSON: ${err.message}`,
        fix: FIX_WAIVER,
      });
      continue;
    }
    for (const item of parsed) items.push(remapAllowlistItem(item, renames));
  }
  return items;
}

function checkAllowlistGroups(root, base, entries, findings) {
  const baseFiles = baseUiGuardJsonFiles(root, base);
  const currentFiles = walkJsonFiles(root);
  const knownRules = new Set();
  for (const rel of [...baseFiles, ...currentFiles]) {
    const match = UI_ALLOWLIST_DIR_RE.exec(rel);
    if (match) knownRules.add(match[1]);
  }
  const touchedRules = new Set();
  for (const entry of entries) {
    for (const rel of [entry.path, entry.oldPath]) {
      if (!rel) continue;
      const split = UI_ALLOWLIST_DIR_RE.exec(rel);
      if (split) {
        touchedRules.add(split[1]);
        continue;
      }
      // Pre-split root allowlist `<rule>-*.json`: only a rule that already has
      // split files (base or current) has a union to compare against.
      for (const rule of knownRules) {
        if (isRuleAllowlistPath(rel, rule)) touchedRules.add(rule);
      }
    }
  }
  if (touchedRules.size === 0) return new Set();

  const renames = new Map();
  for (const entry of entries) {
    if (entry.status === 'R' && entry.oldPath && entry.path) renames.set(entry.oldPath, entry.path);
  }
  const handled = new Set();
  for (const rule of [...touchedRules].sort()) {
    const baseRuleFiles = baseFiles.filter((rel) => isRuleAllowlistPath(rel, rule));
    const currentRuleFiles = currentFiles.filter((rel) => isRuleAllowlistPath(rel, rule));
    for (const rel of [...baseRuleFiles, ...currentRuleFiles]) handled.add(rel);
    const baseItems = collectAllowlistItems(
      baseRuleFiles,
      (rel) => baseContent(root, base, rel),
      renames,
      findings
    );
    const currentItems = collectAllowlistItems(
      currentRuleFiles,
      (rel) => currentContent(root, rel),
      new Map(),
      findings
    );
    const identity = (item) => stripUiAllowlistProse(item);
    if (entryListHasIncrease(baseItems.map(identity), currentItems.map(identity))) {
      findings.push({
        rule: 'WAIVER',
        file: `ui/tests/unit/guards/allowlists/${rule}`,
        message: 'guarded allowlist growth or replacement vs trusted base',
        fix: FIX_WAIVER,
      });
    }
  }
  return handled;
}

function checkGuardedBaselines(root, base, entries, findings, allowlistHandled) {
  const seen = new Set();
  for (const entry of entries) {
    const rel = entry.path;
    const oldRel = entry.oldPath || entry.path;
    const candidates = [];
    if (isGuardedBaselinePath(rel)) candidates.push({ rel, oldRel });
    if (oldRel !== rel && isGuardedBaselinePath(oldRel)) candidates.push({ rel: oldRel, oldRel });
    for (const candidate of candidates) {
      if (allowlistHandled.has(candidate.rel) || allowlistHandled.has(candidate.oldRel)) continue;
      if (UI_ALLOWLIST_DIR_RE.test(candidate.rel) || UI_ALLOWLIST_DIR_RE.test(candidate.oldRel)) continue;
      const key = `${candidate.rel}|${entry.status}`;
      if (seen.has(key)) continue;
      seen.add(key);

      if (entry.status === 'D') {
        findings.push({
          rule: 'WAIVER',
          file: candidate.rel,
          message: 'guarded baseline/allowlist deleted or replaced vs trusted base',
          fix: FIX_WAIVER,
        });
        continue;
      }
      if (entry.status === 'R' && candidate.rel !== rel) {
        findings.push({
          rule: 'WAIVER',
          file: candidate.rel,
          message: 'guarded baseline/allowlist renamed or replaced vs trusted base',
          fix: FIX_WAIVER,
        });
        continue;
      }

      const oldText = entry.status === 'A' || !isGuardedBaselinePath(rel) ? null : baseContent(root, base, oldRel);
      const newText = currentContent(root, entry.path);
      if (newText === null) {
        findings.push({
          rule: 'WAIVER',
          file: candidate.rel,
          message: 'guarded baseline/allowlist unreadable vs trusted base',
          fix: FIX_WAIVER,
        });
        continue;
      }
      if (rel === 'tools/guards/cpd-baseline.json') {
        let oldPairs = 0;
        let newPairs;
        try {
          if (oldText) oldPairs = JSON.parse(oldText).clones?.length ?? 0;
          newPairs = JSON.parse(newText).clones?.length ?? 0;
        } catch (err) {
          findings.push({
            rule: 'WAIVER',
            file: candidate.rel,
            message: `guarded baseline is not valid JSON: ${err.message}`,
            fix: FIX_WAIVER,
          });
          continue;
        }
        if (newPairs > oldPairs) {
          findings.push({
            rule: 'WAIVER',
            file: candidate.rel,
            message: `guarded baseline growth vs trusted base (${oldPairs} → ${newPairs})`,
            fix: FIX_WAIVER,
          });
        }
        continue;
      }
      let increased;
      try {
        increased =
          rel === 'tools/guards/eslint-baseline.json'
            ? eslintBaselineHasIncrease(oldText, newText)
            : hasIncrease(oldText, newText, rel);
      } catch (err) {
        findings.push({
          rule: 'WAIVER',
          file: candidate.rel,
          message: `guarded baseline cannot be compared: ${err.message}`,
          fix: FIX_WAIVER,
        });
        continue;
      }
      if (increased) {
        findings.push({
          rule: 'WAIVER',
          file: candidate.rel,
          message: 'guarded baseline/allowlist growth or replacement vs trusted base',
          fix: FIX_WAIVER,
        });
      }
    }
  }
}

function checkTests(root, base, entries, findings) {
  for (const entry of entries) {
    const rel = entry.path;
    const oldRel = entry.oldPath || entry.path;
    if (
      !isUiTestPath(rel) &&
      !isUiTestPath(oldRel) &&
      !isRustSourcePath(rel) &&
      !isRustSourcePath(oldRel)
    ) {
      continue;
    }
    const oldIsTest = isUiTestPath(oldRel) || isDedicatedRustTestPath(oldRel);
    const newIsTest =
      entry.status !== 'D' && (isUiTestPath(rel) || isDedicatedRustTestPath(rel));
    if (oldIsTest && !newIsTest) {
      findings.push({
        rule: 'G13',
        file: oldRel,
        message: 'test file deleted; test deletion needs GATE-WAIVER',
        fix: FIX_G13,
      });
    }
    const oldContent = entry.status === 'A' ? '' : baseContent(root, base, oldRel) ?? '';
    const newContent = entry.status === 'D' ? '' : currentContent(root, rel) ?? '';
    const prepared = testWeakeningFindings([
      { path: rel, oldPath: oldRel, oldContent, newContent },
    ]);
    for (const finding of prepared) findings.push({ ...finding, waivable: false });
  }
}

function addedLinesFromDiff(diffText) {
  const out = [];
  let currentFile = null;
  let newLine = 0;
  for (const line of diffText.split(/\r?\n/)) {
    if (line.startsWith('+++ b/')) {
      currentFile = line.slice(6);
      continue;
    }
    if (line.startsWith('+++ /dev/null')) {
      currentFile = null;
      continue;
    }
    if (line.startsWith('--- ') || line.startsWith('diff --git') || line.startsWith('index ')) {
      continue;
    }
    const hunk = /^@@ .* \+(\d+)/.exec(line);
    if (hunk) {
      newLine = Number(hunk[1]);
      continue;
    }
    if (!currentFile) continue;
    if (line.startsWith('+')) {
      out.push({ file: currentFile, line: newLine, text: line.slice(1) });
      newLine += 1;
    } else if (line.startsWith(' ')) {
      newLine += 1;
    }
  }
  return out;
}

function checkSecrets(root, base, findings) {
  const res = git(root, [
    'diff',
    '--unified=0',
    '--no-color',
    '--diff-filter=ACMR',
    base,
  ]);
  if (res.error || res.status !== 0) {
    const detail = (res.stderr || res.error?.message || 'git diff failed').trim();
    throw new Error(`git diff for secret scan failed: ${detail}`);
  }
  findings.push(...scanSecretsForLines(addedLinesFromDiff(res.stdout)));
}

function checkDependencies(root, base, entries, findings) {
  for (const entry of entries) {
    const rel = entry.path;
    const baseName = rel.slice(rel.lastIndexOf('/') + 1);
    const isCargo = baseName === 'Cargo.toml';
    const isPackage = baseName === 'package.json';
    if (!isCargo && !isPackage) continue;
    if (entry.status === 'D') continue;
    const oldRel = entry.oldPath || rel;
    const oldText = entry.status === 'A' ? '' : baseContent(root, base, oldRel) ?? '';
    const newText = currentContent(root, rel);
    if (newText === null) {
      findings.push({
        rule: 'G16',
        file: rel,
        message: 'manifest unreadable vs trusted base',
        fix: FIX_G16,
      });
      continue;
    }
    const wsText = currentContent(root, 'Cargo.toml') ?? baseContent(root, base, 'Cargo.toml') ?? '';
    const wsDeps = parseCargoDeps(wsText);
    for (const finding of newDependencyFindings(rel, isCargo, oldText, newText, wsDeps)) {
      if (finding.depName === undefined) {
        findings.push(finding);
      } else {
        findings.push({
          ...finding,
          message: `${finding.message} vs trusted base (${finding.pinned ? 'exact-pinned' : 'not exact-pinned'}); no self-authorized waiver`,
        });
      }
    }
  }
}

function formatFinding(finding) {
  const head = `GATE FAIL ${finding.rule}${finding.file ? ` ${finding.file}` : ''}: ${finding.message}`;
  const lines = [head];
  if (finding.fix) lines.push(`  fix: ${finding.fix}`);
  return lines.join('\n');
}

function main() {
  const { base: rawBase } = parseArgs(process.argv.slice(2));
  const root = findRepoRoot(process.cwd());
  const base = validateBase(root, rawBase);
  const entries = rangeEntries(root, base);
  const findings = [];
  const allowlistHandled = checkAllowlistGroups(root, base, entries, findings);
  checkGuardedBaselines(root, base, entries, findings, allowlistHandled);
  checkTests(root, base, entries, findings);
  checkSecrets(root, base, findings);
  checkDependencies(root, base, entries, findings);
  for (const finding of findings) console.log(formatFinding(finding));
  if (findings.length > 0) {
    console.log(`range: ${findings.length} finding(s) vs ${base}`);
    process.exitCode = 1;
    return;
  }
  console.log('GATE OK');
}

const isDirect =
  process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isDirect) {
  try {
    main();
  } catch (err) {
    console.error(`GATE FAIL: ${err.message}`);
    process.exitCode = 1;
  }
}
