#!/usr/bin/env node
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const RULES = [
  {
    id: 'BE-R1',
    patterns: [
      String.raw`\bstatus(\(\))?\s*(==|!=|>=|<=|>|<)\s*\d{3}\b`,
      String.raw`StatusCode::[A-Z_]+`,
      String.raw`\(400\.\.500\)|400\.\.=499`,
    ],
  },
  {
    id: 'BE-R2',
    patterns: [
      String.raw`tokio::time::sleep\(`,
      String.raw`std::thread::sleep\(`,
      String.raw`\battempts?\s*(\+=|<|>=)`,
    ],
  },
  {
    id: 'BE-R3',
    patterns: [
      String.raw`spawn_blocking\(`,
      String.raw`map_err\(\|_\|\s*IpcError`,
    ],
    scope: (rel) => rel.startsWith('crates/desktop/src/commands/'),
  },
  {
    id: 'BE-R4',
    patterns: [
      String.raw`tokio::spawn\(`,
      String.raw`async_runtime::spawn\(`,
      String.raw`std::thread::spawn\(`,
      String.raw`thread::Builder::new`,
      String.raw`tokio::time::interval\(`,
    ],
  },
  {
    id: 'BE-R5',
    patterns: [
      String.raw`"\s*(SELECT|INSERT INTO|UPDATE|DELETE FROM|CREATE TABLE)\s`,
    ],
    scope: (rel) => !rel.startsWith('crates/storage-sqlite/'),
  },
  {
    id: 'BE-R6',
    patterns: [String.raw`\b(println|eprintln|print|eprint|dbg)!\(`],
  },
  {
    id: 'BE-R7',
    patterns: [
      String.raw`SystemTime::now\(`,
      String.raw`Utc::now\(`,
      String.raw`OffsetDateTime::now_utc\(`,
      String.raw`Uuid::new_v4\(`,
    ],
  },
  {
    id: 'BE-R8',
    patterns: [
      String.raw`\.unwrap\(\)`,
      String.raw`\.expect\(`,
      String.raw`\bpanic!\(`,
      String.raw`\bunreachable!\(`,
      String.raw`\btodo!\(`,
      String.raw`\bunimplemented!\(`,
    ],
  },
  {
    id: 'BE-R9',
    patterns: [
      String.raw`reqwest::Client::new\(`,
      String.raw`Client::builder\(\)`,
      String.raw`ClientBuilder::new\(`,
    ],
  },
];

const COMPILED = RULES.map((rule) => ({
  id: rule.id,
  scope: rule.scope,
  regexes: rule.patterns.map((p) => new RegExp(p, 'g')),
}));

const BASELINE_REL = 'tools/guards/backend-baseline.json';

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
      console.error(`Unknown argument: ${arg}`);
      process.exit(2);
    }
  }
  return flags;
}

function git(args, cwd, encoding = 'utf8') {
  return spawnSync('git', ['-C', cwd, ...args], {
    encoding,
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

function isCandidatePath(rel) {
  const parts = rel.split('/');
  if (parts.length < 4) return false;
  if (parts[0] !== 'crates') return false;
  if (!rel.startsWith(`crates/${parts[1]}/src/`)) return false;
  if (!rel.endsWith('.rs')) return false;
  const dirs = parts.slice(0, -1);
  if (dirs.includes('tests') || dirs.includes('benches')) return false;
  return true;
}

function walkRsFiles(root) {
  const cratesDir = path.join(root, 'crates');
  const files = [];
  if (!existsSync(cratesDir)) return files;

  const walk = (dir, relPrefix) => {
    const entries = readdirSync(dir, { withFileTypes: true });
    for (const entry of entries) {
      const full = path.join(dir, entry.name);
      const rel = `${relPrefix}/${entry.name}`;
      if (entry.isDirectory()) {
        if (entry.name === 'tests' || entry.name === 'benches') continue;
        walk(full, rel);
      } else if (entry.isFile() && entry.name.endsWith('.rs')) {
        files.push(rel);
      }
    }
  };

  for (const entry of readdirSync(cratesDir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const srcDir = path.join(cratesDir, entry.name, 'src');
    if (!existsSync(srcDir)) continue;
    walk(srcDir, `crates/${entry.name}/src`);
  }
  files.sort();
  return files;
}

function stripCfgTestLines(content) {
  const lines = content.split(/\r?\n/);
  const idx = lines.findIndex((line) => line.includes('#[cfg(test)]'));
  return idx === -1 ? lines : lines.slice(0, idx);
}

function countInLine(regex, line) {
  regex.lastIndex = 0;
  let count = 0;
  let match = regex.exec(line);
  while (match !== null) {
    count += 1;
    if (match.index === regex.lastIndex) regex.lastIndex += 1;
    match = regex.exec(line);
  }
  return count;
}

function createAccumulator() {
  return { counts: {}, lines: {} };
}

function scanContent(rel, content, acc) {
  const lines = stripCfgTestLines(content);
  for (const rule of COMPILED) {
    if (rule.scope && !rule.scope(rel)) continue;
    let total = 0;
    const matchedLines = [];
    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i];
      let lineMatches = 0;
      for (const regex of rule.regexes) {
        lineMatches += countInLine(regex, line);
      }
      if (lineMatches > 0) {
        total += lineMatches;
        matchedLines.push(`L${i + 1}: ${line.trim()}`);
      }
    }
    if (total > 0) {
      if (!acc.counts[rule.id]) acc.counts[rule.id] = {};
      acc.counts[rule.id][rel] = total;
      if (!acc.lines[rule.id]) acc.lines[rule.id] = {};
      acc.lines[rule.id][rel] = matchedLines;
    }
  }
}

function scanTree(root) {
  const acc = createAccumulator();
  for (const rel of walkRsFiles(root)) {
    if (!isCandidatePath(rel)) continue;
    const content = readFileSync(path.join(root, rel), 'utf8');
    scanContent(rel, content, acc);
  }
  return acc;
}

function scanStaged(root) {
  const res = git(['diff', '--cached', '--name-only', '--diff-filter=ACMR'], root);
  if (res.status !== 0) {
    throw new Error(`git diff --cached failed: ${res.stderr.trim()}`);
  }
  const staged = res.stdout
    .split(/\r?\n/)
    .map((s) => s.trim())
    .filter(Boolean)
    .filter(isCandidatePath)
    .sort();
  const acc = createAccumulator();
  acc.stagedFiles = new Set(staged);
  for (const rel of staged) {
    const show = git(['show', `:${rel}`], root);
    if (show.status !== 0) {
      throw new Error(`git show :${rel} failed: ${show.stderr.trim()}`);
    }
    scanContent(rel, show.stdout, acc);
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
    throw new Error(`${BASELINE_REL} must be a JSON object`);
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
  for (const rule of RULES) {
    const byFile = counts[rule.id];
    if (!byFile) continue;
    const files = {};
    for (const file of Object.keys(byFile).sort()) {
      const value = byFile[file];
      if (value > 0) files[file] = value;
    }
    if (Object.keys(files).length > 0) out[rule.id] = files;
  }
  return out;
}

function compare(current, baseline, restrictToFiles) {
  const fails = [];
  const shrinks = [];
  const ruleIds = RULES.map((r) => r.id);
  if (!restrictToFiles) {
    for (const ruleId of Object.keys(baseline)) {
      if (!ruleIds.includes(ruleId)) ruleIds.push(ruleId);
    }
  }

  for (const ruleId of ruleIds) {
    const baseByFile = baseline[ruleId] || {};
    const nowByFile = current.counts[ruleId] || {};
    const files = restrictToFiles
      ? [...restrictToFiles].sort()
      : [...new Set([...Object.keys(baseByFile), ...Object.keys(nowByFile)])].sort();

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

function runCheck(root, flags) {
  const baseline = loadBaseline(root);
  if (baseline === null) {
    console.error(`GATE FAIL: baseline missing at ${BASELINE_REL}; run --write-baseline`);
    return 1;
  }

  let current;
  let restrictToFiles = null;
  if (flags.staged) {
    current = scanStaged(root);
    restrictToFiles = current.stagedFiles;
  } else {
    current = scanTree(root);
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

function runWriteBaseline(root, flags) {
  const existing = loadBaseline(root);
  if (existing !== null && !flags.shrink) {
    console.error(
      `GATE REFUSE: ${BASELINE_REL} already exists; use --shrink to lower it`
    );
    return 1;
  }

  if (existing === null) {
    if (flags.shrink && !flags.writeBaseline) {
      console.error(`GATE REFUSE: ${BASELINE_REL} does not exist; run --write-baseline`);
      return 1;
    }
    const current = scanTree(root);
    const fresh = normalizeCounts(current.counts);
    writeBaselineFile(root, fresh);
    const entries = Object.values(fresh).reduce(
      (sum, files) => sum + Object.keys(files).length,
      0
    );
    console.log(`Baseline written: ${BASELINE_REL} (${entries} entries)`);
    return 0;
  }

  const current = scanTree(root);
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
        console.log(
          formatShrink({ rule: ruleId, file, base, now })
        );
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
  console.error(`GATE FAIL: ${err.message}`);
  process.exitCode = 1;
}
