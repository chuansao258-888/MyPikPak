import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
  classify,
  e2eShardsFor,
  e2eShardsList,
  E2E_SHARDS_FULL,
  formatStepSummary,
  resolvePlan,
  scopedSpecs,
} from './ci-tier.mjs';
import { resolveBaseSha } from './ci-base.mjs';
import { validateWorkflow } from './ci-config.mjs';
import { isReleaseMetaFile } from './release-policy.mjs';
import {
  setCargoLockVersion,
  setCargoTomlVersion,
  setJsonTopVersion,
  setPackageLockVersion,
} from '../../scripts/bump-version.mjs';

const sha = 'b'.repeat(40);
const base = 'a'.repeat(40);
const tag = 'c'.repeat(40);
const nextVersion = '0.13.0-beta.1';
const pr = { event: 'pull_request', ref: 'refs/pull/3/merge', sha };
const master = { event: 'push', ref: 'refs/heads/master', sha };
const int = { event: 'push', ref: 'refs/heads/int/test', sha };

const real = {
  'Cargo.toml': readFileSync(new URL('../../Cargo.toml', import.meta.url), 'utf8'),
  'Cargo.lock': readFileSync(new URL('../../Cargo.lock', import.meta.url), 'utf8'),
  'crates/desktop/tauri.conf.json': readFileSync(
    new URL('../../crates/desktop/tauri.conf.json', import.meta.url),
    'utf8'
  ),
  'ui/package.json': readFileSync(new URL('../../ui/package.json', import.meta.url), 'utf8'),
  'ui/package-lock.json': readFileSync(new URL('../../ui/package-lock.json', import.meta.url), 'utf8'),
};

function bumpedSources(version = nextVersion) {
  return {
    'Cargo.toml': setCargoTomlVersion(real['Cargo.toml'], version),
    'Cargo.lock': setCargoLockVersion(real['Cargo.lock'], version),
    'crates/desktop/tauri.conf.json': setJsonTopVersion(
      real['crates/desktop/tauri.conf.json'],
      version,
      'crates/desktop/tauri.conf.json'
    ),
    'ui/package.json': setJsonTopVersion(real['ui/package.json'], version, 'ui/package.json'),
    'ui/package-lock.json': setPackageLockVersion(real['ui/package-lock.json'], version),
  };
}

function changeMap(files) {
  const map = {};
  for (const [file, value] of Object.entries(files)) {
    if (typeof value === 'string') {
      map[file] = { base: real[file] ?? 'base\n', head: value };
    } else {
      map[file] = value;
    }
  }
  return map;
}

function versionChangeMap(extra = {}) {
  const bumped = bumpedSources();
  const map = {};
  for (const [file, head] of Object.entries(bumped)) map[file] = { base: real[file], head };
  return { ...map, ...extra };
}

function gitRun(changed, { originMaster = sha } = {}) {
  return (...args) => {
    if (args[0] === 'diff') return Object.keys(changed).join('\0') + '\0';
    if (args[0] === 'show') {
      const spec = args[1];
      const colon = spec.indexOf(':');
      const revision = spec.slice(0, colon);
      const file = spec.slice(colon + 1);
      if (!changed[file]) throw new Error('missing show fixture ' + spec);
      return changed[file][revision === 'HEAD' ? 'head' : 'base'];
    }
    if (args[0] === 'rev-parse' && args[1] === 'origin/master') return originMaster;
    throw new Error('unexpected git call ' + args.join(' '));
  };
}

test('CD1 only allowlisted files use a scoped tier', () => {
  const ui = ['ui/src/features/duplicates/DuplicatesView.tsx', 'ui/tests/e2e/example.spec.ts'];
  assert.equal(classify(pr, ui), 'ui');
  assert.equal(classify(master, ui), 'ui');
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
  const dup = resolvePlan(int, base, git);
  assert.equal(dup.tier, 'duplicate');
  assert.equal(dup.base, base);
  assert.equal(dup.package, false);
  assert.equal(dup.e2eShards, 1);
  assert.equal(dup.lanes.unit.run, false);
  assert.equal(dup.lanes.visual.run, false);
  assert.equal(dup.lanes.e2e.run, false);
  assert.equal(dup.lanes.rust.run, false);
  assert.equal(dup.lanes.app.run, false);
  assert.equal(resolvePlan(pr, base, git).tier, 'docs');
  assert.equal(resolvePlan(master, base, git, { runs: [] }).tier, 'full');
  assert.equal(resolvePlan(int, base, (...args) => args[0] === 'diff' ? 'README.md\0' : base, { runs: [] }).tier, 'full');
});

test('CD2 version bump and schedule use previous tag, manual keeps explicit base', () => {
  const changed = { 'Cargo.toml': { base: real['Cargo.toml'], head: bumpedSources()['Cargo.toml'] } };
  const plan = resolvePlan(pr, base, gitRun(changed));
  assert.equal(plan.tier, 'docs');
  assert.equal(plan.base, base);
  assert.equal(plan.package, false);
  assert.equal(resolvePlan({ ...master, event: 'workflow_dispatch' }, base, gitRun(changed)).base, base);
  assert.equal(resolveBaseSha({ eventName: 'schedule', runGit: () => ({ status: 0, stdout: tag }) }), tag);
});

test('CIR release-meta: version-only hunks are docs', () => {
  const bumped = bumpedSources();
  assert.equal(isReleaseMetaFile('Cargo.lock', real['Cargo.lock'], bumped['Cargo.lock']), true);
  assert.equal(
    isReleaseMetaFile('ui/package-lock.json', real['ui/package-lock.json'], bumped['ui/package-lock.json']),
    true
  );
  const dependencyBump = real['Cargo.lock'].replace('version = "0.11.4"', 'version = "0.11.5"');
  assert.notEqual(dependencyBump, real['Cargo.lock']);
  assert.equal(isReleaseMetaFile('Cargo.lock', real['Cargo.lock'], dependencyBump), false);
  const lockDependency = real['ui/package-lock.json'].replace(
    /("node_modules\/[^"]+":\s*\{[^}]*?"version":\s*")[^"]+(")/,
    '$1__CHANGED__$2'
  );
  assert.notEqual(lockDependency, real['ui/package-lock.json']);
  assert.equal(
    isReleaseMetaFile('ui/package-lock.json', real['ui/package-lock.json'], lockDependency),
    false
  );
  const changed = versionChangeMap({
    'CHANGELOG.md': { base: '# Changelog\n', head: '# Changelog\n\n## [Unreleased]\n' },
    'CHANGELOG.zh-CN.md': { base: '# 更新日志\n', head: '# 更新日志\n\n## [未发布]\n' },
  });
  const plan = resolvePlan(pr, base, gitRun(changed));
  assert.equal(plan.tier, 'docs');
  assert.equal(plan.package, false);
  // Push with no prior evidence runs full so a red lane is never hidden by docs.
  assert.equal(resolvePlan(master, base, gitRun(changed), { runs: [] }).tier, 'full');
});

test('CIR release-meta: version + code is full', () => {
  const changed = versionChangeMap({
    'crates/core/src/lib.rs': { base: 'pub fn value() -> u32 { 1 }\n', head: 'pub fn value() -> u32 { 2 }\n' },
  });
  const plan = resolvePlan(pr, base, gitRun(changed));
  assert.equal(plan.tier, 'full');
  assert.equal(plan.package, false);
});

test('CIR-03 package only on non-version packaging change', () => {
  for (const [file, change] of Object.entries({
    'scripts/build-release.ps1': { base: 'old\n', head: 'new\n' },
    'scripts/vendor-libmpv.ps1': { base: 'old\n', head: 'new\n' },
    'tools/check-release-fake.ps1': { base: 'old\n', head: 'new\n' },
    'crates/desktop/build.rs': { base: 'old\n', head: 'new\n' },
    'crates/desktop/Cargo.toml': { base: 'old\n', head: 'new\n' },
    'crates/desktop/tauri.release.conf.json': { base: 'old\n', head: 'new\n' },
    'crates/desktop/installer/hooks.nsh': { base: 'old\n', head: 'new\n' },
    '.github/actions/setup/action.yml': { base: 'old\n', head: 'new\n' },
  })) {
    const plan = resolvePlan(pr, base, gitRun({ [file]: change }));
    assert.equal(plan.tier, 'full', file);
    assert.equal(plan.package, true, file);
  }
  const cargoNonVersion = real['Cargo.toml'].replace('=1.0.229', '=1.0.230');
  assert.notEqual(cargoNonVersion, real['Cargo.toml']);
  const plan = resolvePlan(pr, base, gitRun({
    'Cargo.toml': { base: real['Cargo.toml'], head: setCargoTomlVersion(cargoNonVersion, nextVersion) },
  }));
  assert.equal(plan.tier, 'full');
  assert.equal(plan.package, true);
});

test('CIR-03 version bump does not package', () => {
  const versionOnly = resolvePlan(pr, base, gitRun(versionChangeMap()));
  assert.equal(versionOnly.tier, 'docs');
  assert.equal(versionOnly.package, false);
  const withCode = resolvePlan(pr, base, gitRun(versionChangeMap({
    'crates/core/src/lib.rs': { base: 'a\n', head: 'b\n' },
  })));
  assert.equal(withCode.tier, 'full');
  assert.equal(withCode.package, false);
});

test('PR-4 schedule, workflow_dispatch, workflow_call, duplicate and docs never package', () => {
  const packaging = {
    'scripts/build-release.ps1': { base: 'old\n', head: 'new\n' },
  };
  for (const event of ['schedule', 'workflow_dispatch', 'workflow_call']) {
    const plan = resolvePlan({ ...master, event }, base, gitRun(packaging));
    assert.equal(plan.tier, 'full', event);
    assert.equal(plan.package, false, event);
  }
  const duplicate = resolvePlan(int, base, gitRun(packaging, { originMaster: sha }));
  assert.equal(duplicate.tier, 'duplicate');
  assert.equal(duplicate.package, false);
  const docs = resolvePlan(pr, base, gitRun({ 'README.md': { base: 'a\n', head: 'b\n' } }));
  assert.equal(docs.tier, 'docs');
  assert.equal(docs.package, false);
  assert.equal(resolvePlan(int, base, gitRun(packaging, { originMaster: base }), { runs: [] }).package, true);
  assert.equal(resolvePlan(master, base, gitRun(packaging), { runs: [] }).package, true);
  assert.equal(resolvePlan(pr, base, gitRun(packaging)).package, true);
});

test('PR-4 version+code push does not package unless a packaging file changes beyond version', () => {
  const changed = versionChangeMap({
    'crates/core/src/lib.rs': { base: 'pub fn value() -> u32 { 1 }\n', head: 'pub fn value() -> u32 { 2 }\n' },
  });
  const versionPlusCode = resolvePlan(pr, base, gitRun(changed));
  assert.equal(versionPlusCode.tier, 'full');
  assert.equal(versionPlusCode.package, false);

  const withScript = resolvePlan(pr, base, gitRun({
    ...changed,
    'scripts/build-release.ps1': { base: 'old\n', head: 'new\n' },
  }));
  assert.equal(withScript.tier, 'full');
  assert.equal(withScript.package, true);

  const cargoNonVersion = real['Cargo.toml'].replace('=1.0.229', '=1.0.230');
  const withCargoCode = resolvePlan(pr, base, gitRun({
    ...changed,
    'Cargo.toml': { base: real['Cargo.toml'], head: setCargoTomlVersion(cargoNonVersion, nextVersion) },
  }));
  assert.equal(withCargoCode.tier, 'full');
  assert.equal(withCargoCode.package, true);
});

test('CI-B2b release.yml or tools/ci release scripts only → ci-tools', () => {
  for (const files of [
    ['.github/workflows/release.yml'],
    ['.github/actions/package/action.yml'],
    ['tools/ci/release.mjs', 'tools/ci/README.md'],
    ['tools/ci/ci-tier.test.mjs'],
    ['scripts/bump-version.mjs'],
    ['README.md', 'tools/ci/release.mjs'],
  ]) {
    assert.equal(classify(pr, files), 'ci-tools', files.join(','));
    assert.equal(classify(master, files), 'ci-tools', files.join(','));
  }
  const plan = resolvePlan(pr, base, gitRun({
    '.github/actions/package/action.yml': { base: 'old\n', head: 'new\n' },
  }));
  assert.equal(plan.tier, 'ci-tools');
  assert.equal(plan.package, false);
});

test('CI-B2b ci.yml, setup action or plan scripts → not ci-tools', () => {
  for (const file of [
    '.github/workflows/ci.yml',
    '.github/actions/setup/action.yml',
    'tools/ci/ci-tier.mjs',
    'tools/ci/ci-base.mjs',
    'tools/ci/ci-config.mjs',
    'tools/ci/ci-reuse.mjs',
    'tools/ci/github-runs.mjs',
    'tools/ci/release-policy.mjs',
    'tools/ci/e2e-last-failed.mjs',
    'tools/ci/rust-parts.mjs',
    'tools/ci/e2e-shards.mjs',
  ]) {
    assert.equal(classify(pr, [file]), 'full', file);
  }
  assert.equal(classify(pr, ['tools/ci/e2e-durations.json']), 'ci-tools');
});

test('CI-B2b ci-tools + code → full', () => {
  assert.equal(classify(pr, ['.github/workflows/release.yml', 'crates/core/src/lib.rs']), 'full');
  assert.equal(classify(pr, ['tools/ci/release.mjs', 'ui/src/features/files/shared.ts']), 'full');
  const plan = resolvePlan(pr, base, gitRun({
    'tools/ci/release.mjs': { base: 'old\n', head: 'new\n' },
    'crates/core/src/lib.rs': { base: 'a\n', head: 'b\n' },
  }));
  assert.equal(plan.tier, 'full');
  assert.equal(plan.package, false);
});

test('CI-B2b schedule/workflow_call stay full', () => {
  for (const event of ['schedule', 'workflow_call', 'workflow_dispatch']) {
    assert.equal(classify({ ...master, event }, ['.github/workflows/release.yml']), 'full', event);
    const plan = resolvePlan({ ...master, event }, base, gitRun({
      'tools/ci/release.mjs': { base: 'old\n', head: 'new\n' },
    }));
    assert.equal(plan.tier, 'full', event);
    assert.equal(plan.package, false, event);
  }
});

test('CI-B3 full tier uses 8 shards, scoped tiers 1', () => {
  assert.equal(E2E_SHARDS_FULL, 8);
  assert.equal(e2eShardsFor('full'), 8);
  assert.deepEqual(e2eShardsList(e2eShardsFor('full')), [1, 2, 3, 4, 5, 6, 7, 8]);
  for (const tier of ['ui', 'partial', 'none', 'docs', 'duplicate', 'ci-tools']) {
    assert.equal(e2eShardsFor(tier), 1, tier);
    assert.deepEqual(e2eShardsList(e2eShardsFor(tier)), [1], tier);
  }

  const full = resolvePlan(pr, base, gitRun({
    'crates/core/src/lib.rs': { base: 'pub fn value() -> u32 { 1 }\n', head: 'pub fn value() -> u32 { 2 }\n' },
  }));
  assert.equal(full.tier, 'full');
  assert.equal(full.e2eShards, 8);

  const scoped = resolvePlan(pr, base, gitRun({
    'ui/src/features/duplicates/DuplicatesView.tsx': { base: 'a\n', head: 'b\n' },
  }));
  assert.equal(scoped.tier, 'ui');
  assert.equal(scoped.e2eShards, 1);

  const docs = resolvePlan(pr, base, gitRun({
    'README.md': { base: 'a\n', head: 'b\n' },
  }));
  assert.equal(docs.tier, 'docs');
  assert.equal(docs.e2eShards, 1);

  const ciTools = resolvePlan(pr, base, gitRun({
    'tools/ci/release.mjs': { base: 'a\n', head: 'b\n' },
  }));
  assert.equal(ciTools.tier, 'ci-tools');
  assert.equal(ciTools.e2eShards, 1);

  const duplicate = resolvePlan(int, base, gitRun({
    'README.md': { base: 'a\n', head: 'b\n' },
  }, { originMaster: sha }));
  assert.equal(duplicate.tier, 'duplicate');
  assert.equal(duplicate.e2eShards, 1);
});

test('CD1/CD2 workflow rejects broken lane, result and package routing', () => {
  const yaml = readFileSync(new URL('../../.github/workflows/ci.yml', import.meta.url), 'utf8');
  assert.deepEqual(validateWorkflow(yaml), []);
  for (const token of ['cron:', 'ci-tier.mjs plan', 'ci-tier.mjs specs',
    'if-no-files-found: error', 'needs.plan.outputs.run_unit',
    'needs.plan.outputs.run_visual', 'needs.plan.outputs.run_e2e',
    'needs.plan.outputs.run_rust', 'needs.plan.outputs.e2e_scope',
    '$expected', 'needs.plan.outputs.package',
    'ci-plan.json', 'ci-plan-${{ github.run_attempt }}', 'uses: ./.github/actions/package',
    "if: needs.plan.outputs.package == 'true'"]) {
    const mutated = yaml.replaceAll(token, 'broken');
    assert.notEqual(mutated, yaml, token);
    assert.ok(validateWorkflow(mutated).length, token);
  }
});

test('F3 no scoped plan has E2E_SHARDS_FULL shards', () => {
  for (const tier of ['ui', 'partial', 'none', 'docs', 'duplicate', 'ci-tools']) {
    assert.ok(e2eShardsFor(tier) < E2E_SHARDS_FULL, tier);
  }
  const scopedPr = resolvePlan(pr, base, gitRun({
    'ui/src/features/duplicates/DuplicatesView.tsx': { base: 'a\n', head: 'b\n' },
  }));
  assert.equal(scopedPr.e2eScope, 'scoped');
  assert.notEqual(scopedPr.e2eShards, E2E_SHARDS_FULL);
});

test('F4 formatStepSummary says reused only with a commit, else not needed', () => {
  const dup = resolvePlan(int, base, (...args) => args[0] === 'diff' ? 'README.md\0' : sha);
  const dupSummary = formatStepSummary(dup);
  assert.match(dupSummary, /\| unit \| not needed \| - \|/);
  assert.doesNotMatch(dupSummary, /\| unit \| reused \|/);

  const reusedSummary = formatStepSummary({
    lanes: {
      unit: { run: true, reason: 'changed', commit: base, runUrl: null, files: [] },
      visual: { run: false, reason: 'reused (no relevant changes)', commit: base, runUrl: null, files: [] },
      e2e: { run: false, reason: 'docs', commit: null, runUrl: null, files: [] },
      rust: { run: false, reason: 'reused (no relevant changes)', commit: base, runUrl: null, files: [] },
      app: { run: false, reason: 'duplicate', commit: null, runUrl: null, files: [] },
    },
  });
  assert.match(reusedSummary, /\| unit \| run \|/);
  assert.match(reusedSummary, /\| visual \| reused \| aaaaaaaa \|/);
  assert.match(reusedSummary, /\| e2e \| not needed \| - \|/);
  assert.match(reusedSummary, /\| rust \| reused \| aaaaaaaa \|/);
  assert.match(reusedSummary, /\| app \| not needed \| - \|/);
});
