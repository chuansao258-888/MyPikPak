import test from 'node:test';
import assert from 'node:assert/strict';
import {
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
const cpd = path.join(here, 'cpd-diff.mjs');

const DUPLICATE_TS = `export function computeTotals(items: number[]): number {
  let total = 0;
  for (const item of items) {
    if (item > 0) {
      total += item;
    } else {
      total -= item;
    }
  }
  const normalized = total * 2 + 10;
  const capped = Math.min(1000, Math.max(0, normalized));
  return capped;
}
`;

function writeFixtureFile(dir, rel, content) {
  const full = path.join(dir, rel);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content);
}

function makeFixture() {
  return mkdtempSync(path.join(tmpdir(), 'cpd-diff-'));
}

function runCpd(dir, ...args) {
  return spawnSync(process.execPath, [cpd, ...args], {
    cwd: dir,
    encoding: 'utf8',
  });
}

function runGit(dir, ...args) {
  return spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8' });
}

test('cpd_flags_new_clone', () => {
  const dir = makeFixture();
  try {
    assert.equal(runGit(dir, 'init', '-q').status, 0);
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);
    writeFixtureFile(
      dir,
      'tools/guards/cpd-baseline.json',
      `${JSON.stringify({ clones: [] }, null, 2)}\n`
    );
    assert.equal(runGit(dir, 'add', 'ui/src/features/a.ts', 'ui/src/features/b.ts').status, 0);

    const res = runCpd(dir, '--check', '--staged');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL CPD /);
    assert.match(res.stdout, /ui\/src\/features\/[ab]\.ts:\d+-\d+/);
    assert.match(res.stdout, /ui\/src\/features\/a\.ts:\d+-\d+/);
    assert.match(res.stdout, /ui\/src\/features\/b\.ts:\d+-\d+/);
    assert.match(res.stdout, /fix: /);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_ignores_baseline_clone', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);

    const write = runCpd(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const baseline = JSON.parse(
      readFileSync(path.join(dir, 'tools/guards/cpd-baseline.json'), 'utf8')
    );
    assert.ok(baseline.clones.length >= 1);

    const check = runCpd(dir, '--check');
    assert.equal(check.status, 0, check.stdout + check.stderr);
    assert.match(check.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_skips_tests_dir', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/tests/dup-a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/tests/dup-b.ts', DUPLICATE_TS);
    writeFixtureFile(
      dir,
      'tools/guards/cpd-baseline.json',
      `${JSON.stringify({ clones: [] }, null, 2)}\n`
    );

    const res = runCpd(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
