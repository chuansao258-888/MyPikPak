#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  assertVersionNotReused,
  compareReleaseVersions,
  parseCargoWorkspaceVersion,
  parseReleaseVersion,
  validateChangelog,
  validateVersionState,
} from '../tools/ci/release-policy.mjs';

const VERSION_FILES = [
  'Cargo.toml',
  'Cargo.lock',
  'crates/desktop/tauri.conf.json',
  'ui/package.json',
  'ui/package-lock.json',
];

function fail(message) {
  throw new Error(message);
}

function mapLines(text, fn) {
  const parts = text.split(/(\r?\n)/);
  for (let i = 0; i < parts.length; i += 2) parts[i] = fn(parts[i]);
  return parts.join('');
}

export function setCargoTomlVersion(text, version) {
  let inSection = false;
  let replaced = false;
  const output = mapLines(text, (line) => {
    const trimmed = line.trim();
    if (trimmed.startsWith('[')) {
      inSection = trimmed === '[workspace.package]';
      return line;
    }
    if (inSection && /^\s*version\s*=/.test(line)) {
      replaced = true;
      return line.replace(/^(\s*version\s*=\s*")[^"]*(".*)$/, `$1${version}$2`);
    }
    return line;
  });
  if (!replaced) fail('Cargo.toml has no [workspace.package] version');
  return output;
}

export function setCargoLockVersion(text, version) {
  let inPackage = false;
  let packageName = null;
  let replaced = 0;
  const output = mapLines(text, (line) => {
    const trimmed = line.trim();
    if (trimmed === '[[package]]') {
      inPackage = true;
      packageName = null;
      return line;
    }
    if (inPackage && trimmed.startsWith('[') && trimmed !== '[[package]]') {
      inPackage = false;
      packageName = null;
      return line;
    }
    if (!inPackage) return line;
    const nameMatch = /^\s*name\s*=\s*"([^"]+)"\s*$/.exec(line);
    if (nameMatch) {
      packageName = nameMatch[1];
      return line;
    }
    if (/^mypikpak(?:-|$)/.test(packageName || '') && /^\s*version\s*=/.test(line)) {
      replaced += 1;
      return line.replace(/^(\s*version\s*=\s*")[^"]*(".*)$/, `$1${version}$2`);
    }
    return line;
  });
  if (replaced === 0) fail('Cargo.lock has no mypikpak workspace package versions');
  return output;
}

export function setJsonTopVersion(text, version, label) {
  let replaced = false;
  const output = text.replace(/^(\s*"version"\s*:\s*")[^"]*(")/m, (match, before, after) => {
    replaced = true;
    return `${before}${version}${after}`;
  });
  if (!replaced) fail(`${label} has no "version" field`);
  return output;
}

export function setPackageLockVersion(text, version) {
  let count = 0;
  const output = text.replace(/^(\s*"version"\s*:\s*")[^"]*(")/gm, (match, before, after) => {
    count += 1;
    return count <= 2 ? `${before}${version}${after}` : match;
  });
  if (count < 2) fail('ui/package-lock.json must have root and packages[""] version fields');
  return output;
}

function changelogPlaceholder(version, date, isBeta, chinese) {
  if (chinese) {
    const lines = [
      `## [${version}] - ${date}`,
      '',
      '### 变更',
      '',
      '- 待补充：记录本次发布的变更。',
    ];
    if (isBeta) {
      lines.push('', '### 待实测清单', '', '1. 待实测：在真实账号上验证本次改动的行为并反馈结果。');
    }
    return lines;
  }
  const lines = [
    `## [${version}] - ${date}`,
    '',
    '### Changed',
    '',
    '- TODO: describe the changes in this release.',
  ];
  if (isBeta) {
    lines.push('', '### Live checks', '', '1. TODO: verify the changed behaviour on a real account and report the result.');
  }
  return lines;
}

export function insertChangelogSection(markdown, version, date, { chinese = false } = {}) {
  const parsed = parseReleaseVersion(version);
  const unreleased = chinese ? '## [未发布]' : '## [Unreleased]';
  const text = String(markdown);
  // Notes written before the bump are kept; a second section would hide them.
  if (text.split(/\r?\n/).some((line) => line.startsWith(`## [${version}]`))) return text;
  const eol = text.includes('\r\n') ? '\r\n' : '\n';
  const lines = text.split(/\r?\n/);
  const index = lines.findIndex((line) => line.trim() === unreleased);
  if (index < 0) fail(`changelog has no "${unreleased}" section`);
  let next = index + 1;
  while (next < lines.length && lines[next].trim() === '') next += 1;
  const section = changelogPlaceholder(version, date, parsed.isBeta, chinese);
  const result = [...lines.slice(0, index + 1), '', ...section, ''];
  if (next < lines.length) result.push(...lines.slice(next));
  return result.join(eol);
}

function readText(root, relative) {
  const full = path.join(root, relative);
  try {
    return fs.readFileSync(full, 'utf8');
  } catch (err) {
    fail(`cannot read ${relative}: ${err.message}`);
  }
}

function gitTags(root) {
  const result = spawnSync('git', ['-C', root, 'tag', '--list'], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  if (result.error) fail(`git tag could not start: ${result.error.message}`);
  if (result.status !== 0) fail(`git tag failed: ${(result.stderr || '').trim()}`);
  return result.stdout
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

export function bumpVersion({ root, version, date = new Date().toISOString().slice(0, 10), tags = null }) {
  const parsed = parseReleaseVersion(version);
  const cargoToml = readText(root, 'Cargo.toml');
  const current = parseCargoWorkspaceVersion(cargoToml);
  if (compareReleaseVersions(parsed, parseReleaseVersion(current)) <= 0) {
    fail(`version ${version} must be greater than the current version ${current}`);
  }
  assertVersionNotReused({ version, tags: tags ?? gitTags(root) });

  const cargoLock = readText(root, 'Cargo.lock');
  const tauriConf = readText(root, 'crates/desktop/tauri.conf.json');
  const uiPackage = readText(root, 'ui/package.json');
  const packageLock = readText(root, 'ui/package-lock.json');
  const enChangelog = readText(root, 'CHANGELOG.md');
  const zhChangelog = readText(root, 'CHANGELOG.zh-CN.md');

  const next = {
    'Cargo.toml': setCargoTomlVersion(cargoToml, version),
    'Cargo.lock': setCargoLockVersion(cargoLock, version),
    'crates/desktop/tauri.conf.json': setJsonTopVersion(tauriConf, version, 'crates/desktop/tauri.conf.json'),
    'ui/package.json': setJsonTopVersion(uiPackage, version, 'ui/package.json'),
    'ui/package-lock.json': setPackageLockVersion(packageLock, version),
    'CHANGELOG.md': insertChangelogSection(enChangelog, version, date),
    'CHANGELOG.zh-CN.md': insertChangelogSection(zhChangelog, version, date, { chinese: true }),
  };

  const channel = parsed.isBeta ? 'beta' : 'stable';
  validateVersionState({
    version,
    channel,
    cargoToml: next['Cargo.toml'],
    tauriConfText: next['crates/desktop/tauri.conf.json'],
    uiPackageText: next['ui/package.json'],
    cargoLockText: next['Cargo.lock'],
    packageLockText: next['ui/package-lock.json'],
  });
  validateChangelog({
    version,
    channel,
    enMarkdown: next['CHANGELOG.md'],
    zhMarkdown: next['CHANGELOG.zh-CN.md'],
    allowTemplate: true,
  });

  for (const relative of [...VERSION_FILES, 'CHANGELOG.md', 'CHANGELOG.zh-CN.md']) {
    fs.writeFileSync(path.join(root, relative), next[relative], 'utf8');
  }
  return { from: current, version, files: Object.keys(next) };
}

function parseArgs(argv) {
  let version = '';
  let root = process.cwd();
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--root') {
      const value = argv[i + 1];
      if (!value) fail('--root requires a directory');
      root = path.resolve(value);
      i += 1;
    } else if (arg.startsWith('-')) {
      fail(`unknown option ${arg}`);
    } else if (!version) {
      version = arg;
    } else {
      fail(`unexpected argument ${arg}`);
    }
  }
  if (!version) fail('usage: node scripts/bump-version.mjs <version> [--root <dir>]');
  return { version, root };
}

const isMain = process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));
if (isMain) {
  try {
    const { version, root } = parseArgs(process.argv.slice(2));
    const result = bumpVersion({ root, version });
    console.log(`BUMP OK ${result.from} -> ${result.version}`);
  } catch (err) {
    console.error(`BUMP FAIL: ${err.message}`);
    process.exitCode = 1;
  }
}
