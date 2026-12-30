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
import {
  assertVersionNotReused,
  buildReleaseNotes,
  parseCargoWorkspaceVersion,
  selectPreviousTag,
  validateAttestations,
  validateChangelog,
  validateStableBetaSelection,
  validateStableSources,
  validateVersionState,
} from './release-policy.mjs';
import {
  buildGhCreateArgs,
  buildGhVerifyArgs,
  buildLocalReleasePlan,
  releaseMetaRange,
  releasePaths,
  selectCiEvidence,
  sha256File,
  verifyPublishVisual,
} from './release.mjs';
import { E2E_SHARDS_FULL } from './ci-reuse.mjs';
import { RUST_PART_JOB_NAMES } from './rust-parts.mjs';

// Fixture repos must never inherit a caller's git hook variables (GIT_DIR, GIT_INDEX_FILE, ...):
// run from a hook they would write to the real repository (2026-12-17 incident).
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];

const here = path.dirname(fileURLToPath(import.meta.url));
const cli = path.join(here, 'release.mjs');
const repoRoot = path.resolve(here, '..', '..');
const workflowPath = path.join(repoRoot, '.github', 'workflows', 'release.yml');

function writeFixtureFile(dir, relative, content) {
  const full = path.join(dir, relative);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content, 'utf8');
}

function cargoToml(version, serde = '=1.0.229') {
  return `[workspace]
members = ["crates/core", "crates/desktop", "ui"]
resolver = "3"

[workspace.package]
version = "${version}"
edition = "2024"

[workspace.dependencies]
serde = "${serde}"
`;
}

function tauriConf(version) {
  return `${JSON.stringify(
    {
      productName: 'MyPikPak',
      identifier: 'com.mypikpak.client.v2',
      version,
      bundle: { targets: ['nsis'] },
    },
    null,
    2
  )}\n`;
}

function uiPackage(version) {
  return `${JSON.stringify(
    {
      name: 'mypikpak-ui',
      version,
      private: true,
      scripts: { build: 'vite build --mode app' },
    },
    null,
    2
  )}\n`;
}

function cargoLock(version, serde = '1.0.229') {
  const packages = [
    ['mypikpak-core', version],
    ['mypikpak-desktop', version],
    ['serde', serde],
  ];
  return (
    'version = 3\n\n' +
    packages
      .map(
        ([name, pkgVersion]) =>
          `[[package]]\nname = "${name}"\nversion = "${pkgVersion}"\ndependencies = [\n]\n`
      )
      .join('\n')
  );
}

function uiPackageLock(version, depVersion = '1.0.0') {
  return `${JSON.stringify(
    {
      name: 'mypikpak-ui',
      version,
      lockfileVersion: 3,
      packages: {
        '': { name: 'mypikpak-ui', version },
        'node_modules/dep': { version: depVersion },
      },
    },
    null,
    2
  )}\n`;
}

function changelog(version, { channel = 'beta', liveChecks = true, chinese = false } = {}) {
  if (chinese) {
    const lines = [
      '# 更新日志',
      '',
      '## [未发布]',
      '',
      `## [${version}] - 2026-12-17`,
      '',
      channel === 'beta' ? '预发布版：需要实测。' : '稳定版。',
      '',
      '### 新增',
      '',
      '- 一项变更。',
    ];
    if (channel === 'beta' && liveChecks) {
      lines.push('', '### 待实测清单', '', '1. 打开应用并确认界面正常。');
    }
    return `${lines.join('\n')}\n`;
  }
  const lines = [
    '# Changelog',
    '',
    '## [Unreleased]',
    '',
    `## [${version}] - 2026-12-17`,
    '',
    channel === 'beta' ? 'Pre-release: needs a live check.' : 'Stable release.',
    '',
    '### Added',
    '',
    '- One change.',
  ];
  if (channel === 'beta' && liveChecks) {
    lines.push('', '### Live checks', '', '1. Open the app and confirm it works.');
  }
  return `${lines.join('\n')}\n`;
}

function stableVersionFiles(version) {
  return {
    'Cargo.toml': cargoToml(version),
    'Cargo.lock': cargoLock(version),
    'crates/desktop/tauri.conf.json': tauriConf(version),
    'ui/package.json': uiPackage(version),
    'ui/package-lock.json': uiPackageLock(version),
  };
}

function writeVersionFiles(dir, version) {
  for (const [relative, content] of Object.entries(stableVersionFiles(version))) {
    writeFixtureFile(dir, relative, content);
  }
}

function git(dir, ...args) {
  return spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8' });
}

function gitOk(dir, ...args) {
  const res = git(dir, ...args);
  assert.equal(res.status, 0, `${args.join(' ')}\n${res.stdout}\n${res.stderr}`);
  return res.stdout.trim();
}

function initRepo() {
  const dir = mkdtempSync(path.join(tmpdir(), 'release-policy-'));
  gitOk(dir, 'init', '-b', 'master');
  gitOk(dir, 'config', 'user.name', 'Release Test');
  gitOk(dir, 'config', 'user.email', 'release-test@local');
  gitOk(dir, 'config', 'commit.gpgsign', 'false');
  gitOk(dir, 'config', 'tag.gpgsign', 'false');
  gitOk(dir, 'config', 'core.autocrlf', 'false');
  return dir;
}

function commitAll(dir, message) {
  gitOk(dir, 'add', '-A');
  gitOk(dir, 'commit', '-m', message);
  return gitOk(dir, 'rev-parse', 'HEAD');
}

function cliEnv(overrides = {}) {
  const env = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (/^GIT_/i.test(key) || key === 'NODE_TEST_CONTEXT') continue;
    env[key] = value;
  }
  return { ...env, RELEASE_REF: 'refs/heads/master', ...overrides };
}

function runCli(command, root, env) {
  return spawnSync(process.execPath, [cli, command, '--root', root], {
    cwd: root,
    encoding: 'utf8',
    env: cliEnv(env),
  });
}

function makeBetaFixture() {
  const dir = initRepo();
  const beta1 = '0.12.0-beta.1';
  writeVersionFiles(dir, beta1);
  writeFixtureFile(dir, 'CHANGELOG.md', changelog(beta1));
  writeFixtureFile(dir, 'CHANGELOG.zh-CN.md', changelog(beta1, { chinese: true }));
  writeFixtureFile(dir, 'crates/core/src/lib.rs', 'pub fn value() -> u32 { 1 }\n');
  const beta1Commit = commitAll(dir, 'beta 1');
  gitOk(dir, 'tag', 'v0.12.0-beta.1');
  return { dir, beta1, beta1Commit };
}

function makeStableFixture({ codeChange = false } = {}) {
  const { dir, beta1, beta1Commit } = makeBetaFixture();
  const stable = '0.12.0';
  writeVersionFiles(dir, stable);
  writeFixtureFile(dir, 'CHANGELOG.md', changelog(stable, { channel: 'stable' }));
  writeFixtureFile(dir, 'CHANGELOG.zh-CN.md', changelog(stable, { channel: 'stable', chinese: true }));
  if (codeChange) {
    writeFixtureFile(dir, 'crates/core/src/lib.rs', 'pub fn value() -> u32 { 2 }\n');
  }
  const stableCommit = commitAll(dir, 'stable 0.12.0');
  return { dir, beta1, beta1Commit, stable, stableCommit };
}

function stableAttestations() {
  return {
    RELEASE_NO_P1: 'true',
    RELEASE_VISUAL_EVIDENCE: 'true',
    RELEASE_LIVE_CHECKS_CONFIRMED: 'true',
    RELEASE_NO_OPEN_ISSUES: 'true',
  };
}

function readRunBlocks(yaml) {
  const lines = yaml.split(/\r?\n/);
  const blocks = [];
  for (let i = 0; i < lines.length; i += 1) {
    const match = /^(\s*)run:\s*(.*)$/.exec(lines[i]);
    if (!match) continue;
    if (match[2].trim() === '|' || match[2].trim() === '>') {
      const indent = match[1].length;
      const collected = [];
      for (let j = i + 1; j < lines.length; j += 1) {
        if (lines[j].trim() && lines[j].search(/\S/) <= indent) break;
        collected.push(lines[j]);
      }
      blocks.push(collected.join('\n'));
    } else {
      blocks.push(match[2]);
    }
  }
  return blocks;
}

test('release-policy positive: beta version files and bilingual live checks pass', () => {
  const version = '0.12.0-beta.1';
  assert.equal(parseCargoWorkspaceVersion(cargoToml(version)), version);
  validateVersionState({
    version,
    channel: 'beta',
    cargoToml: cargoToml(version),
    tauriConfText: tauriConf(version),
    uiPackageText: uiPackage(version),
    cargoLockText: cargoLock(version),
    packageLockText: uiPackageLock(version),
  });
  const notes = validateChangelog({
    version,
    channel: 'beta',
    enMarkdown: changelog(version),
    zhMarkdown: changelog(version, { chinese: true }),
  });
  assert.match(notes.body, /^\*\*预发布版。\*\*/);
  assert.match(notes.body, /\n\n---\n\n\*\*Pre-release\.\*\*/);
  assert.equal(buildReleaseNotes({ channel: 'stable', en: 'English', zh: '中文' }), '中文\n\n---\n\nEnglish');
  assert.match(notes.body, /### Live checks/);
  assert.match(notes.body, /### 待实测清单/);
  assert.equal(
    buildReleaseNotes({ channel: 'beta', en: notes.en, zh: notes.zh }),
    notes.body
  );
  validateAttestations({
    channel: 'beta',
    noP1: true,
    visualEvidence: true,
    liveChecksConfirmed: false,
    noOpenIssues: false,
  });
});

test('release-policy negative: a template line or a second section cannot be released', () => {
  const version = '0.12.0-beta.1';
  const en = changelog(version);
  const zh = changelog(version, { chinese: true });
  const check = (enMarkdown, zhMarkdown) => () => validateChangelog({ version, channel: 'beta', enMarkdown, zhMarkdown });
  assert.doesNotThrow(check(en, zh));
  assert.throws(check(en.replace('- One change.', '- TODO: describe the changes in this release.'), zh), /CHANGELOG\.md .*template line/);
  assert.throws(check(en.replace('1. Open', '1. TODO: open'), zh), /template line/);
  assert.throws(check(en, zh.replace('- 一项变更。', '- 待补充：记录本次发布的变更。')), /CHANGELOG\.zh-CN\.md .*template line/);
  assert.throws(check(en, zh.replace('1. 打开', '1. 待实测：打开')), /template line/);
  assert.throws(check(`${en}\n## [${version}] - 2026-12-18\n\n- Again.\n`, zh), /2 sections/);
});

test('release-policy negative: beta requires live checks in both changelogs', () => {
  const version = '0.12.0-beta.1';
  assert.throws(
    () =>
      validateChangelog({
        version,
        channel: 'beta',
        enMarkdown: changelog(version, { liveChecks: false }),
        zhMarkdown: changelog(version, { chinese: true }),
      }),
    /Live checks/
  );
  assert.throws(
    () =>
      validateChangelog({
        version,
        channel: 'beta',
        enMarkdown: changelog(version),
        zhMarkdown: changelog(version, { chinese: true, liveChecks: false }),
      }),
    /待实测清单/
  );
});

test('release-policy negative: version/channel mismatch and stale lock are rejected', () => {
  const beta = '0.12.0-beta.1';
  const stable = '0.12.0';
  assert.throws(
    () =>
      validateVersionState({
        version: stable,
        channel: 'beta',
        cargoToml: cargoToml(stable),
        tauriConfText: tauriConf(stable),
        uiPackageText: uiPackage(stable),
        cargoLockText: cargoLock(stable),
        packageLockText: uiPackageLock(stable),
      }),
    /beta channel requires a -beta\.N version/
  );
  assert.throws(
    () =>
      validateVersionState({
        version: beta,
        channel: 'stable',
        cargoToml: cargoToml(beta),
        tauriConfText: tauriConf(beta),
        uiPackageText: uiPackage(beta),
        cargoLockText: cargoLock(beta),
        packageLockText: uiPackageLock(beta),
      }),
    /stable channel requires a stable version/
  );
  assert.throws(
    () =>
      validateVersionState({
        version: beta,
        channel: 'beta',
        cargoToml: cargoToml(beta),
        tauriConfText: tauriConf(beta),
        uiPackageText: uiPackage(beta),
        cargoLockText: cargoLock('0.11.0-beta.4'),
        packageLockText: uiPackageLock(beta),
      }),
    /Cargo\.lock package mypikpak-core has version/
  );
  assert.throws(
    () =>
      validateVersionState({
        version: beta,
        channel: 'beta',
        cargoToml: cargoToml(beta),
        tauriConfText: tauriConf(beta),
        uiPackageText: uiPackage(beta),
        cargoLockText: cargoLock(beta),
        packageLockText: uiPackageLock('0.11.0-beta.4'),
      }),
    /ui\/package-lock\.json version/
  );
  assert.throws(
    () =>
      validateVersionState({
        version: beta,
        channel: 'beta',
        cargoToml: cargoToml(beta),
        tauriConfText: tauriConf('0.11.0-beta.4'),
        uiPackageText: uiPackage(beta),
        cargoLockText: cargoLock(beta),
        packageLockText: uiPackageLock(beta),
      }),
    /tauri\.conf\.json version/
  );
});

test('release-policy negative: prior tag must exist and be older; versions are never reused', () => {
  const tags = ['v0.11.0', 'v0.12.0-beta.1', 'v0.12.0-beta.2'];
  assert.equal(selectPreviousTag({ version: '0.12.0-beta.3', tags }), 'v0.12.0-beta.2');
  assert.equal(selectPreviousTag({ version: '0.12.0', tags }), 'v0.11.0');
  assert.equal(
    selectPreviousTag({ version: '0.12.0-beta.3', tags, requestedTag: 'v0.12.0-beta.2' }),
    'v0.12.0-beta.2'
  );
  assert.throws(
    () => selectPreviousTag({ version: '0.12.0', tags, requestedTag: 'v9.9.9' }),
    /does not exist/
  );
  assert.throws(
    () => selectPreviousTag({ version: '0.12.0-beta.1', tags, requestedTag: 'v0.12.0-beta.2' }),
    /must be older/
  );
  assert.throws(
    () => assertVersionNotReused({ version: '0.12.0-beta.2', tags }),
    /versions are never reused/
  );
});

test('release-policy positive: stable accepts latest same-core beta with version-only diff and lock bump', () => {
  const beta = '0.12.0-beta.1';
  const stable = '0.12.0';
  const tags = ['v0.11.0', 'v0.12.0-beta.1'];
  const selection = validateStableBetaSelection({ version: stable, tags });
  assert.equal(selection.betaTag, 'v0.12.0-beta.1');
  assert.equal(selection.betaVersion, beta);
  const files = {
    'Cargo.toml': [cargoToml(beta), cargoToml(stable)],
    'Cargo.lock': [cargoLock(beta), cargoLock(stable)],
    'crates/desktop/tauri.conf.json': [tauriConf(beta), tauriConf(stable)],
    'ui/package.json': [uiPackage(beta), uiPackage(stable)],
    'ui/package-lock.json': [uiPackageLock(beta), uiPackageLock(stable)],
  };
  const changedFiles = [...Object.keys(files), 'CHANGELOG.md', 'CHANGELOG.zh-CN.md'];
  const checked = validateStableSources({
    betaTag: selection.betaTag,
    betaVersion: beta,
    targetVersion: stable,
    changedFiles,
    readFile: (revision, file) => {
      if (file.startsWith('CHANGELOG')) return `notes ${revision}`;
      return files[file][revision === 'HEAD' ? 1 : 0];
    },
  });
  assert.ok(checked.includes('Cargo.lock'));
  assert.ok(checked.includes('CHANGELOG.md'));
});

test('release-policy negative: stable rejects code, dependency, and lock content changes', () => {
  const beta = '0.12.0-beta.1';
  const stable = '0.12.0';
  const baseFiles = {
    'Cargo.toml': [cargoToml(beta), cargoToml(stable)],
    'Cargo.lock': [cargoLock(beta), cargoLock(stable)],
    'crates/desktop/tauri.conf.json': [tauriConf(beta), tauriConf(stable)],
    'ui/package.json': [uiPackage(beta), uiPackage(stable)],
    'ui/package-lock.json': [uiPackageLock(beta), uiPackageLock(stable)],
  };
  const run = (changedFile, before, after) =>
    validateStableSources({
      betaTag: 'v0.12.0-beta.1',
      betaVersion: beta,
      targetVersion: stable,
      changedFiles: [changedFile],
      readFile: (_revision, file) =>
        file === changedFile ? (_revision === 'HEAD' ? after : before) : baseFiles[file]?.[0],
    });
  assert.throws(() => run('crates/core/src/lib.rs', 'a', 'b'), /forbidden change: crates\/core\/src\/lib\.rs/);
  assert.throws(
    () => run('Cargo.toml', cargoToml(beta), cargoToml(stable, '=1.0.230')),
    /Cargo\.toml differs beyond the \[workspace\.package\] version field/
  );
  assert.throws(
    () => run('Cargo.lock', cargoLock(beta), cargoLock(stable, '1.0.230')),
    /Cargo\.lock differs beyond mypikpak workspace package versions/
  );
  assert.throws(
    () => run('ui/package.json', uiPackage(beta), uiPackage(stable).replace('vite build --mode app', 'vite build')),
    /ui\/package\.json differs beyond its version field/
  );
  assert.throws(
    () => run('ui/package-lock.json', uiPackageLock(beta), uiPackageLock(stable, '2.0.0')),
    /ui\/package-lock\.json differs beyond its version fields/
  );
});

test('release-policy negative: stable must promote the latest beta of the same core', () => {
  assert.throws(
    () =>
      validateStableBetaSelection({
        version: '0.12.0',
        tags: ['v0.12.0-beta.1', 'v0.13.0-beta.1'],
      }),
    /must promote the latest beta/
  );
  assert.throws(
    () => validateStableBetaSelection({ version: '0.12.0', tags: ['v0.11.0'] }),
    /no beta tag exists/
  );
  assert.throws(
    () => validateStableBetaSelection({ version: '0.12.0-beta.2', tags: ['v0.12.0-beta.1'] }),
    /stable channel requires a stable version/
  );
});

test('release-policy negative: attestations fail closed for beta and stable', () => {
  assert.throws(
    () => validateAttestations({ channel: 'beta', noP1: false, visualEvidence: true }),
    /no-open-P1/
  );
  assert.throws(
    () => validateAttestations({ channel: 'beta', noP1: true, visualEvidence: false }),
    /visual-evidence/
  );
  assert.throws(
    () =>
      validateAttestations({
        channel: 'stable',
        noP1: true,
        visualEvidence: true,
        liveChecksConfirmed: false,
        noOpenIssues: true,
      }),
    /live check/
  );
  assert.throws(
    () =>
      validateAttestations({
        channel: 'stable',
        noP1: true,
        visualEvidence: true,
        liveChecksConfirmed: true,
        noOpenIssues: false,
      }),
    /open user-reported issues/
  );
  assert.doesNotThrow(() =>
    validateAttestations({
      channel: 'stable',
      noP1: true,
      visualEvidence: true,
      liveChecksConfirmed: true,
      noOpenIssues: true,
    })
  );
});

test('release-policy positive: gh release args are channel-specific and verified', () => {
  const base = {
    tag: 'v0.12.0-beta.1',
    version: '0.12.0-beta.1',
    installerPath: 'installer.exe',
    checksumsPath: 'SHA256SUMS.txt',
    notesPath: 'notes.md',
  };
  const betaArgs = buildGhCreateArgs({ ...base, channel: 'beta' });
  assert.ok(betaArgs.includes('--prerelease'));
  assert.ok(betaArgs.includes('--verify-tag'));
  assert.ok(betaArgs.includes('--notes-file'));
  assert.equal(betaArgs[0], 'release');
  assert.equal(betaArgs[1], 'create');
  const stableArgs = buildGhCreateArgs({
    ...base,
    tag: 'v0.12.0',
    version: '0.12.0',
    channel: 'stable',
  });
  assert.ok(!stableArgs.includes('--prerelease'));
  assert.ok(stableArgs.includes('--verify-tag'));
  assert.deepEqual(buildGhVerifyArgs('v0.12.0'), [
    'release',
    'view',
    'v0.12.0',
    '--json',
    'body,isPrerelease,isDraft,tagName',
  ]);
});

test('release-policy positive: local release plan mandates gates, build, scan, exact tag and gh verify', () => {
  const root = path.join(tmpdir(), 'release-plan');
  const baseSha = 'a'.repeat(40);
  const commit = 'b'.repeat(40);
  const plan = buildLocalReleasePlan({
    root,
    version: '0.12.0-beta.1',
    channel: 'beta',
    baseSha,
    commit,
    tag: 'v0.12.0-beta.1',
    installerPath: 'target/release/bundle/nsis/MyPikPak_0.12.0-beta.1_x64-setup.exe',
  });
  const gates = plan.find((step) => step.name === 'foundation gates');
  assert.deepEqual(gates.args, ['tools/guards/run-all.mjs', '--merge', '--base', baseSha]);
  assert.ok(plan.some((step) => step.args.includes('scripts/build-release.ps1')));
  assert.ok(plan.some((step) => step.args.includes('tools/check-release-fake.ps1')));
  const tagStep = plan.find((step) => step.name === 'tag exact commit');
  assert.deepEqual(tagStep.args, ['tag', 'v0.12.0-beta.1', commit]);
  const gh = plan.find((step) => step.name === 'create github release');
  assert.ok(gh.args.includes('--prerelease'));
  assert.ok(plan.some((step) => step.name === 'verify release notes'));
  assert.ok(!plan.some((step) => step.args.some((arg) => /skip/i.test(arg))));
});

test('release-policy positive: workflow is manual Windows master-only CD with protected publish', () => {
  const yaml = readFileSync(workflowPath, 'utf8').replace(/\r\n?/g, '\n');
  assert.match(yaml, /^on:\n  workflow_dispatch:/m);
  assert.doesNotMatch(yaml, /^\s+push:/m);
  assert.doesNotMatch(yaml, /^\s+pull_request:/m);
  assert.doesNotMatch(yaml, /ci_run_id/);
  assert.match(yaml, /options:\n\s+- beta\n\s+- stable/);
  assert.ok((yaml.match(/runs-on: windows-latest/g) || []).length >= 3);
  assert.ok((yaml.match(/fetch-depth: 0/g) || []).length >= 3);
  assert.match(yaml, /if: github\.ref == 'refs\/heads\/master'/);
  assert.match(yaml, /uses: \.\/\.github\/workflows\/ci\.yml/);
  assert.match(yaml, /with:\n\s+base: \$\{\{ needs\.preflight\.outputs\.base \}\}/);
  const setupLines = yaml.split(/\r?\n/);
  for (let i = 0; i < setupLines.length; i += 1) {
    if (!setupLines[i].includes('uses: ./.github/actions/setup')) continue;
    for (let j = i + 1; j < setupLines.length; j += 1) {
      if (/^\s+- name:/.test(setupLines[j]) || /^\s*[a-z]+:$/.test(setupLines[j])) break;
      assert.doesNotMatch(setupLines[j], /^\s+with:/, 'shared setup must take no inputs');
    }
  }
  assert.ok(setupLines.some((line) => line.includes('uses: ./.github/actions/setup')));
  assert.match(yaml, /^permissions:\n  contents: read$/m);
  assert.equal((yaml.match(/contents:\s*write/g) || []).length, 1);
  const publishIndex = yaml.indexOf('  publish:');
  const writeIndex = yaml.indexOf('contents: write');
  assert.ok(publishIndex > 0 && writeIndex > publishIndex);
  const publishSection = yaml.slice(publishIndex);
  assert.match(publishSection, /environment:\n\s+name: \$\{\{ inputs\.channel \}\}/);
  assert.match(yaml, /node tools\/guards\/run-all\.mjs --check --base \$env:BASE_SHA/);
  assert.doesNotMatch(yaml, /run-all\.mjs --merge/);
  assert.doesNotMatch(yaml, /scripts\/build-release\.ps1/);
  assert.doesNotMatch(yaml, /evidence\.mjs|ci-evidence\.json/);
  assert.match(yaml, /uses: \.\/\.github\/actions\/package/);
  assert.match(yaml, /tools\/ci\/installer-smoke\.ps1/);
  assert.match(yaml, /node tools\/ci\/release\.mjs select-ci/);
  assert.match(yaml, /node tools\/ci\/release\.mjs preflight/);
  assert.match(yaml, /node tools\/ci\/release\.mjs prepare-artifacts/);
  assert.match(yaml, /node tools\/ci\/release\.mjs publish/);
  assert.match(yaml, /actions\/upload-artifact@v4/);
  assert.match(yaml, /actions\/download-artifact@v4/);
  assert.match(yaml, /RELEASE_VISUAL_AUTO: \$\{\{ steps\.select\.outputs\.visual_auto \}\}/);
  for (const block of readRunBlocks(yaml)) {
    assert.doesNotMatch(block, /\$\{\{/, 'untrusted expressions must not be interpolated into run scripts');
  }
});

const repo = 'example/repo';
const workflowIds = { ci: 777, release: 888 };

function ciPlan(sha, planBase, packageFlag = false, overrides = {}) {
  return { sha, base: planBase, tier: 'full', package: packageFlag, e2eShards: E2E_SHARDS_FULL, event: 'push', ...overrides };
}

function ciJobs(attempt, packageFlag, overrides = {}, prefix = '') {
  const jobs = ['Plan', 'Fast gates', 'UI full', 'UI unit', 'UI visual', 'Rust lint', ...RUST_PART_JOB_NAMES, 'Rust full', 'ci-required'].map((name) => ({
    name: prefix + name,
    run_attempt: attempt,
    status: 'completed',
    conclusion: 'success',
  }));
  for (let shard = 1; shard <= E2E_SHARDS_FULL; shard += 1) {
    jobs.push({
      name: prefix + `E2E shard ${shard}`,
      run_attempt: attempt,
      status: 'completed',
      conclusion: 'success',
    });
  }
  jobs.push({
    name: prefix + 'Windows app build',
    run_attempt: attempt,
    status: 'completed',
    conclusion: packageFlag ? 'success' : 'skipped',
  });
  return jobs.map((job) => ({
    ...job,
    ...(overrides[job.name.slice(prefix.length)] ?? overrides[job.name] ?? {}),
  }));
}

function releaseJobs(attempt, packageFlag, overrides = {}) {
  const jobs = [
    ...ciJobs(attempt, packageFlag, overrides, 'CI / '),
    { name: 'Release preflight', run_attempt: attempt, status: 'completed', conclusion: 'success' },
    { name: 'Package the release installer', run_attempt: attempt, status: 'completed', conclusion: 'success' },
    { name: 'Publish protected release', run_attempt: attempt, status: 'completed', conclusion: 'success' },
  ];
  return jobs.map((job) => ({ ...job, ...(overrides[job.name] ?? {}) }));
}

function makeRun(id, sha, overrides = {}) {
  return {
    id,
    workflow_id: workflowIds.ci,
    path: '.github/workflows/ci.yml',
    event: 'push',
    repository: { full_name: repo },
    head_repository: { full_name: repo },
    head_branch: 'master',
    head_sha: sha,
    run_attempt: 1,
    status: 'completed',
    conclusion: 'success',
    ...overrides,
  };
}

function selectFrom({
  head,
  planBase,
  channel = 'beta',
  betaSha = null,
  history,
  rangeMeta = () => true,
  betaAncestors = null,
  runsBySha,
  plansByRun,
  jobsByRun = new Map(),
}) {
  return selectCiEvidence({
    repo,
    head,
    base: planBase,
    channel,
    betaSha,
    history,
    workflowIds,
    rangeIsReleaseMeta: rangeMeta,
    isAncestorOfBeta: betaAncestors ?? (() => true),
    listRuns: (sha) => runsBySha.get(sha) ?? [],
    getJobs: (run, attempt) => {
      const custom = jobsByRun.get(run.id);
      if (typeof custom === 'function') return custom(attempt);
      if (custom) return custom;
      const plan = plansByRun.get(run.id);
      return ciJobs(attempt, Boolean(plan?.package));
    },
    readPlan: (run) => plansByRun.get(run.id) ?? null,
  });
}

test('CIR-02 select-ci reuses newest full run when only release-meta follows', () => {
  const head = '3'.repeat(40);
  const metaSha = '2'.repeat(40);
  const fullSha = '1'.repeat(40);
  const olderSha = '0'.repeat(40);
  const priorBase = '9'.repeat(40);
  const result = selectFrom({
    head,
    planBase: priorBase,
    history: [head, metaSha, fullSha, olderSha],
    rangeMeta: () => true,
    runsBySha: new Map([
      [fullSha, [makeRun(100, fullSha)]],
      [olderSha, [makeRun(90, olderSha)]],
    ]),
    plansByRun: new Map([
      [100, ciPlan(fullSha, priorBase, true)],
      [90, ciPlan(olderSha, priorBase, true)],
    ]),
  });
  assert.equal(result.tests, 'reuse');
  assert.equal(result.runId, '100');
  assert.equal(result.attempt, 1);
  assert.equal(result.visualAuto, true);
});

test('CIR-02 select-ci runs tests when a scoped-only commit follows', () => {
  const head = '4'.repeat(40);
  const fullSha = '2'.repeat(40);
  const priorBase = '9'.repeat(40);
  const result = selectFrom({
    head,
    planBase: priorBase,
    history: [head, fullSha],
    rangeMeta: () => false,
    runsBySha: new Map([
      [head, [makeRun(150, head)]],
      [fullSha, [makeRun(140, fullSha)]],
    ]),
    plansByRun: new Map([
      [150, ciPlan(head, priorBase, false, { tier: 'partial', e2eShards: 1 })],
      [140, ciPlan(fullSha, priorBase, false)],
    ]),
  });
  assert.equal(result.tests, 'run');
  assert.equal(result.visualAuto, true);
});

test('PR-1 stable reuses a beta whose tests ran inside the beta release run', () => {
  const stableHead = '5'.repeat(40);
  const betaSha = '4'.repeat(40);
  const stableBase = '9'.repeat(40);
  const betaBase = '8'.repeat(40);
  const betaRun = makeRun(500, betaSha, {
    workflow_id: workflowIds.release,
    path: '.github/workflows/release.yml',
    event: 'workflow_dispatch',
  });
  const releasePlan = {
    sha: betaSha,
    base: betaBase,
    tier: 'full',
    package: false,
    e2eShards: E2E_SHARDS_FULL,
    event: 'workflow_dispatch',
  };
  const result = selectFrom({
    head: stableHead,
    planBase: stableBase,
    channel: 'stable',
    betaSha,
    history: [stableHead, betaSha],
    rangeMeta: (sha) => sha === betaSha,
    betaAncestors: (sha) => sha === betaSha,
    runsBySha: new Map([[betaSha, [betaRun]]]),
    plansByRun: new Map([[500, releasePlan]]),
    jobsByRun: new Map([[500, releaseJobs(1, false)]]),
  });
  assert.equal(result.tests, 'reuse');
  assert.equal(result.runId, '500');
  assert.equal(result.attempt, 1);
  assert.equal(result.visualAuto, false);

  // A full run on the stable promotion commit is not reachable from the beta tag.
  const promotionRun = makeRun(600, stableHead);
  const stableRun = selectFrom({
    head: stableHead,
    planBase: stableBase,
    channel: 'stable',
    betaSha,
    history: [stableHead, betaSha],
    rangeMeta: (sha) => sha === betaSha,
    betaAncestors: (sha) => sha === betaSha,
    runsBySha: new Map([
      [stableHead, [promotionRun]],
      [betaSha, [betaRun]],
    ]),
    plansByRun: new Map([
      [600, ciPlan(stableHead, stableBase, false)],
      [500, releasePlan],
    ]),
    jobsByRun: new Map([[500, releaseJobs(1, false)]]),
  });
  assert.equal(stableRun.tests, 'reuse');
  assert.equal(stableRun.runId, '500');
});

test('CI-B2b select-ci reuses a full run followed by ci-tools-only commits', () => {
  const dir = initRepo();
  try {
    writeFixtureFile(dir, 'crates/core/src/lib.rs', 'pub fn value() -> u32 { 1 }\n');
    const fullSha = commitAll(dir, 'full');
    writeFixtureFile(dir, '.github/workflows/release.yml', 'name: Release\n');
    const ciToolsSha = commitAll(dir, 'release workflow');
    writeFixtureFile(dir, 'tools/ci/release.mjs', '// tweak\n');
    writeFixtureFile(dir, '.github/actions/package/action.yml', 'name: package\n');
    writeFixtureFile(dir, 'scripts/bump-version.mjs', '// tweak\n');
    const head = commitAll(dir, 'ci tools');
    assert.equal(releaseMetaRange(dir, fullSha, head), true);

    writeFixtureFile(dir, 'CHANGELOG.md', '# Changelog\n');
    const metaSha = commitAll(dir, 'changelog');
    assert.equal(releaseMetaRange(dir, fullSha, metaSha), true);

    writeFixtureFile(dir, 'crates/core/src/lib.rs', 'pub fn value() -> u32 { 2 }\n');
    const codeSha = commitAll(dir, 'code');
    assert.equal(releaseMetaRange(dir, fullSha, codeSha), false);

    writeFixtureFile(dir, 'tools/ci/ci-tier.mjs', '// tweak\n');
    const tierSha = commitAll(dir, 'fast gate script');
    assert.equal(releaseMetaRange(dir, codeSha, tierSha), false);

    const result = selectFrom({
      head,
      planBase: fullSha,
      history: [head, ciToolsSha, fullSha],
      rangeMeta: (sha) => releaseMetaRange(dir, sha, head),
      runsBySha: new Map([[fullSha, [makeRun(200, fullSha)]]]),
      plansByRun: new Map([[200, ciPlan(fullSha, fullSha, false)]]),
    });
    assert.equal(result.tests, 'reuse');
    assert.equal(result.runId, '200');
    assert.equal(result.attempt, 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('CI-B3 select-ci requires UI unit and every E2E shard', () => {
  const head = '8'.repeat(40);
  const priorBase = '9'.repeat(40);
  const baseOptions = {
    head,
    planBase: priorBase,
    history: [head],
    rangeMeta: () => true,
    runsBySha: new Map([[head, [makeRun(900, head)]]]),
    plansByRun: new Map([[900, ciPlan(head, priorBase, false)]]),
  };
  const jobs = ciJobs(1, false, {}, '');
  const select = (candidateJobs) =>
    selectFrom({ ...baseOptions, jobsByRun: new Map([[900, candidateJobs]]) });
  assert.equal(select(jobs).tests, 'reuse');

  const missingUnit = jobs.filter((job) => job.name !== 'UI unit');
  assert.equal(select(missingUnit).tests, 'run');

  for (let shard = 1; shard <= E2E_SHARDS_FULL; shard += 1) {
    const missingShard = jobs.filter((job) => job.name !== `E2E shard ${shard}`);
    assert.equal(select(missingShard).tests, 'run', `missing E2E shard ${shard}`);
  }

  for (const name of ['UI unit', 'E2E shard 1', `E2E shard ${E2E_SHARDS_FULL}`]) {
    const failed = jobs.map((job) => (job.name === name ? { ...job, conclusion: 'failure' } : job));
    assert.equal(select(failed).tests, 'run', `failed ${name}`);
  }

  const extraShard = [
    ...jobs,
    { name: `E2E shard ${E2E_SHARDS_FULL + 1}`, run_attempt: 1, status: 'completed', conclusion: 'success' },
  ];
  assert.equal(select(extraShard).tests, 'run');

  const unknownJob = [
    ...jobs,
    { name: 'Mystery job', run_attempt: 1, status: 'completed', conclusion: 'success' },
  ];
  assert.equal(select(unknownJob).tests, 'run');

  const stableHead = '5'.repeat(40);
  const betaSha = '4'.repeat(40);
  const betaRun = makeRun(901, betaSha, {
    workflow_id: workflowIds.release,
    path: '.github/workflows/release.yml',
    event: 'workflow_dispatch',
  });
  const releasePlan = {
    sha: betaSha,
    base: '7'.repeat(40),
    tier: 'full',
    package: false,
    e2eShards: E2E_SHARDS_FULL,
    event: 'workflow_dispatch',
  };
  const prefixed = selectFrom({
    head: stableHead,
    planBase: '6'.repeat(40),
    channel: 'stable',
    betaSha,
    history: [stableHead, betaSha],
    rangeMeta: (sha) => sha === betaSha,
    betaAncestors: (sha) => sha === betaSha,
    runsBySha: new Map([[betaSha, [betaRun]]]),
    plansByRun: new Map([[901, releasePlan]]),
    jobsByRun: new Map([[901, releaseJobs(1, false)]]),
  });
  assert.equal(prefixed.tests, 'reuse');
  assert.equal(prefixed.runId, '901');
});

test('CIB2-R2 release-run evidence rejects unprefixed or missing CI jobs', () => {
  const stableHead = '5'.repeat(40);
  const betaSha = '4'.repeat(40);
  const stableBase = '9'.repeat(40);
  const betaBase = '8'.repeat(40);
  const betaRun = makeRun(500, betaSha, {
    workflow_id: workflowIds.release,
    path: '.github/workflows/release.yml',
    event: 'workflow_dispatch',
  });
  const releasePlan = {
    sha: betaSha,
    base: betaBase,
    tier: 'full',
    package: false,
    e2eShards: E2E_SHARDS_FULL,
    event: 'workflow_dispatch',
  };
  const baseOptions = {
    head: stableHead,
    planBase: stableBase,
    channel: 'stable',
    betaSha,
    history: [stableHead, betaSha],
    rangeMeta: (sha) => sha === betaSha,
    betaAncestors: (sha) => sha === betaSha,
    runsBySha: new Map([[betaSha, [betaRun]]]),
    plansByRun: new Map([[500, releasePlan]]),
  };

  const unprefixed = selectFrom({
    ...baseOptions,
    jobsByRun: new Map([
      [
        500,
        [
          ...ciJobs(1, false),
          { name: 'Release preflight', run_attempt: 1, status: 'completed', conclusion: 'success' },
          { name: 'Package the release installer', run_attempt: 1, status: 'completed', conclusion: 'success' },
          { name: 'Publish protected release', run_attempt: 1, status: 'completed', conclusion: 'success' },
        ],
      ],
    ]),
  });
  assert.equal(unprefixed.tests, 'run');

  const missingRust = selectFrom({
    ...baseOptions,
    jobsByRun: new Map([
      [500, releaseJobs(1, false).filter((job) => job.name !== 'CI / Rust full')],
    ]),
  });
  assert.equal(missingRust.tests, 'run');

  const missingPreflight = selectFrom({
    ...baseOptions,
    jobsByRun: new Map([
      [500, releaseJobs(1, false).filter((job) => job.name !== 'Release preflight')],
    ]),
  });
  assert.equal(missingPreflight.tests, 'run');

  const failedPreflight = selectFrom({
    ...baseOptions,
    jobsByRun: new Map([
      [
        500,
        releaseJobs(1, false, { 'Release preflight': { conclusion: 'failure' } }),
      ],
    ]),
  });
  assert.equal(failedPreflight.tests, 'run');
});

test('PR-7 partial rerun, skipped app and missing ci-plan are handled', () => {
  const head = '6'.repeat(40);
  const priorBase = '9'.repeat(40);
  const baseOptions = {
    head,
    planBase: priorBase,
    history: [head],
    rangeMeta: () => true,
    runsBySha: new Map([[head, [makeRun(700, head, { run_attempt: 2 })]]]),
  };
  const partial = selectFrom({
    ...baseOptions,
    plansByRun: new Map([[700, ciPlan(head, priorBase, false)]]),
    jobsByRun: new Map([
      [700, (attempt) => ciJobs(attempt, false, { 'Rust full': { run_attempt: 1 } })],
    ]),
  });
  assert.equal(partial.tests, 'run');

  const skippedApp = selectFrom({
    ...baseOptions,
    plansByRun: new Map([[700, ciPlan(head, priorBase, false)]]),
  });
  assert.equal(skippedApp.tests, 'reuse');

  const appRequired = selectFrom({
    ...baseOptions,
    plansByRun: new Map([[700, ciPlan(head, priorBase, true)]]),
    jobsByRun: new Map([[700, (attempt) => ciJobs(attempt, false)]]),
  });
  assert.equal(appRequired.tests, 'run');

  const missingPlan = selectFrom({
    ...baseOptions,
    plansByRun: new Map(),
  });
  assert.equal(missingPlan.tests, 'run');

  const missingJob = selectFrom({
    ...baseOptions,
    plansByRun: new Map([[700, ciPlan(head, priorBase, false)]]),
    jobsByRun: new Map([[700, (attempt) => ciJobs(attempt, false).filter((job) => job.name !== 'ci-required')]]),
  });
  assert.equal(missingJob.tests, 'run');
});

test('PR-3 base == prior tag auto-passes visual, other base requires attestation', () => {
  const head = '7'.repeat(40);
  const priorTag = '9'.repeat(40);
  const otherBase = '8'.repeat(40);
  const state = { base: priorTag, commit: head };

  const same = selectFrom({
    head,
    planBase: priorTag,
    history: [head],
    runsBySha: new Map([[head, [makeRun(800, head)]]]),
    plansByRun: new Map([[800, ciPlan(head, priorTag, false)]]),
  });
  assert.equal(same.tests, 'reuse');
  assert.equal(same.visualAuto, true);
  assert.equal(
    verifyPublishVisual({ state, plan: same.plan, visualEvidence: false }),
    'auto'
  );

  const other = selectFrom({
    head,
    planBase: priorTag,
    history: [head],
    runsBySha: new Map([[head, [makeRun(810, head)]]]),
    plansByRun: new Map([[810, ciPlan(head, otherBase, false)]]),
  });
  assert.equal(other.tests, 'reuse');
  assert.equal(other.visualAuto, false);
  assert.throws(
    () => verifyPublishVisual({ state, plan: other.plan, visualEvidence: false }),
    /visual-evidence/
  );
  assert.equal(
    verifyPublishVisual({ state, plan: other.plan, visualEvidence: true }),
    'attested'
  );

  const inRun = selectFrom({ head, planBase: priorTag, history: [head], runsBySha: new Map() });
  assert.equal(inRun.tests, 'run');
  assert.equal(inRun.visualAuto, true);
});

test('CRU-08 release rejects older run without UI visual and runs with skipped lanes', () => {
  const head = '8'.repeat(40);
  const priorBase = '9'.repeat(40);
  const baseOptions = {
    head,
    planBase: priorBase,
    history: [head],
    rangeMeta: () => true,
    runsBySha: new Map([[head, [makeRun(950, head)]]]),
    plansByRun: new Map([[950, ciPlan(head, priorBase, false)]]),
  };
  const withoutVisual = ciJobs(1, false).filter((job) => job.name !== 'UI visual');
  assert.equal(selectFrom({ ...baseOptions, jobsByRun: new Map([[950, withoutVisual]]) }).tests, 'run');

  const skippedVisual = ciJobs(1, false, { 'UI visual': { conclusion: 'skipped' } });
  assert.equal(selectFrom({ ...baseOptions, jobsByRun: new Map([[950, skippedVisual]]) }).tests, 'run');
});

test('CSP-08 release rejects 4-shard runs and runs missing split Rust jobs or Plan', () => {
  const head = '8'.repeat(40);
  const priorBase = '9'.repeat(40);
  const baseOptions = {
    head,
    planBase: priorBase,
    history: [head],
    rangeMeta: () => true,
    runsBySha: new Map([[head, [makeRun(960, head)]]]),
    plansByRun: new Map([[960, ciPlan(head, priorBase, false)]]),
  };
  for (const required of ['Plan', 'Rust lint', ...RUST_PART_JOB_NAMES]) {
    const missing = ciJobs(1, false).filter((job) => job.name !== required);
    assert.equal(selectFrom({ ...baseOptions, jobsByRun: new Map([[960, missing]]) }).tests, 'run', `missing ${required}`);
  }
  const fourShardPlan = ciPlan(head, priorBase, false, { e2eShards: 4 });
  const fourShardJobs = ciJobs(1, false).filter((job) => !/^E2E shard [5-8]$/.test(job.name));
  assert.equal(
    selectFrom({
      ...baseOptions,
      plansByRun: new Map([[960, fourShardPlan]]),
      jobsByRun: new Map([[960, fourShardJobs]]),
    }).tests,
    'run',
    '4-shard run must be rejected'
  );
});

test('O-4 visualAuto compares plan.visualBase with previous tag', () => {
  const head = '7'.repeat(40);
  const priorTag = '9'.repeat(40);
  const otherBase = '8'.repeat(40);
  const state = { base: priorTag, commit: head };

  const matchVisual = selectFrom({
    head,
    planBase: priorTag,
    history: [head],
    runsBySha: new Map([[head, [makeRun(820, head)]]]),
    plansByRun: new Map([[820, ciPlan(head, otherBase, false, { visualBase: priorTag })]]),
  });
  assert.equal(matchVisual.tests, 'reuse');
  assert.equal(matchVisual.visualAuto, true);
  assert.equal(verifyPublishVisual({ state, plan: matchVisual.plan, visualEvidence: false }), 'auto');

  const mismatchVisual = selectFrom({
    head,
    planBase: priorTag,
    history: [head],
    runsBySha: new Map([[head, [makeRun(830, head)]]]),
    plansByRun: new Map([[830, ciPlan(head, priorTag, false, { visualBase: otherBase })]]),
  });
  assert.equal(mismatchVisual.tests, 'reuse');
  assert.equal(mismatchVisual.visualAuto, false);
  assert.throws(() => verifyPublishVisual({ state, plan: mismatchVisual.plan, visualEvidence: false }), /visual-evidence/);
});

test('PR-10 publish re-verifies visual_auto', () => {
  const commit = '7'.repeat(40);
  const priorTag = '9'.repeat(40);
  const otherBase = '8'.repeat(40);
  const state = { base: priorTag, commit };

  assert.equal(
    verifyPublishVisual({ state, plan: ciPlan(commit, priorTag, false), visualEvidence: false }),
    'auto'
  );
  assert.throws(
    () => verifyPublishVisual({ state, plan: ciPlan(commit, otherBase, false), visualEvidence: false }),
    /visual-evidence/
  );
  assert.equal(
    verifyPublishVisual({ state, plan: ciPlan(commit, otherBase, false), visualEvidence: true }),
    'attested'
  );
  assert.throws(
    () => verifyPublishVisual({ state, plan: null, visualEvidence: false }),
    /visual-evidence/
  );

  const yaml = readFileSync(workflowPath, 'utf8').replace(/\r\n?/g, '\n');
  const publish = yaml.slice(yaml.indexOf('  publish:'));
  assert.match(publish, /RELEASE_CI_RUN: \$\{\{ needs\.preflight\.outputs\.ci_run \}\}/);
  assert.match(publish, /RELEASE_CI_ATTEMPT: \$\{\{ needs\.preflight\.outputs\.ci_attempt \}\}/);
  assert.doesNotMatch(publish, /RELEASE_VISUAL_AUTO/);
});

test('release-policy positive: stable preflight CLI verifies tag ancestry and version-only promotion', () => {
  const fixture = makeStableFixture();
  const outputFile = path.join(fixture.dir, 'gh-output.txt');
  try {
    const res = runCli('preflight', fixture.dir, {
      ...stableAttestations(),
      RELEASE_CHANNEL: 'stable',
      RELEASE_EXPECTED_COMMIT: fixture.stableCommit,
      GITHUB_OUTPUT: outputFile,
    });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const outputs = readFileSync(outputFile, 'utf8');
    assert.match(outputs, /^version=0\.12\.0$/m);
    assert.match(outputs, /^tag=v0\.12\.0$/m);
    assert.match(outputs, new RegExp(`^base=${fixture.beta1Commit}$`, 'm'));
    assert.match(outputs, /^previous_tag=v0\.12\.0-beta\.1$/m);
    assert.match(outputs, /^commit=[0-9a-f]{40}$/m);
  } finally {
    rmSync(fixture.dir, { recursive: true, force: true });
  }
});

test('release-policy negative: stable preflight CLI rejects a code change after the beta tag', () => {
  const fixture = makeStableFixture({ codeChange: true });
  try {
    const res = runCli('preflight', fixture.dir, {
      ...stableAttestations(),
      RELEASE_CHANNEL: 'stable',
      RELEASE_EXPECTED_COMMIT: fixture.stableCommit,
    });
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stderr, /forbidden change: crates\/core\/src\/lib\.rs/);
  } finally {
    rmSync(fixture.dir, { recursive: true, force: true });
  }
});

test('release-policy positive: prepare-artifacts hashes installer and writes bilingual notes', () => {
  const { dir, beta1 } = makeBetaFixture();
  const beta2 = '0.12.0-beta.2';
  try {
    writeVersionFiles(dir, beta2);
    writeFixtureFile(dir, 'CHANGELOG.md', changelog(beta2));
    writeFixtureFile(dir, 'CHANGELOG.zh-CN.md', changelog(beta2, { chinese: true }));
    const commit = commitAll(dir, 'beta 2');
    const installerSource = path.join(
      dir,
      'target',
      'release',
      'bundle',
      'nsis',
      `MyPikPak_${beta2}_x64-setup.exe`
    );
    mkdirSync(path.dirname(installerSource), { recursive: true });
    writeFileSync(installerSource, 'release installer bytes', 'utf8');
    const res = runCli('prepare-artifacts', dir, {
      RELEASE_CHANNEL: 'beta',
      RELEASE_NO_P1: 'true',
      RELEASE_VISUAL_EVIDENCE: 'true',
      RELEASE_EXPECTED_COMMIT: commit,
    });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.ok(beta1 !== beta2);
    const paths = releasePaths(dir, {
      version: beta2,
      installerName: `MyPikPak_${beta2}_x64-setup.exe`,
    });
    const sha = sha256File(paths.installerPath);
    assert.equal(readFileSync(paths.checksumsPath, 'utf8').trim(), `${sha} *v${beta2}/MyPikPak_${beta2}_x64-setup.exe`);
    assert.match(readFileSync(paths.notesPath, 'utf8'), /### Live checks/);
    assert.match(readFileSync(paths.notesPath, 'utf8'), /### 待实测清单/);
    const metadata = JSON.parse(readFileSync(paths.metadataPath, 'utf8'));
    assert.equal(metadata.sha256, sha);
    assert.equal(metadata.commit, commit);
    assert.equal(metadata.channel, 'beta');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
