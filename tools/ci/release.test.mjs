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
  releasePaths,
  sha256File,
} from './release.mjs';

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
  });
  const notes = validateChangelog({
    version,
    channel: 'beta',
    enMarkdown: changelog(version),
    zhMarkdown: changelog(version, { chinese: true }),
  });
  assert.match(notes.body, /^\*\*Pre-release\.\*\*/);
  assert.match(notes.body, /\n\n---\n\n\*\*预发布版。\*\*/);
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
      }),
    /Cargo\.lock package mypikpak-core has version/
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
  assert.match(yaml, /node tools\/guards\/run-all\.mjs --merge --base \$env:RELEASE_BASE/);
  assert.doesNotMatch(yaml, /scripts\/build-release\.ps1/);
  assert.match(yaml, /evidence\.mjs verify/);
  assert.match(yaml, /tools\/check-release-fake\.ps1/);
  assert.match(yaml, /node tools\/ci\/release\.mjs preflight/);
  assert.match(yaml, /node tools\/ci\/release\.mjs prepare-artifacts/);
  assert.match(yaml, /node tools\/ci\/release\.mjs publish/);
  assert.match(yaml, /actions\/upload-artifact@v4/);
  assert.match(yaml, /actions\/download-artifact@v4/);
  for (const block of readRunBlocks(yaml)) {
    assert.doesNotMatch(block, /\$\{\{/, 'untrusted expressions must not be interpolated into run scripts');
  }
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
