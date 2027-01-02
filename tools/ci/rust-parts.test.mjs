import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  argsForPart,
  packagesForPart,
  RUST_PART_JOB_NAMES,
  RUST_PART_NAMES,
  RUST_PARTS,
} from './rust-parts.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..', '..');
const SCRIPT = path.join(HERE, 'rust-parts.mjs');

function workspaceMemberPackages() {
  const cargoToml = readFileSync(path.join(ROOT, 'Cargo.toml'), 'utf8');
  const match = /\[workspace\][\s\S]*?members\s*=\s*\[([^\]]+)\]/.exec(cargoToml);
  assert.ok(match, 'Cargo.toml must define [workspace] members');
  const dirs = [...match[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(dirs.length > 0, 'workspace members must not be empty');
  return dirs.map((dir) => {
    const memberToml = readFileSync(path.join(ROOT, dir, 'Cargo.toml'), 'utf8');
    const nameMatch = /^name\s*=\s*"([^"]+)"/m.exec(memberToml);
    assert.ok(nameMatch, `${dir}/Cargo.toml must declare package name`);
    return nameMatch[1];
  });
}

function gatesWorkspaceDependencies(cargoToml) {
  return [...cargoToml.matchAll(/^\s*(mypikpak-[a-z0-9-]+)(?:\.workspace)?\s*=/gm)]
    .map((match) => match[1])
    .filter((name) => name !== 'mypikpak-gates');
}

test('CSP-02 every workspace member stands in exactly one Rust part', () => {
  const members = workspaceMemberPackages();
  const counts = new Map();
  for (const part of RUST_PART_NAMES) {
    const pkgs = packagesForPart(part);
    assert.ok(pkgs.length > 0, `part ${part} must not be empty`);
    for (const pkg of pkgs) {
      counts.set(pkg, (counts.get(pkg) ?? 0) + 1);
    }
  }
  for (const member of members) {
    assert.equal(counts.get(member), 1, `member ${member} must appear in exactly one part`);
  }
  for (const [pkg, count] of counts.entries()) {
    assert.ok(members.includes(pkg), `unknown package ${pkg} in RUST_PARTS`);
    assert.equal(count, 1, `package ${pkg} duplicated across parts`);
  }
  assert.deepEqual(RUST_PART_JOB_NAMES, RUST_PART_NAMES.map((p) => `Rust tests ${p}`));
});

test('CSP-03 mypikpak-desktop is in a Rust part', () => {
  const owner = Object.entries(RUST_PARTS).find(([, pkgs]) => pkgs.includes('mypikpak-desktop'));
  assert.ok(owner, 'mypikpak-desktop must be assigned to a Rust part');
  assert.equal(owner[0], 'desktop');
});

test('CSP-03 mypikpak-gates is in the desktop Rust part and depends on no workspace crate', () => {
  const owner = Object.entries(RUST_PARTS).find(([, pkgs]) => pkgs.includes('mypikpak-gates'));
  assert.ok(owner, 'mypikpak-gates must be assigned to a Rust part');
  assert.equal(owner[0], 'desktop');
  const cargoToml = readFileSync(path.join(ROOT, 'crates/gates/Cargo.toml'), 'utf8');
  assert.deepEqual(
    gatesWorkspaceDependencies(cargoToml),
    [],
    'mypikpak-gates must depend on no crate of the workspace'
  );
  const planted = `${cargoToml}\n[dependencies]\nmypikpak-core = { path = "../core" }\n`;
  assert.deepEqual(
    gatesWorkspaceDependencies(planted),
    ['mypikpak-core'],
    'a planted workspace dependency of mypikpak-gates is refused'
  );
});

test('CSP-02 argsForPart and CLI reject unknown or empty parts', () => {
  assert.deepEqual(argsForPart('core'), ['-p', 'mypikpak-core']);
  assert.deepEqual(argsForPart('desktop'), ['-p', 'mypikpak-desktop', '-p', 'mypikpak-gates']);
  assert.throws(() => argsForPart('unknown'), /unknown Rust part/);
  assert.throws(() => argsForPart(''), /unknown Rust part/);

  const ok = spawnSync(process.execPath, [SCRIPT, 'args', 'provider'], { encoding: 'utf8' });
  assert.equal(ok.status, 0);
  assert.match(ok.stdout.trim(), /-p mypikpak-provider-pikpak/);
  assert.match(ok.stdout.trim(), /-p mypikpak-probe/);

  const bad = spawnSync(process.execPath, [SCRIPT, 'args', 'nope'], { encoding: 'utf8' });
  assert.notEqual(bad.status, 0);
  assert.match(bad.stderr, /unknown Rust part/);

  const missing = spawnSync(process.execPath, [SCRIPT, 'args'], { encoding: 'utf8' });
  assert.notEqual(missing.status, 0);

  const list = spawnSync(process.execPath, [SCRIPT, 'list'], { encoding: 'utf8' });
  assert.equal(list.status, 0);
  assert.deepEqual(JSON.parse(list.stdout), RUST_PART_NAMES);
});
