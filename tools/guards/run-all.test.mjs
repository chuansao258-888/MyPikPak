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

// Fixture repos must never inherit a caller's git hook variables (GIT_DIR, GIT_INDEX_FILE, ...):
// run from a hook they would write to the real repository (2026-12-17 incident).
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];
delete process.env.CI;
delete process.env.GITHUB_ACTIONS;
delete process.env.MYPIKPAK_HEAVY_PS1;

const here = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(here, '..', '..');
const runner = path.join(here, 'run-all.mjs');

function writeFixtureFile(root, rel, content) {
  const full = path.join(root, rel);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content, 'utf8');
}

function runGit(dir, ...args) {
  return spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8' });
}

function stubGateContent(name) {
  return [
    "import { appendFileSync } from 'node:fs';",
    'const log = process.env.GATE_TEST_LOG;',
    'if (log) appendFileSync(log, JSON.stringify({ gate: ' +
      JSON.stringify(name) +
      ', argv: process.argv.slice(2) }) + "\\n");',
    'process.exit(0);',
    '',
  ].join('\n');
}

function writeStubGates(dir) {
  for (const name of [
    'range.mjs',
    'eslint-gate.mjs',
    'cpd-diff.mjs',
    'reuse.mjs',
    'reuse-catalog.mjs',
  ]) {
    writeFixtureFile(dir, `tools/guards/${name}`, stubGateContent(name));
  }
  writeFixtureFile(dir, 'ui/node_modules/vitest/vitest.mjs', stubGateContent('vitest'));
}

function heavyStub(tag) {
  return [
    '$log = $env:GATE_TEST_LOG',
    `if ($log) { Add-Content -Path $log -Value ("${tag} " + ($args -join " ")) }`,
    'exit 0',
    '',
  ].join('\r\n');
}

function initFixtureRepo(dir, { trackLocal = false } = {}) {
  writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
  writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
  writeStubGates(dir);
  writeFixtureFile(dir, 'tools/guards/foundation-gate.mjs', stubGateContent('foundation-gate.mjs'));
  writeFixtureFile(dir, 'tools/guards/run-all.mjs', readFileSync(runner, 'utf8'));
  writeFixtureFile(dir, 'crates/desktop/tests/backend_foundation.rs', 'fn placeholder() {}\n');
  writeFixtureFile(dir, 'crates/desktop/tests/ipc_permissions.rs', 'fn placeholder() {}\n');
  writeFixtureFile(dir, 'crates/desktop/tests/clippy_gate_fixtures.rs', 'fn placeholder() {}\n');
  writeFixtureFile(
    dir,
    'crates/storage-sqlite/tests/migrations_append_only.rs',
    'fn placeholder() {}\n'
  );
  if (!trackLocal) writeFixtureFile(dir, '.gitignore', '.local/\n');
  assert.equal(runGit(dir, 'init', '-q', '-b', 'master').status, 0);
  assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
  assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
  assert.equal(runGit(dir, 'config', 'core.autocrlf', 'false').status, 0);
  assert.equal(runGit(dir, 'config', 'commit.gpgsign', 'false').status, 0);
  assert.equal(runGit(dir, 'add', '-A').status, 0);
  const commit = runGit(dir, 'commit', '-q', '-m', 'init');
  assert.equal(commit.status, 0, commit.stdout + commit.stderr);
}

function runMerge(cwd, extraEnv = {}) {
  return spawnSync(process.execPath, [path.join(cwd, 'tools/guards/run-all.mjs'), '--merge'], {
    cwd,
    encoding: 'utf8',
    env: { ...process.env, ...extraEnv },
  });
}

test('run_all_merge_uses_heavy_ps1_from_env_override', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'run-all-heavy-env-'));
  const other = mkdtempSync(path.join(tmpdir(), 'run-all-heavy-override-'));
  try {
    initFixtureRepo(dir);
    const defaultLog = path.join(dir, 'default.log');
    const overrideLog = path.join(dir, 'override.log');
    writeFixtureFile(dir, '.local/tools/heavy.ps1', heavyStub('default'));
    writeFixtureFile(other, 'heavy.ps1', heavyStub('override'));
    const res = runMerge(dir, {
      GATE_TEST_LOG: defaultLog,
      MYPIKPAK_HEAVY_PS1: path.join(other, 'heavy.ps1'),
      OVERRIDE_LOG: overrideLog,
    });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const envLog = path.join(dir, 'default.log');
    // The default stub writes to GATE_TEST_LOG; the override stub writes to the same
    // log but with its own tag, proving which heavy.ps1 was invoked.
    assert.match(readFileSync(envLog, 'utf8'), /^override /m);
    assert.doesNotMatch(readFileSync(envLog, 'utf8'), /^default /m);
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(other, { recursive: true, force: true });
  }
});

test('run_all_merge_derives_heavy_ps1_from_main_checkout_for_worktrees', () => {
  const main = mkdtempSync(path.join(tmpdir(), 'run-all-heavy-main-'));
  const worktree = path.join(mkdtempSync(path.join(tmpdir(), 'run-all-heavy-wt-')), 'lane');
  try {
    initFixtureRepo(main);
    const add = runGit(main, 'worktree', 'add', '-q', '-b', 'lane', worktree);
    assert.equal(add.status, 0, add.stdout + add.stderr);
    const logPath = path.join(main, 'heavy.log');
    // heavy.ps1 exists only in the main checkout, never in the worktree.
    writeFixtureFile(main, '.local/tools/heavy.ps1', heavyStub('main'));
    const res = runMerge(worktree, { GATE_TEST_LOG: logPath });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(readFileSync(logPath, 'utf8'), /^main /m);
  } finally {
    rmSync(main, { recursive: true, force: true });
    rmSync(path.dirname(worktree), { recursive: true, force: true });
  }
});

test('run_all_merge_runs_release_cfg_clippy_gate', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'run-all-release-cfg-'));
  try {
    initFixtureRepo(dir);
    writeFixtureFile(dir, '.local/tools/heavy.ps1', heavyStub('main'));
    const logPath = path.join(dir, 'heavy.log');
    const res = runMerge(dir, { GATE_TEST_LOG: logPath });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const log = readFileSync(logPath, 'utf8');
    assert.match(
      log,
      /^main cmd \/c cargo clippy -p mypikpak-desktop --lib --config profile\.dev\.debug-assertions=false -- -D warnings$/m
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_merge_missing_heavy_ps1_fails_with_fix_line', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'run-all-heavy-missing-'));
  try {
    initFixtureRepo(dir);
    const res = runMerge(dir, { GATE_TEST_LOG: path.join(dir, 'missing.log') });
    assert.equal(res.status, 1, res.stdout + res.stderr);
    const out = res.stdout + res.stderr;
    assert.match(out, /GATE FAIL: (?:backend_foundation|clippy) gate needs heavy\.ps1 at /);
    assert.match(out, /fix: restore .*heavy\.ps1 or set MYPIKPAK_HEAVY_PS1/);
    assert.match(out, /GATE FAIL: run-all failed/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

function scanMachinePaths(entries) {
  const machine = /(?:C:\\Users\\|C:\/Users\/|\/c\/Users\/)/i;
  const findings = [];
  for (const { file, content } of entries) {
    const lines = content.split(/\r?\n/);
    for (let i = 0; i < lines.length; i += 1) {
      if (machine.test(lines[i])) findings.push(`${file}:${i + 1}`);
    }
  }
  return findings;
}

test('sec01_no_machine_paths_in_tracked_tools_or_crates', () => {
  const list = spawnSync('git', ['-C', repoRoot, 'ls-files', '-z', '--', 'tools', 'crates'], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  assert.equal(list.status, 0, list.stderr);
  const files = list.stdout.split('\0').filter(Boolean);
  assert.ok(files.includes('tools/guards/run-all.mjs'), 'tracked scan must include run-all.mjs');
  assert.ok(
    files.includes('crates/desktop/src/lib.rs'),
    'tracked scan must include crates/desktop/src/lib.rs'
  );
  const entries = files.map((file) => ({
    file,
    content: readFileSync(path.join(repoRoot, file), 'utf8'),
  }));
  assert.deepEqual(scanMachinePaths(entries), []);
  // Seeded violation: a machine path in a tracked file must be reported.
  assert.deepEqual(
    scanMachinePaths([
      { file: 'tools/demo/leak.mjs', content: 'const root = "C:' + '/Users/example/Private";\n' },
      { file: 'crates/demo/src/lib.rs', content: '// C:\\Users\\example\\Private\n' },
    ]),
    ['tools/demo/leak.mjs:1', 'crates/demo/src/lib.rs:1']
  );
});
