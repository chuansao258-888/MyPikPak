#!/usr/bin/env node
import { lstatSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
const dir = path.dirname(fileURLToPath(import.meta.url));
const cwd = process.cwd();
const fail = (m) => { console.error(`INTEGRITY FAIL: ${m}`); process.exit(1); };
const git = (a) => spawnSync('git', ['-C', cwd, ...a], { encoding: 'utf8' });
const lf = (s) => s.replace(/\r\n/g, '\n');
const argv = process.argv.slice(2);
if (argv.length && (argv[0] !== '--entry' || argv.length !== 2 || !path.isAbsolute(argv[1]))) fail('usage: check-integrity.mjs [--entry ABS]');
const entry = argv.length ? argv[1] : path.join(dir, 'hook.mjs');
try {
  const cfg = git(['config', '--get', 'core.hooksPath']);
  if (cfg.error) fail(`git config failed: ${cfg.error.message}`);
  if (cfg.status === 0 && cfg.stdout.trim()) fail(`custom hooks redirect (core.hooksPath): ${cfg.stdout.trim()}`);
  if (![0, 1].includes(cfg.status)) fail(`git config failed (${cfg.status}): ${(cfg.stderr || '').trim()}`);
  const rp = git(['rev-parse', '--git-path', 'hooks']);
  if (rp.error || rp.status !== 0 || !rp.stdout.trim()) fail(`cannot resolve effective hooks path: ${(rp.stderr || rp.error?.message || 'git failed').trim()}`);
  const hooks = path.resolve(cwd, rp.stdout.trim());
  const tpl = path.join(dir, '..', 'hooks');
  for (const name of ['pre-commit', 'commit-msg', 'pre-merge-commit']) {
    const file = path.join(hooks, name);
    let st;
    try { st = lstatSync(file); } catch { fail(`missing hook: ${file} (fix: run tools/install-agent-hooks.ps1)`); }
    if (st.isSymbolicLink()) fail(`redirected hook: ${file}`);
    if (!st.isFile()) fail(`hook is not a file: ${file}`);
    if (process.platform !== 'win32' && !(st.mode & 0o111)) fail(`hook is not executable: ${file}`);
    if (lf(readFileSync(file, 'utf8')) !== lf(readFileSync(path.join(tpl, name), 'utf8'))) fail(`hook content differs from template: ${file}`);
  }
  const res = spawnSync(process.execPath, [path.join(dir, 'install.mjs'), '--check', '--entry', entry], { cwd, encoding: 'utf8' });
  if (res.error || res.status !== 0) {
    const d = (res.stderr || res.stdout || res.error?.message || '').trim();
    fail(`agent hooks check failed${d ? `: ${d}` : ''} (fix: node tools/guards/agent/install.mjs --install)`);
  }
  console.log('INTEGRITY OK: git hooks and agent hooks verified');
} catch (err) { fail(err.message); }
