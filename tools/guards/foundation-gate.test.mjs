import test from 'node:test';
import assert from 'node:assert/strict';
import {
  chmodSync,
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

const here = path.dirname(fileURLToPath(import.meta.url));
const gate = path.join(here, 'foundation-gate.mjs');

function writeFixtureFile(dir, rel, content) {
  const full = path.join(dir, rel);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content);
}

function makeFixture(files, baseline) {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-'));
  for (const [rel, content] of Object.entries(files)) {
    writeFixtureFile(dir, rel, content);
  }
  if (baseline !== undefined) {
    writeFixtureFile(
      dir,
      'tools/guards/backend-baseline.json',
      `${JSON.stringify(baseline, null, 2)}\n`
    );
  }
  return dir;
}

function runGate(dir, ...args) {
  return spawnSync(process.execPath, [gate, ...args], {
    cwd: dir,
    encoding: 'utf8',
  });
}

function runGit(dir, ...args) {
  return spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8' });
}

test('gate_fails_on_increase', () => {
  const dir = makeFixture(
    {
      'crates/core/src/a.rs': 'fn a() { println!("one"); println!("two"); }\n',
    },
    { 'BE-R6': { 'crates/core/src/a.rs': 1 } }
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL BE-R6 crates\/core\/src\/a\.rs: baseline 1 → now 2/
    );
    assert.match(res.stdout, /println!\("one"\)/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('gate_fails_on_new_file', () => {
  const dir = makeFixture(
    {
      'crates/core/src/new.rs': 'fn n() { println!("new"); }\n',
    },
    {}
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL BE-R6 crates\/core\/src\/new\.rs: baseline 0 → now 1/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('gate_passes_and_reports_shrink', () => {
  const dir = makeFixture(
    {
      'crates/core/src/a.rs': 'fn a() { println!("one"); }\n',
    },
    { 'BE-R6': { 'crates/core/src/a.rs': 2 } }
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE SHRINK BE-R6 crates\/core\/src\/a\.rs: baseline 2 → now 1/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('shrink_never_raises', () => {
  const dir = makeFixture(
    {
      'crates/core/src/raised.rs': 'fn r() { println!("a"); println!("b"); }\n',
      'crates/core/src/lowered.rs': 'fn l() { println!("a"); }\n',
      'crates/core/src/added.rs': 'fn x() { println!("x"); }\n',
    },
    {
      'BE-R6': {
        'crates/core/src/raised.rs': 1,
        'crates/core/src/lowered.rs': 2,
      },
    }
  );
  try {
    const res = runGate(dir, '--shrink');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const baseline = JSON.parse(
      readFileSync(path.join(dir, 'tools/guards/backend-baseline.json'), 'utf8')
    );
    assert.deepEqual(baseline, {
      'BE-R6': {
        'crates/core/src/raised.rs': 1,
        'crates/core/src/lowered.rs': 1,
      },
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cfg_test_tail_ignored', () => {
  const dir = makeFixture(
    {
      'crates/core/src/a.rs': [
        'fn a() {}',
        '#[cfg(test)]',
        'mod tests {',
        '    #[test]',
        '    fn t() { println!("test only"); }',
        '}',
        '',
      ].join('\n'),
    },
    {}
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('sql_rule_skips_storage_sqlite', () => {
  const storageDir = makeFixture(
    {
      'crates/storage-sqlite/src/db.rs': 'fn q() { let _ = "SELECT * FROM t"; }\n',
    },
    {}
  );
  const coreDir = makeFixture(
    {
      'crates/core/src/db.rs': 'fn q() { let _ = "SELECT * FROM t"; }\n',
    },
    {}
  );
  try {
    const skipped = runGate(storageDir, '--check');
    assert.equal(skipped.status, 0, skipped.stdout + skipped.stderr);
    const flagged = runGate(coreDir, '--check');
    assert.equal(flagged.status, 1, flagged.stdout + flagged.stderr);
    assert.match(
      flagged.stdout,
      /GATE FAIL BE-R5 crates\/core\/src\/db\.rs: baseline 0 → now 1/
    );
  } finally {
    rmSync(storageDir, { recursive: true, force: true });
    rmSync(coreDir, { recursive: true, force: true });
  }
});

test('command_rule_scoped_to_commands', () => {
  const coreDir = makeFixture(
    {
      'crates/core/src/worker.rs': 'fn w() { spawn_blocking(move || {}); }\n',
    },
    {}
  );
  const commandDir = makeFixture(
    {
      'crates/desktop/src/commands/files.rs':
        'fn w() { spawn_blocking(move || {}); }\n',
    },
    {}
  );
  try {
    const unscoped = runGate(coreDir, '--check');
    assert.equal(unscoped.status, 0, unscoped.stdout + unscoped.stderr);
    const scoped = runGate(commandDir, '--check');
    assert.equal(scoped.status, 1, scoped.stdout + scoped.stderr);
    assert.match(
      scoped.stdout,
      /GATE FAIL BE-R3 crates\/desktop\/src\/commands\/files\.rs: baseline 0 → now 1/
    );
  } finally {
    rmSync(coreDir, { recursive: true, force: true });
    rmSync(commandDir, { recursive: true, force: true });
  }
});

test('staged_mode_reads_index', () => {
  const dir = makeFixture({}, {});
  try {
    assert.equal(runGit(dir, 'init', '-q').status, 0);
    assert.equal(
      runGit(
        dir,
        '-c',
        'user.name=test',
        '-c',
        'user.email=dev@local',
        'commit',
        '-q',
        '--allow-empty',
        '-m',
        'init'
      ).status,
      0
    );

    const rel = 'crates/core/src/a.rs';
    writeFixtureFile(dir, rel, 'fn a() {}\n');
    assert.equal(runGit(dir, 'add', rel).status, 0);

    // Unstaged worktree has a println, index is clean: staged check must pass.
    writeFixtureFile(dir, rel, 'fn a() { println!("worktree only"); }\n');
    const cleanIndex = runGate(dir, '--staged');
    assert.equal(cleanIndex.status, 0, cleanIndex.stdout + cleanIndex.stderr);

    // Stage the println, then clean the worktree: staged check must fail.
    assert.equal(runGit(dir, 'add', rel).status, 0);
    writeFixtureFile(dir, rel, 'fn a() {}\n');
    const dirtyIndex = runGate(dir, '--staged');
    assert.equal(dirtyIndex.status, 1, dirtyIndex.stdout + dirtyIndex.stderr);
    assert.match(
      dirtyIndex.stdout,
      /GATE FAIL BE-R6 crates\/core\/src\/a\.rs: baseline 0 → now 1/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

function makeUiFixture(files, uiBaseline = {}) {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-ui-'));
  for (const [rel, content] of Object.entries(files)) {
    writeFixtureFile(dir, rel, content);
  }
  writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
  writeFixtureFile(
    dir,
    'tools/guards/ui-baseline.json',
    `${JSON.stringify({ ui: uiBaseline }, null, 2)}\n`
  );
  return dir;
}

function initHookRepo(seedFiles = {}, branch = 'master') {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-hooks-'));
  writeFixtureFile(
    dir,
    'tools/guards/foundation-gate.mjs',
    readFileSync(gate, 'utf8')
  );
  writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
  writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
  for (const [rel, content] of Object.entries(seedFiles)) {
    writeFixtureFile(dir, rel, content);
  }
  assert.equal(runGit(dir, 'init', '-q').status, 0);
  if (branch !== 'master') {
    assert.equal(runGit(dir, 'checkout', '-q', '-b', branch).status, 0);
  }
  assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
  assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
  assert.equal(runGit(dir, 'config', 'core.autocrlf', 'false').status, 0);
  assert.equal(runGit(dir, 'config', 'commit.gpgsign', 'false').status, 0);
  assert.equal(runGit(dir, 'add', '.').status, 0);
  const initial = runGit(dir, 'commit', '-q', '-m', 'init');
  assert.equal(initial.status, 0, initial.stdout + initial.stderr);
  for (const name of ['pre-commit', 'commit-msg', 'pre-merge-commit']) {
    const src = readFileSync(path.join(here, 'hooks', name), 'utf8');
    const dst = path.join(dir, '.git', 'hooks', name);
    writeFileSync(dst, src);
    try {
      chmodSync(dst, 0o755);
    } catch {
      // Windows ignores the POSIX mode bit.
    }
  }
  return dir;
}

function gitCommit(dir, message) {
  return runGit(dir, 'commit', '-q', '-m', message);
}

function commitCount(dir) {
  const res = runGit(dir, 'rev-list', '--count', 'HEAD');
  return Number(res.stdout.trim());
}

test('g4_messages_name_entry_point', () => {
  const dir = makeUiFixture({
    'crates/core/src/a.rs': 'fn a() { println!("one"); }\n',
    'ui/src/features/a/a.css': '.a { z-index: 4; }\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL BE-R6 crates\/core\/src\/a\.rs: baseline 0 → now 1/);
    assert.match(res.stdout, /fix: entry point crates\/desktop\/src\/wiring\/mod\.rs diag_log/);
    assert.match(res.stdout, /GATE FAIL UI-R21 ui\/src\/features\/a\/a\.css: baseline 0 → now 1/);
    assert.match(res.stdout, /fix: entry point ui\/src\/components\/styles\/tokens\.css/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g6_string_error_ratchet', () => {
  const rustDir = makeUiFixture({
    'crates/core/src/a.rs': 'fn f() -> Result<(), String> { Err(String::new()) }\n',
  });
  const uiDir = makeUiFixture({
    'ui/src/features/a/Foo.tsx':
      'export function f(error: { code: string }) { throw new Error("x"); if (error.code === "session_changed") return; }\n',
    'ui/src/ipc/client.ts':
      'export function g(error: { code: string }) { return error.code === "session_changed"; }\n',
  });
  try {
    const rust = runGate(rustDir, '--check');
    assert.equal(rust.status, 1, rust.stdout + rust.stderr);
    assert.match(rust.stdout, /GATE FAIL BE-G6 crates\/core\/src\/a\.rs: baseline 0 → now/);
    assert.match(rust.stdout, /fix: entry points crates\/domain\/src\/error\.rs DomainError/);
    const ui = runGate(uiDir, '--check');
    assert.equal(ui.status, 1, ui.stdout + ui.stderr);
    assert.match(ui.stdout, /GATE FAIL UI-G6 ui\/src\/features\/a\/Foo\.tsx: baseline 0 → now 2/);
    assert.match(ui.stdout, /fix: entry point ui\/src\/ipc\/client\.ts/);
    assert.doesNotMatch(ui.stdout, /UI-G6 ui\/src\/ipc\/client\.ts/);
  } finally {
    rmSync(rustDir, { recursive: true, force: true });
    rmSync(uiDir, { recursive: true, force: true });
  }
});

test('ui_gate_fails_on_new_literal_zindex', () => {
  const dir = makeUiFixture({
    'ui/src/features/a/a.css': '.a { z-index: 3; }\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL UI-R21 ui\/src\/features\/a\/a\.css: baseline 0 → now 1/
    );
    assert.match(res.stdout, /fix: entry point ui\/src\/components\/styles\/tokens\.css/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('ui_gate_skips_generated_and_tests', () => {
  const dir = makeUiFixture({
    'ui/src/ipc/generated/styles.css': '.x { z-index: 9; }\n',
    'ui/src/features/a/a.test.tsx': 'const style = { z: "z-index: 9" };\n',
    'ui/src/features/a/b.spec.ts': 'const css = "z-index: 9";\n',
    'ui/src/features/a/ok.ts': 'export const ok = 1;\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
    assert.doesNotMatch(res.stdout, /GATE FAIL/);
    assert.match(res.stdout, /GATE SUMMARY UI-R21: baseline 0 now 0 fail 0 shrink 0/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('ui_cjk_rule_skips_locales', () => {
  const badDir = makeUiFixture({
    'ui/src/features/a/Label.tsx': 'export const label = "你好";\n',
  });
  const okDir = makeUiFixture({
    'ui/src/locales/zh-CN/common.ts': 'export const label = "你好";\n',
  });
  try {
    const bad = runGate(badDir, '--check');
    assert.equal(bad.status, 1, bad.stdout + bad.stderr);
    assert.match(
      bad.stdout,
      /GATE FAIL UI-R27 ui\/src\/features\/a\/Label\.tsx: baseline 0 → now 1/
    );
    const ok = runGate(okDir, '--check');
    assert.equal(ok.status, 0, ok.stdout + ok.stderr);
  } finally {
    rmSync(badDir, { recursive: true, force: true });
    rmSync(okDir, { recursive: true, force: true });
  }
});

test('be_r5_finds_raw_string_sql', () => {
  const dir = makeUiFixture({
    'crates/core/src/raw.rs':
      'pub fn q() -> &\'static str {\n    r#"\n        SELECT * FROM t\n    "#\n}\n',
    'crates/core/src/multi.rs':
      'pub fn q() -> &\'static str {\n    "\n    INSERT INTO t VALUES (1)\n    "\n}\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL BE-R5 crates\/core\/src\/raw\.rs: baseline 0 → now 1/);
    assert.match(res.stdout, /GATE FAIL BE-R5 crates\/core\/src\/multi\.rs: baseline 0 → now 1/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g13_only_always_fails', () => {
  const dir = initHookRepo();
  try {
    writeFixtureFile(
      dir,
      'ui/tests/unit/only.test.ts',
      'import { it, expect } from "vitest";\nit.only("x", () => { expect(1).toBe(1); });\n'
    );
    assert.equal(runGit(dir, 'add', 'ui/tests/unit/only.test.ts').status, 0);
    const res = gitCommit(
      dir,
      'test: only\n\nGATE-WAIVER: user 2026-12-16 "approved"'
    );
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /G13/);
    assert.match(res.stdout + res.stderr, /\.only\( always fails/);
    assert.equal(commitCount(dir), 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g13_assertion_drop_needs_waiver', () => {
  const dir = initHookRepo({
    'ui/tests/unit/assert.test.ts':
      'import { it, expect } from "vitest";\nit("x", () => { expect(1).toBe(1); expect(2).toBe(2); });\n',
  });
  try {
    writeFixtureFile(
      dir,
      'ui/tests/unit/assert.test.ts',
      'import { it, expect } from "vitest";\nit("x", () => { expect(1).toBe(1); });\n'
    );
    assert.equal(runGit(dir, 'add', 'ui/tests/unit/assert.test.ts').status, 0);
    const refused = gitCommit(dir, 'test: trim assertions');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /G13/);
    assert.match(refused.stdout + refused.stderr, /assertion count dropped 2 → 1/);
    assert.equal(commitCount(dir), 1);
    const waived = gitCommit(
      dir,
      'test: trim assertions\n\nGATE-WAIVER: user 2026-12-16 "approved"'
    );
    assert.equal(waived.status, 0, waived.stdout + waived.stderr);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g14_ipc_change_without_bindings_fails', () => {
  const dir = initHookRepo();
  try {
    writeFixtureFile(dir, 'crates/desktop/src/commands/demo.rs', 'pub fn demo() {}\n');
    assert.equal(runGit(dir, 'add', 'crates/desktop/src/commands/demo.rs').status, 0);
    const refused = gitCommit(dir, 'feat: command edit');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /G14/);
    assert.match(refused.stdout + refused.stderr, /bindings\.ts/);
    assert.equal(commitCount(dir), 1);
    writeFixtureFile(
      dir,
      'ui/src/ipc/generated/bindings.ts',
      'export const generated = true;\n'
    );
    assert.equal(
      runGit(dir, 'add', 'ui/src/ipc/generated/bindings.ts').status,
      0
    );
    const accepted = gitCommit(dir, 'feat: command edit');
    assert.equal(accepted.status, 0, accepted.stdout + accepted.stderr);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g15_migration_edit_fails', () => {
  const dir = initHookRepo({
    'crates/storage-sqlite/migrations/0001_init.sql':
      'CREATE TABLE t (id INTEGER PRIMARY KEY);\n',
  });
  try {
    writeFixtureFile(
      dir,
      'crates/storage-sqlite/migrations/0001_init.sql',
      'CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT);\n'
    );
    assert.equal(
      runGit(dir, 'add', 'crates/storage-sqlite/migrations/0001_init.sql').status,
      0
    );
    const refused = gitCommit(dir, 'feat: edit migration');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /G15/);
    assert.match(refused.stdout + refused.stderr, /append-only/);
    assert.equal(commitCount(dir), 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g16_new_dependency_needs_waiver', () => {
  const dir = initHookRepo({
    'ui/package.json': '{\n  "name": "fixture",\n  "private": true\n}\n',
  });
  try {
    writeFixtureFile(
      dir,
      'ui/package.json',
      '{\n  "name": "fixture",\n  "private": true,\n  "dependencies": {\n    "left-pad": "1.3.0"\n  }\n}\n'
    );
    assert.equal(runGit(dir, 'add', 'ui/package.json').status, 0);
    const refused = gitCommit(dir, 'feat: add dependency');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /G16/);
    assert.match(refused.stdout + refused.stderr, /DEP-WAIVER: left-pad/);
    assert.equal(commitCount(dir), 1);
    const depWaiver = (name, version) =>
      `feat: add dependency\n\nDEP-WAIVER: ${name}@${version} approved for fixture`;
    const accepted = gitCommit(dir, depWaiver('left-pad', '1.3.0'));
    assert.equal(accepted.status, 0, accepted.stdout + accepted.stderr);
    assert.equal(commitCount(dir), 2);
    writeFixtureFile(
      dir,
      'ui/package.json',
      '{\n  "name": "fixture",\n  "private": true,\n  "dependencies": {\n    "left-pad": "1.3.0",\n    "right-pad": "^1.0.0"\n  }\n}\n'
    );
    assert.equal(runGit(dir, 'add', 'ui/package.json').status, 0);
    const unpinned = gitCommit(dir, depWaiver('right-pad', '1.0.0'));
    assert.notEqual(unpinned.status, 0, unpinned.stdout + unpinned.stderr);
    assert.match(unpinned.stdout + unpinned.stderr, /not exact-pinned/);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g17_machine_path_fails', () => {
  const dir = initHookRepo();
  try {
    const machinePath = ['C:', 'Users', 'alice', 'private.txt'].join('\\');
    writeFixtureFile(dir, 'notes.txt', `path = ${machinePath}\n`);
    assert.equal(runGit(dir, 'add', 'notes.txt').status, 0);
    const refused = gitCommit(dir, 'docs: note');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /G17/);
    assert.match(refused.stdout + refused.stderr, /machine path/);
    assert.equal(commitCount(dir), 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g18_readme_pair_required', () => {
  const dir = initHookRepo({
    'README.md': '# MyPikPak\n',
    'README.zh-CN.md': '# MyPikPak 中文\n',
  });
  try {
    writeFixtureFile(dir, 'README.md', '# MyPikPak v2\n');
    assert.equal(runGit(dir, 'add', 'README.md').status, 0);
    const refused = gitCommit(dir, 'docs: update readme');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /G18/);
    assert.match(refused.stdout + refused.stderr, /README\.zh-CN\.md/);
    assert.equal(commitCount(dir), 1);
    writeFixtureFile(dir, 'README.zh-CN.md', '# MyPikPak 中文 v2\n');
    assert.equal(runGit(dir, 'add', 'README.zh-CN.md').status, 0);
    const accepted = gitCommit(dir, 'docs: update readme');
    assert.equal(accepted.status, 0, accepted.stdout + accepted.stderr);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g19_crash_is_failure', () => {
  const dir = initHookRepo();
  try {
    writeFixtureFile(
      dir,
      'tools/guards/foundation-gate.mjs',
      'throw new Error("boom");\n'
    );
    writeFixtureFile(dir, 'notes.txt', 'hello\n');
    assert.equal(runGit(dir, 'add', 'notes.txt').status, 0);
    const res = gitCommit(dir, 'chore: crash check');
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /GATE FAIL/);
    assert.equal(commitCount(dir), 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g20_wip_commit_warns_only', () => {
  const dir = initHookRepo({}, 'feat/lane');
  try {
    writeFixtureFile(dir, 'crates/core/src/x.rs', 'pub fn x() { println!("hi"); }\n');
    assert.equal(runGit(dir, 'add', 'crates/core/src/x.rs').status, 0);
    const wip = gitCommit(dir, 'wip(gate): hand-off snapshot');
    assert.equal(wip.status, 0, wip.stdout + wip.stderr);
    assert.match(wip.stdout + wip.stderr, /GATE WARN/);
    assert.equal(commitCount(dir), 2);
    writeFixtureFile(dir, 'crates/core/src/y.rs', 'pub fn y() { println!("yo"); }\n');
    assert.equal(runGit(dir, 'add', 'crates/core/src/y.rs').status, 0);
    const strict = gitCommit(dir, 'feat: add y');
    assert.notEqual(strict.status, 0, strict.stdout + strict.stderr);
    assert.match(strict.stdout + strict.stderr, /GATE FAIL BE-R6/);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
