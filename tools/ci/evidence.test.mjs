import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { verifyRun, verifyEvidence } from './evidence.mjs';

const sha = 'a'.repeat(40);
const repo = 'example/repo';
const run = {
  id: 123, workflow_id: 777, path: '.github/workflows/ci.yml', event: 'push',
  repository: { full_name: repo }, head_repository: { full_name: repo },
  head_branch: 'master', head_sha: sha, run_attempt: 2, status: 'completed', conclusion: 'success',
};
const jobs = ['Fast gates', 'UI full', 'Rust full', 'Windows app build', 'ci-required']
  .map(name => ({ name, run_attempt: 2, status: 'completed', conclusion: 'success' }));
const check = (overrides, list = jobs) => verifyRun({ ...run, ...overrides }, list,
  { repo, sha, workflowId: 777, id: '123' });

test('CD3 accepts only a successful matching master push and all its current jobs', () => {
  assert.equal(check({}), 2);
  for (const bad of [
    { event: 'pull_request' }, { head_branch: 'int/x' }, { workflow_id: 778 },
    { id: 124 }, { path: '.github/workflows/release.yml' }, { status: 'queued' },
    { conclusion: 'failure' }, { head_sha: 'b'.repeat(40) }, { run_attempt: 3 },
    { repository: { full_name: 'other/repo' } }, { head_repository: null },
  ]) assert.throws(() => check(bad));
  for (const bad of ['skipped', 'cancelled', 'failure']) {
    assert.throws(() => check({}, [{ ...jobs[0], conclusion: bad }, ...jobs.slice(1)]));
  }
  assert.throws(() => check({}, jobs.slice(1)));
  assert.throws(() => check({}, [...jobs, jobs[0]]));
});

test('CD3 rejects stale, renamed, extra and tampered installer evidence', () => {
  const expected = { sha, base: 'b'.repeat(40), installer: 'app.exe', sha256: 'c'.repeat(64) };
  const files = ['ci-evidence.json', 'app.exe'];
  const valid = { ...expected, tier: 'full' };
  verifyEvidence(valid, expected, files);
  for (const field of Object.keys(valid)) {
    assert.throws(() => verifyEvidence({ ...valid, [field]: 'bad' }, expected, files));
  }
  assert.throws(() => verifyEvidence(valid, expected, [...files, 'other.exe']));
});

test('CD3/CD4 release workflow fails closed on missing evidence or installer verification', () => {
  const yaml = readFileSync(new URL('../../.github/workflows/release.yml', import.meta.url), 'utf8').replace(/\r/g, '');
  const validate = source => {
    assert.match(source, /inputs\.ci_run_id == '' && needs\.ci\.result == 'success'/);
    assert.match(source, /inputs\.ci_run_id != '' && needs\.ci\.result == 'skipped'/);
    assert.match(source.split('  build:\n')[1].split('  publish:\n')[0], /actions: read/);
    assert.match(source, /needs: \[preflight, build\]/);
    assert.match(source, /needs\.build\.result == 'success'/);
    assert.equal(source.split('evidence.mjs verify').length, 3);
    assert.doesNotMatch(source, /continue-on-error/);
    assert.match(source, /run-id: \$\{\{ steps\.source\.outputs\.run_id \}\}/);
    assert.match(source, /windows-installer-\$\{\{ steps\.source\.outputs\.attempt \}\}/);
    const stages = ['evidence.mjs source', 'actions/download-artifact@v4', 'evidence.mjs verify',
      'check-release-fake.ps1', 'installer-smoke.ps1', 'release.mjs prepare-artifacts', 'release.mjs publish'];
    let cursor = 0;
    for (const stage of stages) {
      const next = source.indexOf(stage, cursor);
      assert.ok(next >= cursor, stage);
      cursor = next + stage.length;
    }
    assert.doesNotMatch(source, /scripts\/build-release\.ps1/);
  };
  validate(yaml);
  for (const gate of ['evidence.mjs source', 'evidence.mjs verify', 'installer-smoke.ps1', 'actions: read']) {
    assert.throws(() => validate(yaml.replaceAll(gate, 'removed')));
  }
  const smoke = readFileSync(new URL('./installer-smoke.ps1', import.meta.url), 'utf8');
  for (const rule of ['RUNNER_ENVIRONMENT', 'github-hosted', 'WaitForExit', 'libmpv-2.dll',
    'check-release-fake.ps1', 'uninstall.exe', 'Get-FileHash', '.digest', 'Upgrade']) assert.ok(smoke.includes(rule));
});
