import { test } from 'node:test';
import assert from 'node:assert/strict';
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const guard = path.dirname(fileURLToPath(import.meta.url));
const hookNames = ['pre-commit', 'commit-msg', 'pre-merge-commit'];
const script = path.join(guard, 'agent', 'check-integrity.mjs');
const templates = path.join(guard, 'hooks');
const stub = "import {isAbsolute} from 'node:path';const a=process.argv.slice(2),i=a.indexOf('--entry');if(process.env.STUB_FAIL){console.error('stub installer failed');process.exit(1)}if(a[0]!=='--check'||!isAbsolute(a[i+1]||'')){console.error('bad args');process.exit(2)}if(process.env.EXPECT_ENTRY&&a[i+1]!==process.env.EXPECT_ENTRY){console.error('entry mismatch');process.exit(3)}";

function fixture(t) {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'ah4-integrity-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const cfg = path.join(dir, 'empty-gitconfig');
  writeFileSync(cfg, '');
  const env = {};
  for (const [k, v] of Object.entries(process.env)) if (!/^GIT_/i.test(k) && k !== 'NODE_TEST_CONTEXT') env[k] = v;
  Object.assign(env, { GIT_CONFIG_NOSYSTEM: '1', GIT_CONFIG_GLOBAL: cfg });
  const git = (args) => spawnSync('git', ['-C', dir, ...args], { env, encoding: 'utf8' });
  assert.equal(git(['init', '-q']).status, 0);
  const agent = path.join(dir, 'tools', 'guards', 'agent');
  const tpl = path.join(dir, 'tools', 'guards', 'hooks');
  mkdirSync(agent, { recursive: true });
  mkdirSync(tpl, { recursive: true });
  copyFileSync(script, path.join(agent, 'check-integrity.mjs'));
  for (const n of hookNames) copyFileSync(path.join(templates, n), path.join(tpl, n));
  writeFileSync(path.join(agent, 'install.mjs'), stub);
  const hp = git(['rev-parse', '--git-path', 'hooks']);
  assert.equal(hp.status, 0, hp.stderr);
  const hooks = path.resolve(dir, hp.stdout.trim());
  mkdirSync(hooks, { recursive: true });
  const installHooks = () => {
    for (const n of hookNames) {
      const dst = path.join(hooks, n);
      copyFileSync(path.join(tpl, n), dst);
      if (process.platform !== 'win32') chmodSync(dst, 0o755);
    }
  };
  installHooks();
  const check = (args = [], extra = {}) => spawnSync(process.execPath, [path.join(agent, 'check-integrity.mjs'), ...args], { cwd: dir, env: { ...env, ...extra }, encoding: 'utf8' });
  return { dir, git, hooks, installHooks, check, agent };
}

function expectFail(f, re, extra, args = []) {
  const r = f.check(args, extra);
  assert.equal(r.status, 1, r.stderr + r.stdout);
  assert.match(r.stderr, re);
}

test('AH4 integrity tmp fixture positive', (t) => {
  const f = fixture(t);
  const r = f.check([], { EXPECT_ENTRY: path.join(f.agent, 'hook.mjs') });
  assert.equal(r.status, 0, r.stderr + r.stdout);
  assert.match(r.stdout, /INTEGRITY OK/);
});

test('AH4 integrity tmp fixture negative hooks', (t) => {
  const f = fixture(t);
  const extra = { EXPECT_ENTRY: path.join(f.agent, 'hook.mjs') };
  rmSync(path.join(f.hooks, 'pre-commit'));
  expectFail(f, /missing hook/, extra);
  f.installHooks();
  writeFileSync(path.join(f.hooks, 'commit-msg'), '#!/bin/sh\nexit 0\n');
  expectFail(f, /content differs/, extra);
  f.installHooks();
  if (process.platform !== 'win32') {
    chmodSync(path.join(f.hooks, 'pre-merge-commit'), 0o644);
    expectFail(f, /not executable/, extra);
    f.installHooks();
  }
  assert.equal(f.git(['config', 'core.hooksPath', 'elsewhere']).status, 0);
  expectFail(f, /custom hooks redirect/, extra);
});

test('AH4 integrity tmp fixture entry and installer', (t) => {
  const f = fixture(t);
  expectFail(f, /agent hooks check failed/, { EXPECT_ENTRY: path.join(f.agent, 'hook.mjs'), STUB_FAIL: '1' });
  const custom = path.join(f.dir, 'snapshot-hook.mjs');
  let r = f.check(['--entry', custom], { EXPECT_ENTRY: custom });
  assert.equal(r.status, 0, r.stderr);
  r = f.check(['--entry', 'relative.mjs'], { EXPECT_ENTRY: custom });
  assert.notEqual(r.status, 0);
});
