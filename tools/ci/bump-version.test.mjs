import test from 'node:test';
import assert from 'node:assert/strict';
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  parseCargoWorkspaceVersion,
  parseReleaseVersion,
  validateChangelog,
  validateVersionState,
} from './release-policy.mjs';
import { bumpVersion, insertChangelogSection } from '../../scripts/bump-version.mjs';

for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const files = [
  'Cargo.toml',
  'Cargo.lock',
  'crates/desktop/tauri.conf.json',
  'ui/package.json',
  'ui/package-lock.json',
  'CHANGELOG.md',
  'CHANGELOG.zh-CN.md',
];

function makeVersionFixture() {
  const dir = mkdtempSync(path.join(tmpdir(), 'bump-version-'));
  for (const relative of files) {
    const full = path.join(dir, relative);
    mkdirSync(path.dirname(full), { recursive: true });
    copyFileSync(path.join(root, relative), full);
    // Right after a release the change log has no open section yet; a bump needs one.
    if (!relative.startsWith('CHANGELOG')) continue;
    const text = readFileSync(full, 'utf8');
    const open = relative.includes('zh-CN') ? '## [未发布]' : '## [Unreleased]';
    if (!text.includes(open)) writeFileSync(full, text.replace(/^## \[/m, `${open}\n\n## [`));
  }
  return dir;
}

function nextVersionOf(current) {
  const parsed = parseReleaseVersion(current);
  if (parsed.isBeta) return `${parsed.core}-beta.${parsed.betaNumber + 1}`;
  return `${parsed.major}.${parsed.minor}.${parsed.patch + 1}`;
}

test('CIR-08 bump round-trip updates five sources and changelogs', () => {
  const dir = makeVersionFixture();
  try {
    const current = parseCargoWorkspaceVersion(readFileSync(path.join(dir, 'Cargo.toml'), 'utf8'));
    const next = nextVersionOf(current);
    const result = bumpVersion({
      root: dir,
      version: next,
      date: '2026-12-19',
      tags: [`v${current}`],
    });
    assert.equal(result.from, current);
    assert.deepEqual(result.files.sort(), [...files].sort());

    const read = (relative) => readFileSync(path.join(dir, relative), 'utf8');
    const channel = parseReleaseVersion(next).isBeta ? 'beta' : 'stable';
    validateVersionState({
      version: next,
      channel,
      cargoToml: read('Cargo.toml'),
      tauriConfText: read('crates/desktop/tauri.conf.json'),
      uiPackageText: read('ui/package.json'),
      cargoLockText: read('Cargo.lock'),
      packageLockText: read('ui/package-lock.json'),
    });
    assert.equal(parseCargoWorkspaceVersion(read('Cargo.toml')), next);
    assert.ok(read('Cargo.lock').replace(/\r\n/g, '\n').includes(`name = "mypikpak-core"\nversion = "${next}"`));
    assert.ok(read('crates/desktop/tauri.conf.json').includes(`"version": "${next}"`));
    assert.ok(read('ui/package.json').includes(`"version": "${next}"`));
    const lock = JSON.parse(read('ui/package-lock.json'));
    assert.equal(lock.version, next);
    assert.equal(lock.packages[''].version, next);

    for (const [file, heading] of [
      ['CHANGELOG.md', 'Live checks'],
      ['CHANGELOG.zh-CN.md', '待实测清单'],
    ]) {
      const text = read(file);
      assert.ok(text.includes(`## [${next}] - 2026-12-19`), file);
      if (channel === 'beta') {
        assert.ok(text.includes(`### ${heading}`), file);
        const section = text.slice(text.indexOf(`## [${next}]`), text.indexOf(`## [${current}]`));
        assert.match(section, /^\s*(?:\d+[.)]|[-*])\s+\S/m, `${file} placeholder has a list item`);
      }
    }
    const written = { version: next, channel, enMarkdown: read('CHANGELOG.md'), zhMarkdown: read('CHANGELOG.zh-CN.md') };
    const notes = validateChangelog({ ...written, allowTemplate: true });
    assert.ok(notes.en.length > 0);
    assert.throws(() => validateChangelog(written), /still has a template line/, 'an unedited template cannot be released');
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('CIR-08 keeps notes that were written before the bump', () => {
  const text = '# Changelog\n\n## [Unreleased]\n\n## [0.12.0-beta.9] - 2026-12-20\n\n### Changed\n\n- Written by hand.\n';
  assert.equal(insertChangelogSection(text, '0.12.0-beta.9', '2026-12-21'), text);
  assert.match(insertChangelogSection(text, '0.12.0-beta.10', '2026-12-21'), /## \[0\.12\.0-beta\.10\][\s\S]*TODO[\s\S]*## \[0\.12\.0-beta\.9\]/);
});

test('CIR-08 refuses downgrade or reused version', () => {
  const dir = makeVersionFixture();
  try {
    const current = parseCargoWorkspaceVersion(readFileSync(path.join(dir, 'Cargo.toml'), 'utf8'));
    const next = nextVersionOf(current);
    const before = readFileSync(path.join(dir, 'Cargo.toml'), 'utf8');
    assert.throws(
      () => bumpVersion({ root: dir, version: '0.0.1', tags: [`v${current}`] }),
      /must be greater than the current version/
    );
    assert.throws(
      () => bumpVersion({ root: dir, version: next, tags: [`v${current}`, `v${next}`] }),
      /already tagged|versions are never reused/
    );
    assert.equal(readFileSync(path.join(dir, 'Cargo.toml'), 'utf8'), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
