import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { classify, evidence, resolvePlan, scopedSpecs } from './ci-tier.mjs';
import { resolveBaseSha } from './ci-base.mjs';
import { validateWorkflow } from './ci-config.mjs';

const sha = 'b'.repeat(40);
const base = 'a'.repeat(40);
const tag = 'c'.repeat(40);
const pr = { event: 'pull_request', ref: 'refs/pull/3/merge', sha };
const master = { event: 'push', ref: 'refs/heads/master', sha };
const int = { event: 'push', ref: 'refs/heads/int/test', sha };

test('CD1 only allowlisted files use a scoped tier', () => {
  const ui = ['ui/src/features/duplicates/DuplicatesView.tsx', 'ui/tests/e2e/example.spec.ts'];
  assert.equal(classify(pr, ui), 'ui');
  assert.equal(classify(master, ui), 'master-ui');
  assert.equal(classify(int, ui), 'ui');
  assert.equal(classify(master, ['README.md']), 'docs');
  for (const path of ['ui/src/components/Button.tsx', 'ui/src/features/files/shared.ts',
    'ui/tests/e2e/common.ts', 'ui/tests/unit/guards/x.test.ts', 'ui/package.json',
    'crates/core/src/lib.rs', '.github/workflows/ci.yml', 'unknown']) {
    assert.equal(classify(pr, [...ui, path]), 'full', path);
  }
  for (const event of ['schedule', 'workflow_dispatch', 'workflow_call']) {
    assert.equal(classify({ ...master, event }, ui), 'full');
  }
  assert.equal(classify(pr, []), 'full');
  const specs = scopedSpecs(ui);
  for (const name of ['auth2b-login','m2-browse','j5-search','m8b-player','col1-collections',
    'cons-r16-control-size-matrix','dup-duplicates','example']) assert.ok(specs.includes(name));
});

test('CD1 duplicate detection is exclusive to matching integration pushes', () => {
  const git = (...args) => args[0] === 'diff' ? 'README.md\0' : sha;
  assert.equal(resolvePlan(int, base, git).tier, 'duplicate');
  assert.equal(resolvePlan(pr, base, git).tier, 'docs');
  assert.equal(resolvePlan(master, base, git).tier, 'docs');
  assert.equal(resolvePlan(int, base, (...args) => args[0] === 'diff' ? 'README.md\0' : base).tier, 'docs');
});

test('CD2 version bump and schedule use previous tag, manual keeps explicit base', () => {
  const git = (...args) => {
    if (args[0] === 'diff') return 'Cargo.toml\0';
    if (args[0] === 'describe') {
      assert.deepEqual(args, ['describe','--tags','--abbrev=0','--match','v[0-9]*','HEAD^']);
      return 'v1.2.3';
    }
    return tag;
  };
  assert.deepEqual(resolvePlan(master, base, git), { tier: 'full', base: tag });
  const followup = (...args) => args[0] === 'diff' && args.includes(base)
    ? 'ui/tests/e2e/example.spec.ts\0' : git(...args);
  assert.deepEqual(resolvePlan(master, base, followup), { tier: 'full', base: tag });
  assert.equal(resolvePlan({ ...master, event:'workflow_dispatch' }, base, git).base, base);
  assert.equal(resolveBaseSha({ eventName:'schedule', runGit: () => ({status:0,stdout:tag}) }),tag);
});

test('CD2 evidence binds the scanned installer to head, tier and base', () => {
  const installer = 'MyPikPak_0.12.0-beta.2_x64-setup.exe';
  const value = evidence({ sha, base, tier:'full', installer }, Buffer.from('abc'));
  assert.deepEqual(value, { sha, base, tier:'full', installer,
    sha256:'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad' });
  for (const invalid of [{ sha:'bad' }, { base:'' }, { installer:'../setup.exe' }, { tier:'duplicate' }]) {
    assert.throws(() => evidence({ ...value, ...invalid }, Buffer.from('abc')));
  }
  assert.throws(() => evidence(value, Buffer.alloc(0)));
});

test('CD1/CD2 workflow rejects broken tier, result and evidence routing', () => {
  const yaml = readFileSync(new URL('../../.github/workflows/ci.yml', import.meta.url),'utf8');
  assert.deepEqual(validateWorkflow(yaml), []);
  for (const token of ['cron:', 'ci-tier.mjs plan', 'ci-tier.mjs specs', 'ci-tier.mjs evidence',
    'ci-evidence.json', 'if-no-files-found: error', 'needs.fast.outputs.tier', '$expected',
    'if: needs.fast.outputs.tier ==', 'if: needs.fast.outputs.tier !=']) {
    assert.ok(validateWorkflow(yaml.replaceAll(token, 'broken')).length, token);
  }
});
