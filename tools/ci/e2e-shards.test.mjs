import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  assignShards,
  DEFAULT_DURATIONS_FILE,
  DEFAULT_E2E_DIR,
  filterForFiles,
  findDuplicateBasenames,
  listSpecFiles,
  loadDurations,
  medianDuration,
  updateDurationsFromReports,
} from './e2e-shards.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..', '..');

function walkAll(dir) {
  const out = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) out.push(...walkAll(full));
    else out.push(full);
  }
  return out;
}

test('PR-4 playwright.config.ts sets testMatch and ui/tests/e2e has no other *.test.* or *.spec.*', () => {
  const config = fs.readFileSync(path.join(ROOT, 'ui/playwright.config.ts'), 'utf8');
  assert.match(config, /testMatch:\s*["']\*\*\/\*\.spec\.ts["']/);
  const bad = walkAll(DEFAULT_E2E_DIR)
    .map((file) => path.relative(DEFAULT_E2E_DIR, file).replace(/\\/g, '/'))
    .filter((rel) => /\.(?:test|spec)\./.test(path.posix.basename(rel)) && !rel.endsWith('.spec.ts'));
  assert.deepEqual(bad, [], `unexpected test/spec files in ui/tests/e2e: ${bad.join(', ')}`);
});

test('CSP-05 every spec lands in exactly one shard for N=1..8 and assignment is deterministic', () => {
  const files = listSpecFiles(DEFAULT_E2E_DIR);
  const durations = loadDurations(DEFAULT_DURATIONS_FILE);
  assert.ok(files.length > 0);
  assert.deepEqual(findDuplicateBasenames(files), []);

  for (let n = 1; n <= 8; n += 1) {
    const first = assignShards({ files, durations, totalShards: n });
    const second = assignShards({ files, durations, totalShards: n });
    assert.deepEqual(first, second, `deterministic for N=${n}`);
    assert.equal(first.length, n);
    const seen = [];
    for (const shard of first) {
      assert.ok(shard.files.length > 0, `shard ${shard.index} of ${n} must not be empty`);
      seen.push(...shard.files);
    }
    seen.sort((a, b) => a.localeCompare(b));
    assert.deepEqual(seen, files, `partition mismatch for N=${n}`);
  }
});

test('CSP-05 anchored filter matches only its own files with both slash styles', () => {
  const files = listSpecFiles(DEFAULT_E2E_DIR);
  const durations = loadDurations(DEFAULT_DURATIONS_FILE);
  const shards = assignShards({ files, durations, totalShards: 8 });
  for (const shard of shards) {
    const pattern = filterForFiles(shard.files);
    const re = new RegExp(pattern);
    const owned = new Set(shard.files);
    for (const file of files) {
      const win = file.replace(/\//g, '\\');
      const expected = owned.has(file);
      assert.equal(re.test(file), expected, `posix ${file} in shard ${shard.index}`);
      assert.equal(re.test(win), expected, `win ${win} in shard ${shard.index}`);
      assert.equal(re.test(`ui/tests/e2e/${file}`), expected, `prefixed posix ${file}`);
      assert.equal(re.test(`ui\\tests\\e2e\\${win}`), expected, `prefixed win ${win}`);
      assert.equal(re.test(`prefix-${path.posix.basename(file)}`), false, `must not match suffix-only ${file}`);
    }
  }
});

test('CSP-05 unknown files use median and removed files in durations are ignored', () => {
  const files = ['a.spec.ts', 'b.spec.ts', 'c.spec.ts', 'd.spec.ts'];
  const durations = { 'a.spec.ts': 10, 'b.spec.ts': 30, 'c.spec.ts': 50, 'removed.spec.ts': 9999 };
  assert.equal(medianDuration(durations, files), 30);
  const shards = assignShards({ files, durations, totalShards: 2 });
  const assigned = shards.flatMap((s) => s.files).sort();
  assert.deepEqual(assigned, files);
  const totalSeconds = shards.reduce((sum, s) => sum + s.seconds, 0);
  assert.equal(totalSeconds, 10 + 30 + 50 + 30);
});

test('CSP-05 updateDurationsFromReports writes rounded seconds and rejects missing, unreadable or doubled reports', () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'e2e-shards-'));
  try {
    const reportDir = path.join(tmp, 'reports');
    const outFile = path.join(tmp, 'durations.json');
    fs.mkdirSync(path.join(reportDir, 's1'), { recursive: true });
    fs.mkdirSync(path.join(reportDir, 's2'), { recursive: true });

    const r1 = {
      suites: [
        {
          file: 'alpha.spec.ts',
          specs: [{ tests: [{ results: [{ duration: 1400 }, { duration: 1200 }] }] }],
        },
      ],
    };
    const r2 = {
      suites: [
        {
          file: 'sub\\beta.spec.ts',
          specs: [{ tests: [{ results: [{ duration: 3600 }] }] }],
        },
      ],
    };
    fs.writeFileSync(path.join(reportDir, 's1', 'playwright-report-1.json'), JSON.stringify(r1));
    fs.writeFileSync(path.join(reportDir, 's2', 'playwright-report-2.json'), JSON.stringify(r2));

    const updated = updateDurationsFromReports({ reportsDir: reportDir, expectedShards: 2, durationsFile: outFile });
    assert.deepEqual(updated, { 'alpha.spec.ts': 3, 'sub/beta.spec.ts': 4 });
    assert.deepEqual(JSON.parse(fs.readFileSync(outFile, 'utf8')), updated);

    // Missing report
    assert.throws(
      () => updateDurationsFromReports({ reportsDir: reportDir, expectedShards: 3, durationsFile: outFile }),
      /missing report for shard 3/
    );

    // Doubled report
    fs.writeFileSync(path.join(reportDir, 's2', 'playwright-report-1.json'), JSON.stringify(r1));
    assert.throws(
      () => updateDurationsFromReports({ reportsDir: reportDir, expectedShards: 2, durationsFile: outFile }),
      /duplicate report for shard 1/
    );
    fs.rmSync(path.join(reportDir, 's2', 'playwright-report-1.json'));

    // Unreadable report
    fs.writeFileSync(path.join(reportDir, 's2', 'playwright-report-2.json'), '{bad json');
    assert.throws(
      () => updateDurationsFromReports({ reportsDir: reportDir, expectedShards: 2, durationsFile: outFile }),
      /unreadable report for shard 2/
    );
  } finally {
    fs.rmSync(tmp, { recursive: true, force: true });
  }
});

