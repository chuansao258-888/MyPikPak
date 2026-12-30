import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const SCRIPT = path.join(path.dirname(fileURLToPath(import.meta.url)), 'e2e-last-failed.mjs');

function runScript(dir, target) {
  return spawnSync(process.execPath, [SCRIPT, dir, target], { encoding: 'utf8' });
}

test('CRU-10 e2e-last-failed copies valid failed .last-run.json and prints --last-failed', () => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'last-failed-'));
  try {
    const srcDir = path.join(tmp, 'src');
    const dstFile = path.join(tmp, 'dst', '.last-run.json');
    const payload = JSON.stringify({ status: 'failed', failedTests: ['abc123'] });
    writeFileSync(path.join(tmp, '.last-run.json'), payload, 'utf8');
    const res = runScript(tmp, dstFile);
    assert.equal(res.status, 0);
    assert.equal(res.stdout, '--last-failed');
    assert.equal(readFileSync(dstFile, 'utf8'), payload);
    assert.equal(srcDir.includes('src'), true);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('CRU-10 e2e-last-failed supports two-path artifact layout (playwright/.last-run.json)', () => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'last-failed-nested-'));
  try {
    const nestedDir = path.join(tmp, 'playwright');
    mkdirSync(nestedDir, { recursive: true });
    const dstFile = path.join(tmp, 'dst', '.last-run.json');
    const payload = JSON.stringify({ status: 'failed', failedTests: ['nested123'] });
    writeFileSync(path.join(nestedDir, '.last-run.json'), payload, 'utf8');
    writeFileSync(path.join(tmp, 'playwright-report-1.json'), '{"suites":[]}', 'utf8');
    const res = runScript(tmp, dstFile);
    assert.equal(res.status, 0);
    assert.equal(res.stdout, '--last-failed');
    assert.equal(readFileSync(dstFile, 'utf8'), payload);
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});

test('CRU-10 e2e-last-failed skips missing, invalid, passed or empty failedTests', () => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'last-failed-bad-'));
  try {
    const dstFile = path.join(tmp, 'out', '.last-run.json');
    const missing = runScript(tmp, dstFile);
    assert.equal(missing.status, 0);
    assert.equal(missing.stdout, '');
    assert.ok(missing.stderr.includes('missing'));

    for (const [label, content] of [
      ['invalid json', '{not json'],
      ['passed', JSON.stringify({ status: 'passed', failedTests: ['a'] })],
      ['empty array', JSON.stringify({ status: 'failed', failedTests: [] })],
      ['non-string', JSON.stringify({ status: 'failed', failedTests: [123] })],
      ['empty string', JSON.stringify({ status: 'failed', failedTests: [''] })],
    ]) {
      writeFileSync(path.join(tmp, '.last-run.json'), content, 'utf8');
      const res = runScript(tmp, dstFile);
      assert.equal(res.status, 0, label);
      assert.equal(res.stdout, '', label);
      assert.ok(res.stderr.trim().length > 0, label);
    }
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
});
