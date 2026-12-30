#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { E2E_SHARDS_FULL } from './ci-reuse.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const DEFAULT_E2E_DIR = path.resolve(HERE, '..', '..', 'ui', 'tests', 'e2e');
export const DEFAULT_DURATIONS_FILE = path.join(HERE, 'e2e-durations.json');

const REPORT_NAME_RE = /^playwright-report-(\d+)\.json$/;

function norm(file) {
  return String(file).replace(/\\/g, '/');
}

function escapeRegExp(value) {
  return String(value).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

export function listSpecFiles(e2eDir = DEFAULT_E2E_DIR) {
  const results = [];
  function walk(dir) {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (entry.isFile() && entry.name.endsWith('.spec.ts')) {
        results.push(norm(path.relative(e2eDir, full)));
      }
    }
  }
  walk(e2eDir);
  results.sort((a, b) => a.localeCompare(b));
  return results;
}

export function findDuplicateBasenames(files) {
  const seen = new Map();
  const duplicates = [];
  for (const raw of files) {
    const file = norm(raw);
    const base = path.posix.basename(file, '.spec.ts');
    if (seen.has(base)) {
      duplicates.push([base, seen.get(base), file]);
    } else {
      seen.set(base, file);
    }
  }
  return duplicates;
}

export function loadDurations(durationsFile = DEFAULT_DURATIONS_FILE) {
  const raw = fs.readFileSync(durationsFile, 'utf8');
  const data = JSON.parse(raw);
  if (!data || typeof data !== 'object' || Array.isArray(data)) {
    throw new Error(`${durationsFile} must be a JSON object`);
  }
  const normalized = {};
  for (const [key, value] of Object.entries(data)) {
    normalized[norm(key)] = value;
  }
  return normalized;
}

export function medianDuration(durations, files = null) {
  const keys = files ? files.map(norm) : Object.keys(durations);
  const values = [];
  for (const key of keys) {
    const value = durations[key];
    if (typeof value === 'number' && Number.isFinite(value) && value >= 0) {
      values.push(value);
    }
  }
  if (values.length === 0) return 1;
  values.sort((a, b) => a - b);
  const mid = Math.floor(values.length / 2);
  if (values.length % 2 === 1) return values[mid];
  return (values[mid - 1] + values[mid]) / 2;
}

export function assignShards({ files, durations, totalShards }) {
  if (!Number.isInteger(totalShards) || totalShards < 1) {
    throw new Error(`totalShards must be a positive integer, got ${totalShards}`);
  }
  const knownFiles = files.map(norm);
  const fileSet = new Set(knownFiles);
  // Filter durations to only existing files when computing fallback median.
  const existingDurations = {};
  for (const [key, value] of Object.entries(durations)) {
    const normalizedKey = norm(key);
    if (fileSet.has(normalizedKey)) existingDurations[normalizedKey] = value;
  }
  const fallback = medianDuration(existingDurations, knownFiles);

  const weighted = knownFiles.map((file) => {
    const raw = existingDurations[file];
    const seconds = typeof raw === 'number' && Number.isFinite(raw) && raw >= 0 ? raw : fallback;
    return { file, seconds };
  });

  // Longest file first, deterministic tie-breaker by path.
  weighted.sort((a, b) => {
    if (b.seconds !== a.seconds) return b.seconds - a.seconds;
    return a.file.localeCompare(b.file);
  });

  const shards = Array.from({ length: totalShards }, (_, index) => ({
    index: index + 1,
    seconds: 0,
    files: [],
  }));

  for (const item of weighted) {
    let target = shards[0];
    for (let i = 1; i < shards.length; i += 1) {
      if (shards[i].seconds < target.seconds) target = shards[i];
    }
    target.files.push(item.file);
    target.seconds += item.seconds;
  }

  for (const shard of shards) {
    shard.files.sort((a, b) => a.localeCompare(b));
    shard.seconds = Math.round(shard.seconds);
  }
  return shards;
}

export function filterForFiles(files) {
  if (!Array.isArray(files) || files.length === 0) {
    throw new Error('cannot build an E2E shard filter for an empty file list');
  }
  const duplicates = findDuplicateBasenames(files);
  if (duplicates.length > 0) {
    throw new Error(`duplicate E2E spec basenames: ${duplicates.map(([b]) => b).join(', ')}`);
  }
  const bases = files
    .map((file) => path.posix.basename(norm(file), '.spec.ts'))
    .sort((a, b) => a.localeCompare(b))
    .map(escapeRegExp);
  return `(?:^|[/\\\\])(?:${bases.join('|')})\\.spec\\.ts$`;
}

export function shardFilter({
  shardIndex,
  totalShards,
  e2eDir = DEFAULT_E2E_DIR,
  durationsFile = DEFAULT_DURATIONS_FILE,
}) {
  if (!Number.isInteger(totalShards) || totalShards < 1) {
    throw new Error(`totalShards must be a positive integer, got ${totalShards}`);
  }
  if (!Number.isInteger(shardIndex) || shardIndex < 1 || shardIndex > totalShards) {
    throw new Error(`shardIndex must be between 1 and ${totalShards}, got ${shardIndex}`);
  }
  const files = listSpecFiles(e2eDir);
  const duplicates = findDuplicateBasenames(files);
  if (duplicates.length > 0) {
    throw new Error(`duplicate E2E spec basenames: ${duplicates.map(([b, a, c]) => `${b} (${a}, ${c})`).join(', ')}`);
  }
  const durations = loadDurations(durationsFile);
  const shards = assignShards({ files, durations, totalShards });
  const target = shards[shardIndex - 1];
  return filterForFiles(target.files);
}

function collectReportFiles(dir) {
  const found = [];
  function walk(current) {
    for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
      const full = path.join(current, entry.name);
      if (entry.isDirectory()) {
        walk(full);
      } else if (entry.isFile() && REPORT_NAME_RE.test(entry.name)) {
        found.push(full);
      }
    }
  }
  walk(dir);
  return found;
}

function sumSuiteDurations(suite, msByFile, parentFile = null) {
  const currentFile = suite.file ? norm(suite.file) : parentFile;
  if (Array.isArray(suite.specs)) {
    for (const spec of suite.specs) {
      const file = spec.file ? norm(spec.file) : currentFile;
      if (!file) continue;
      let specMs = 0;
      if (Array.isArray(spec.tests)) {
        for (const t of spec.tests) {
          if (Array.isArray(t.results)) {
            for (const r of t.results) {
              if (typeof r.duration === 'number' && Number.isFinite(r.duration) && r.duration >= 0) {
                specMs += r.duration;
              }
            }
          }
        }
      }
      msByFile.set(file, (msByFile.get(file) ?? 0) + specMs);
    }
  }
  if (Array.isArray(suite.suites)) {
    for (const child of suite.suites) {
      sumSuiteDurations(child, msByFile, currentFile);
    }
  }
}

export function updateDurationsFromReports({
  reportsDir,
  expectedShards = E2E_SHARDS_FULL,
  durationsFile = DEFAULT_DURATIONS_FILE,
}) {
  if (!Number.isInteger(expectedShards) || expectedShards < 1) {
    throw new Error(`expectedShards must be a positive integer, got ${expectedShards}`);
  }
  if (!fs.existsSync(reportsDir) || !fs.statSync(reportsDir).isDirectory()) {
    throw new Error(`reports directory does not exist: ${reportsDir}`);
  }
  const files = collectReportFiles(reportsDir);
  if (files.length === 0) {
    throw new Error(`no playwright-report-<n>.json files found under ${reportsDir}`);
  }
  const byShard = new Map();
  for (const file of files) {
    const match = REPORT_NAME_RE.exec(path.basename(file));
    const shardNum = Number(match[1]);
    if (byShard.has(shardNum)) {
      throw new Error(`duplicate report for shard ${shardNum}: ${byShard.get(shardNum)} and ${file}`);
    }
    byShard.set(shardNum, file);
  }
  for (let i = 1; i <= expectedShards; i += 1) {
    if (!byShard.has(i)) {
      throw new Error(`missing report for shard ${i} (expected 1..${expectedShards})`);
    }
  }
  if (byShard.size !== expectedShards) {
    throw new Error(`unexpected extra shard report (found ${byShard.size}, expected ${expectedShards})`);
  }

  const msByFile = new Map();
  for (let i = 1; i <= expectedShards; i += 1) {
    const reportPath = byShard.get(i);
    let data;
    try {
      data = JSON.parse(fs.readFileSync(reportPath, 'utf8'));
    } catch (err) {
      throw new Error(`unreadable report for shard ${i} (${reportPath}): ${err.message}`);
    }
    if (!data || typeof data !== 'object' || !Array.isArray(data.suites)) {
      throw new Error(`invalid Playwright JSON report for shard ${i} (${reportPath}): missing suites array`);
    }
    for (const suite of data.suites) {
      sumSuiteDurations(suite, msByFile);
    }
  }

  const result = {};
  const sortedKeys = [...msByFile.keys()].sort((a, b) => a.localeCompare(b));
  for (const key of sortedKeys) {
    result[key] = Math.round(msByFile.get(key) / 1000);
  }
  fs.writeFileSync(durationsFile, `${JSON.stringify(result, null, 2)}\n`, 'utf8');
  return result;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const args = process.argv.slice(2);
  try {
    if (args[0] === '--update') {
      const dir = args[1];
      if (!dir) throw new Error('usage: node tools/ci/e2e-shards.mjs --update <dir> [expectedShards]');
      const expectedShards = args[2] ? Number(args[2]) : E2E_SHARDS_FULL;
      const updated = updateDurationsFromReports({ reportsDir: dir, expectedShards });
      console.log(`Updated ${DEFAULT_DURATIONS_FILE} with ${Object.keys(updated).length} files`);
    } else if (args[0] === '--summary') {
      const totalShards = args[1] ? Number(args[1]) : E2E_SHARDS_FULL;
      const files = listSpecFiles();
      const durations = loadDurations();
      const shards = assignShards({ files, durations, totalShards });
      for (const shard of shards) {
        console.log(`shard ${shard.index}: ${shard.seconds}s (${shard.files.length} files)`);
      }
    } else if (args.length === 2) {
      const shardIndex = Number(args[0]);
      const totalShards = Number(args[1]);
      console.log(shardFilter({ shardIndex, totalShards }));
    } else {
      throw new Error('usage: node tools/ci/e2e-shards.mjs <n> <N> | --update <dir> [N] | --summary [N]');
    }
  } catch (err) {
    console.error(err.message);
    process.exitCode = 1;
  }
}
