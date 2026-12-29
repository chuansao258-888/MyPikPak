import test from 'node:test';
import assert from 'node:assert/strict';
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  BACKEND_ENTRY_PATHS,
  BACKEND_RULES,
  UI_RULES,
  eslintBaselineHasIncrease,
  eslintEntryIdentity,
  countUx01RegisterKinds,
  parseSyncCommandList,
  findSyncCommandViolations,
} from './foundation-gate.mjs';

// Fixture repos must never inherit a caller's git hook variables (GIT_DIR, GIT_INDEX_FILE, ...):
// run from a hook they would write to the real repository (2026-12-17 incident).
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];
delete process.env.CI;
delete process.env.GITHUB_ACTIONS;

const here = path.dirname(fileURLToPath(import.meta.url));
const gate = path.join(here, 'foundation-gate.mjs');
const runner = path.join(here, 'run-all.mjs');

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
    {
      'BE-R6': {
        'crates/core/src/a.rs': ['fn a() { println!("one"); }'],
      },
    }
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL BE-R6 crates\/core\/src\/a\.rs: baseline 1 → now 2/
    );
    assert.match(res.stdout, /println!\("one"\)/);
    assert.match(res.stdout, /added site: fn a\(\) \{ println!\("one"\); println!\("two"\); \}/);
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

test('gate_fails_and_reports_stale_shrink', () => {
  const dir = makeFixture(
    {
      'crates/core/src/a.rs': 'fn a() { println!("one"); }\n',
    },
    {
      'BE-R6': {
        'crates/core/src/a.rs': [
          'fn a() { println!("one"); }',
          'fn a() { println!("one"); }',
        ],
      },
    }
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE SHRINK BE-R6 crates\/core\/src\/a\.rs: baseline 2 → now 1/
    );
    assert.match(res.stdout, /GATE FAIL BE-R6 crates\/core\/src\/a\.rs: baseline 2 → now 1 is stale/);
    assert.match(res.stdout, /fix: node tools\/guards\/foundation-gate\.mjs --shrink/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('shrink_never_raises', () => {
  const raisedLine = 'fn r() { println!("a"); println!("b"); }';
  const loweredLine = 'fn l() { println!("a"); }';
  const dir = makeFixture(
    {
      'crates/core/src/raised.rs': `${raisedLine}\n`,
      'crates/core/src/lowered.rs': `${loweredLine}\n`,
      'crates/core/src/added.rs': 'fn x() { println!("x"); }\n',
    },
    {
      'BE-R6': {
        'crates/core/src/raised.rs': [raisedLine],
        'crates/core/src/lowered.rs': [loweredLine, loweredLine],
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
        'crates/core/src/raised.rs': [raisedLine],
        'crates/core/src/lowered.rs': [loweredLine],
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
    writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
    assert.equal(runGit(dir, 'init', '-q').status, 0);
    assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
    assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
    assert.equal(runGit(dir, 'add', 'tools/guards').status, 0);
    assert.equal(
      runGit(dir, 'commit', '-q', '-m', 'init').status,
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

function initFixtureGit(dir, branch = 'master') {
  assert.equal(runGit(dir, 'init', '-q').status, 0);
  const current = runGit(dir, 'symbolic-ref', '--short', 'HEAD').stdout.trim();
  if (current && current !== branch) {
    assert.equal(runGit(dir, 'checkout', '-q', '-b', branch).status, 0);
  }
  assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
  assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
  assert.equal(runGit(dir, 'config', 'core.autocrlf', 'false').status, 0);
  assert.equal(runGit(dir, 'config', 'commit.gpgsign', 'false').status, 0);
}

function commitFixtureAll(dir, message = 'init') {
  assert.equal(runGit(dir, 'add', '-A').status, 0);
  const res = runGit(dir, 'commit', '-q', '-m', message);
  assert.equal(res.status, 0, res.stdout + res.stderr);
}

function installHookTemplates(dir) {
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
}

function initHookRepo(seedFiles = {}, branch = 'master') {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-hooks-'));
  writeFixtureFile(
    dir,
    'tools/guards/foundation-gate.mjs',
    readFileSync(gate, 'utf8')
  );
  writeFixtureFile(dir, 'tools/guards/run-all.mjs', readFileSync(runner, 'utf8'));
  writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
  writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
  writeStubGates(dir);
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
  installHookTemplates(dir);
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
    'ui/src/features/a/a.css': '.a { transition: opacity 120ms; }\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL BE-R6 crates\/core\/src\/a\.rs: baseline 0 → now 1/);
    assert.match(res.stdout, /fix: entry point crates\/desktop\/src\/wiring\/mod\.rs diag_log/);
    assert.match(res.stdout, /GATE FAIL UI-R20 ui\/src\/features\/a\/a\.css: baseline 0 → now 1/);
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

test('ui_gate_fails_on_new_literal_motion', () => {
  const dir = makeUiFixture({
    'ui/src/features/a/a.css': '.a { transition: opacity 120ms; }\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL UI-R20 ui\/src\/features\/a\/a\.css: baseline 0 → now 1/
    );
    assert.match(res.stdout, /fix: entry point ui\/src\/components\/styles\/tokens\.css/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('ui_gate_skips_generated_and_tests', () => {
  const dir = makeUiFixture({
    'ui/src/ipc/generated/styles.css': '.x { transition: opacity 120ms; }\n',
    'ui/src/features/a/a.test.tsx': 'const style = { t: "transition: opacity 120ms" };\n',
    'ui/src/features/a/b.spec.ts': 'const css = "transition: opacity 120ms";\n',
    'ui/src/features/a/ok.ts': 'export const ok = 1;\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
    assert.doesNotMatch(res.stdout, /GATE FAIL/);
    assert.match(res.stdout, /GATE SUMMARY UI-R20: baseline 0 now 0 fail 0 shrink 0/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('retired_ui_g0_rules_owned_by_guard_tests', () => {
  // UIF Phase 3: the R18/R19/R21/R22-R23/R25/R26/R27 regex rules were retired
  // from the G0 ratchet; their owning vitest guards carry the seeded-proof and
  // stock-tree allowlist tests and are run here so the replacement proof stays
  // exercised from the node gate suite.
  const owners = {
    'UI-R18': 'r18-floating.test.ts',
    'UI-R19': 'r19-truncation.test.ts',
    'UI-R21': 'r21-zindex.test.ts',
    'UI-R22/R23': 'r22-type.test.ts',
    'UI-R25': 'r25-confirm.test.ts',
    'UI-R26': 'r26-format.test.ts',
    'UI-R27': 'r27-copy.test.ts',
  };
  const ids = UI_RULES.map((rule) => rule.id);
  for (const rule of [...Object.keys(owners), 'UI-R22', 'UI-R23']) {
    assert.ok(!ids.includes(rule), `retired rule ${rule} still in UI_RULES`);
  }
  for (const kept of ['UI-R17', 'UI-R20', 'UI-G6']) {
    assert.ok(ids.includes(kept), `kept rule ${kept} missing from UI_RULES`);
  }
  const repoRoot = path.join(here, '..', '..');
  const eslintConfig = readFileSync(path.join(repoRoot, 'ui', 'eslint.config.js'), 'utf8');
  assert.match(eslintConfig, /CallExpression\[callee\.name="confirm"\]/);
  assert.match(eslintConfig, /callee\.property\.name="confirm"/);
  const guardDir = path.join(repoRoot, 'ui', 'tests', 'unit', 'guards');
  const guardFiles = [
    'r18-floating.test.ts',
    'r19-truncation.test.ts',
    'r21-zindex.test.ts',
    'r22-type.test.ts',
    'r23-tokens.test.ts',
    'r25-confirm.test.ts',
    'r26-format.test.ts',
    'r27-copy.test.ts',
  ];
  for (const file of guardFiles) {
    const source = readFileSync(path.join(guardDir, file), 'utf8');
    assert.match(source, /seeded_violation/, `${file} lacks a seeded-violation test`);
    assert.match(source, /guard_passes_stock_tree_with_shrink_only_allowlist/, `${file} lacks the stock-tree allowlist test`);
  }
  const uiRoot = path.join(repoRoot, 'ui');
  const res = spawnSync(
    process.execPath,
    [
      path.join(uiRoot, 'node_modules', 'vitest', 'vitest.mjs'),
      'run',
      '--root',
      uiRoot,
      ...guardFiles.map((file) => `tests/unit/guards/${file}`),
    ],
    { cwd: repoRoot, encoding: 'utf8', maxBuffer: 32 * 1024 * 1024 }
  );
  assert.equal(res.status, 0, res.stdout + res.stderr);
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

const RUST_G13_SRC = (helperExpect, testAsserts) =>
  'pub struct Planes { current: std::sync::RwLock<u8> }\n' +
  'impl Planes {\n' +
  '    #[cfg(test)]\n' +
  '    pub fn replace(&self, v: u8) {\n' +
  `        *self.current.write()${helperExpect} = v;\n` +
  '    }\n' +
  '}\n' +
  '#[cfg(test)]\n' +
  'mod tests {\n' +
  '    #[test]\n' +
  `    fn t() { ${testAsserts} }\n` +
  '}\n';

test('g13_rust_cfg_test_helper_expect_is_not_an_assertion', () => {
  const rel = 'crates/core/src/planes.rs';
  const dir = initHookRepo({
    [rel]: RUST_G13_SRC('.expect("lock poisoned")', 'assert_eq!(1, 1); assert!(true);'),
  });
  try {
    writeFixtureFile(dir, rel, RUST_G13_SRC('.unwrap_or_else(|e| e.into_inner())', 'assert_eq!(1, 1); assert!(true);'));
    assert.equal(runGit(dir, 'add', rel).status, 0);
    const res = gitCommit(dir, 'refactor: lock helper');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g13_rust_test_module_assertion_drop_still_fails', () => {
  const rel = 'crates/core/src/planes.rs';
  const dir = initHookRepo({
    [rel]: RUST_G13_SRC('.expect("lock poisoned")', 'assert_eq!(1, 1); assert!(true);'),
  });
  try {
    writeFixtureFile(dir, rel, RUST_G13_SRC('.expect("lock poisoned")', 'assert_eq!(1, 1);'));
    assert.equal(runGit(dir, 'add', rel).status, 0);
    const res = gitCommit(dir, 'test: trim');
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /assertion count dropped 2 → 1/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

const RUST_IGNORE_SRC = (extra) =>
  'pub fn f() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn keeps() { assert!(true); }\n' + extra + '}\n';

test('g13_rust_new_ignored_benchmark_is_allowed', () => {
  const rel = 'crates/core/src/bench.rs';
  const dir = initHookRepo({ [rel]: RUST_IGNORE_SRC('') });
  try {
    writeFixtureFile(dir, rel, RUST_IGNORE_SRC('    #[test]\n    #[ignore = "release-profile micro benchmark"]\n    fn bench_spawn() { assert!(true); }\n'));
    assert.equal(runGit(dir, 'add', rel).status, 0);
    const res = gitCommit(dir, 'test: add ignored benchmark');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g13_rust_ignoring_an_existing_test_needs_waiver', () => {
  const rel = 'crates/core/src/bench.rs';
  const dir = initHookRepo({ [rel]: RUST_IGNORE_SRC('') });
  try {
    writeFixtureFile(dir, rel, RUST_IGNORE_SRC('').replace('    #[test]\n    fn keeps', '    #[test]\n    #[ignore]\n    fn keeps'));
    assert.equal(runGit(dir, 'add', rel).status, 0);
    const res = gitCommit(dir, 'test: silence keeps');
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /skip\/todo\/ignore count increased 0 → 1/);
    assert.equal(commitCount(dir), 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g14_ipc_change_without_bindings_fails', () => {
  const dir = initHookRepo();
  try {
    writeFixtureFile(dir, 'crates/desktop/src/commands/demo.rs', '#[tauri::command]\npub async fn demo() {}\n');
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

const DEMO_COMMAND_RS = [
  '#[tauri::command]',
  '#[specta::specta]',
  'pub async fn demo(value: u32) -> u32 {',
  '    let doubled = value * 2;',
  '    doubled + 1',
  '}',
  '',
].join('\n');

test('g14_body_only_edit_passes', () => {
  const dir = initHookRepo({
    'crates/desktop/src/commands/demo.rs': DEMO_COMMAND_RS,
  });
  try {
    writeFixtureFile(
      dir,
      'crates/desktop/src/commands/demo.rs',
      DEMO_COMMAND_RS.replace('value * 2', 'value * 3')
    );
    assert.equal(
      runGit(dir, 'add', 'crates/desktop/src/commands/demo.rs').status,
      0
    );
    const res = gitCommit(dir, 'refactor: body only');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.doesNotMatch(res.stdout + res.stderr, /GATE FAIL G14/);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g14_internal_pub_helper_is_not_contract_surface', () => {
  const dir = initHookRepo({
    'crates/desktop/src/commands/demo.rs': DEMO_COMMAND_RS,
  });
  try {
    writeFixtureFile(
      dir,
      'crates/desktop/src/commands/demo.rs',
      `${DEMO_COMMAND_RS}\n/// shared preamble; every #[tauri::command] calls it\npub(super) fn clock_now_ms(value: u64) -> i64 {\n    value as i64\n}\n\npub struct Helper {\n    pub value: u64,\n}\n`
    );
    assert.equal(runGit(dir, 'add', 'crates/desktop/src/commands/demo.rs').status, 0);
    const res = gitCommit(dir, 'refactor: internal helper');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.doesNotMatch(res.stdout + res.stderr, /GATE FAIL G14/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g14_added_files_scan_their_content', () => {
  const dir = initHookRepo({ 'README.md': 'x\n' });
  try {
    writeFixtureFile(
      dir,
      'crates/desktop/src/ipc/command.rs',
      '/// every #[tauri::command] goes through here\n#[track_caller]\npub fn require_scope(value: u32) -> u32 {\n    value\n}\n'
    );
    assert.equal(runGit(dir, 'add', 'crates/desktop/src/ipc/command.rs').status, 0);
    const helper = gitCommit(dir, 'refactor: add command shell helper file');
    assert.equal(helper.status, 0, helper.stdout + helper.stderr);
    assert.doesNotMatch(helper.stdout + helper.stderr, /GATE FAIL G14/);

    writeFixtureFile(dir, 'crates/desktop/src/commands/new_cmd.rs', DEMO_COMMAND_RS);
    assert.equal(runGit(dir, 'add', 'crates/desktop/src/commands/new_cmd.rs').status, 0);
    const before = commitCount(dir);
    const command = gitCommit(dir, 'feat: add command file');
    assert.notEqual(command.status, 0, command.stdout + command.stderr);
    assert.match(command.stdout + command.stderr, /G14/);
    assert.equal(commitCount(dir), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g14_command_signature_change_without_bindings_fails', () => {
  const dir = initHookRepo({
    'crates/desktop/src/commands/demo.rs': DEMO_COMMAND_RS,
  });
  try {
    writeFixtureFile(
      dir,
      'crates/desktop/src/commands/demo.rs',
      DEMO_COMMAND_RS.replace(
        'pub async fn demo(value: u32) -> u32 {',
        'pub async fn demo(value: u32, extra: u32) -> u32 {'
      )
    );
    assert.equal(
      runGit(dir, 'add', 'crates/desktop/src/commands/demo.rs').status,
      0
    );
    const refused = gitCommit(dir, 'feat: change command signature');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /G14/);
    assert.match(refused.stdout + refused.stderr, /bindings\.ts/);
    assert.equal(commitCount(dir), 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('g14_new_dto_field_without_bindings_fails', () => {
  const dto = [
    'pub struct DemoDto {',
    '    pub id: String,',
    '}',
    '',
  ].join('\n');
  const dir = initHookRepo({
    'crates/desktop/src/ipc/dto.rs': dto,
  });
  try {
    writeFixtureFile(
      dir,
      'crates/desktop/src/ipc/dto.rs',
      dto.replace('    pub id: String,', '    pub id: String,\n    pub name: String,')
    );
    assert.equal(runGit(dir, 'add', 'crates/desktop/src/ipc/dto.rs').status, 0);
    const refused = gitCommit(dir, 'feat: add dto field');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /G14/);
    assert.match(refused.stdout + refused.stderr, /bindings\.ts/);
    assert.equal(commitCount(dir), 1);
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

test('production_after_inline_cfg_test_is_scanned', () => {
  const dir = makeFixture(
    {
      'crates/core/src/a.rs': [
        'fn a() { let _ = Some(1).unwrap(); }',
        'struct S;',
        'impl S {',
        '    #[cfg(test)]',
        '    fn len(&self) -> usize { let _ = Some(9).unwrap(); 0 }',
        '}',
        'fn b() { let _ = Some(2).unwrap(); }',
        '',
      ].join('\n'),
    },
    {}
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL BE-R8 crates\/core\/src\/a\.rs: baseline 0 → now 2/
    );
    assert.match(res.stdout, /Some\(1\)\.unwrap\(\)/);
    assert.match(res.stdout, /Some\(2\)\.unwrap\(\)/);
    assert.doesNotMatch(res.stdout, /Some\(9\)\.unwrap\(\)/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('test_only_files_and_inner_cfg_test_excluded', () => {
  const dir = makeFixture(
    {
      'crates/core/src/tests.rs': 'fn t() { println!("x"); }\n',
      'crates/core/src/foo_tests.rs': 'fn t() { println!("x"); }\n',
      'crates/core/src/bar_perf.rs': 'fn t() { println!("x"); }\n',
      'crates/core/src/inner.rs': '//! doc\n#![cfg(test)]\nfn t() { println!("x"); }\n',
      'crates/core/src/ok.rs': 'pub fn ok() {}\n',
    },
    {}
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
    assert.doesNotMatch(res.stdout, /GATE FAIL/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('staged_mode_uses_index_baseline', () => {
  const oldLine = 'fn a() { println!("one"); }';
  const newLine = 'fn b() { println!("two"); }';
  const dir = makeFixture(
    {
      'crates/core/src/a.rs': `${oldLine}\n`,
    },
    { 'BE-R6': { 'crates/core/src/a.rs': [oldLine] } }
  );
  try {
    writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
    assert.equal(runGit(dir, 'init', '-q').status, 0);
    assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
    assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
    assert.equal(runGit(dir, 'add', '.').status, 0);
    assert.equal(runGit(dir, 'commit', '-q', '-m', 'init').status, 0);

    writeFixtureFile(dir, 'crates/core/src/a.rs', `${oldLine}\n${newLine}\n`);
    assert.equal(runGit(dir, 'add', 'crates/core/src/a.rs').status, 0);
    // Raise the baseline in the worktree only; the staged baseline stays old.
    writeFixtureFile(
      dir,
      'tools/guards/backend-baseline.json',
      `${JSON.stringify({ 'BE-R6': { 'crates/core/src/a.rs': [oldLine, newLine] } }, null, 2)}\n`
    );
    const res = runGate(dir, '--staged');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL BE-R6 crates\/core\/src\/a\.rs: baseline 1 → now 2/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('same_file_site_substitution_fails', () => {
  const oldLine = 'fn a() { let _ = Some(1).unwrap(); }';
  const newLine = 'fn a() { let _ = Some(1).expect("x"); }';
  const dir = makeFixture(
    { 'crates/core/src/a.rs': `${newLine}\n` },
    { 'BE-R8': { 'crates/core/src/a.rs': [oldLine] } }
  );
  const shiftedDir = makeFixture(
    { 'crates/core/src/a.rs': `\n\n${oldLine}\n` },
    { 'BE-R8': { 'crates/core/src/a.rs': [oldLine] } }
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL BE-R8 crates\/core\/src\/a\.rs: baseline 1 → now 1/
    );
    assert.match(res.stdout, /added site: fn a\(\) \{ let _ = Some\(1\)\.expect\("x"\); \}/);
    const shifted = runGate(shiftedDir, '--check');
    assert.equal(shifted.status, 0, shifted.stdout + shifted.stderr);
    assert.match(shifted.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(shiftedDir, { recursive: true, force: true });
  }
});

test('commit_msg_blocks_unwaived_cpd_and_eslint_baseline_increases', () => {
  const eslintOld = {
    'no-restricted-syntax': {
      'ui/src/features/a/Foo.tsx': ['Raw <button> restricted'],
    },
  };
  const dir = initHookRepo({
    'tools/guards/cpd-baseline.json': `${JSON.stringify({ clones: [] })}\n`,
    'tools/guards/eslint-baseline.json': `${JSON.stringify(eslintOld, null, 2)}\n`,
  });
  try {
    writeFixtureFile(
      dir,
      'tools/guards/cpd-baseline.json',
      `${JSON.stringify(
        {
          clones: [
            {
              first: { file: 'crates/core/src/a.rs', start: 1, end: 5 },
              second: { file: 'crates/core/src/b.rs', start: 1, end: 5 },
              tokens: 50,
              hash: '0123456789abcdef',
            },
          ],
        },
        null,
        2
      )}\n`
    );
    writeFixtureFile(
      dir,
      'tools/guards/eslint-baseline.json',
      `${JSON.stringify(
        {
          'no-restricted-syntax': {
            'ui/src/features/a/Foo.tsx': ['Raw <input> restricted'],
          },
        },
        null,
        2
      )}\n`
    );
    assert.equal(runGit(dir, 'add', 'tools/guards/cpd-baseline.json').status, 0);
    assert.equal(runGit(dir, 'add', 'tools/guards/eslint-baseline.json').status, 0);
    const refused = gitCommit(dir, 'chore: widen baselines');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /WAIVER/);
    assert.match(refused.stdout + refused.stderr, /cpd-baseline\.json/);
    assert.match(refused.stdout + refused.stderr, /eslint-baseline\.json/);
    assert.equal(commitCount(dir), 1);
    const accepted = gitCommit(
      dir,
      'chore: widen baselines\n\nGATE-WAIVER: user 2026-12-16 "approved"'
    );
    assert.equal(accepted.status, 0, accepted.stdout + accepted.stderr);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('commit_msg_ui_allowlist_split_compares_rule_union', () => {
  const oldRoot = 'ui/tests/unit/guards/r99-demo-allowlist.json';
  const dirOf = (folder) => `ui/tests/unit/guards/allowlists/r99-demo/${folder}.json`;
  const entry = (file, count = 1) => ({ file, pattern: '#000', reason: 'stock', count });
  const body = (items) => `${JSON.stringify(items, null, 2)}\n`;
  const dir = initHookRepo({
    [oldRoot]: body([entry('features/files/a.css'), entry('components/styles/features/player.css', 2)]),
    'ui/src/components/styles/features/player.css': '.a { color: #000; }\n',
  });
  try {
    // Split + CSS move with the entry path rewritten: same union -> allowed.
    assert.equal(runGit(dir, 'rm', '-q', oldRoot).status, 0);
    writeFixtureFile(dir, 'ui/src/features/player/player.css', '.a { color: #000; }\n');
    assert.equal(runGit(dir, 'rm', '-q', 'ui/src/components/styles/features/player.css').status, 0);
    writeFixtureFile(dir, dirOf('files'), body([entry('features/files/a.css')]));
    writeFixtureFile(dir, dirOf('player'), body([entry('features/player/player.css', 2)]));
    writeFixtureFile(dir, dirOf('shell'), body([]));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const split = gitCommit(dir, 'refactor: split allowlist per folder');
    assert.equal(split.status, 0, split.stdout + split.stderr);
    // Growing the union afterwards still needs a waiver.
    writeFixtureFile(dir, dirOf('shell'), body([entry('main.tsx')]));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const before = commitCount(dir);
    const grown = gitCommit(dir, 'chore: grow split allowlist');
    assert.notEqual(grown.status, 0, grown.stdout + grown.stderr);
    assert.match(grown.stdout + grown.stderr, /allowlists\/r99-demo/);
    assert.equal(commitCount(dir), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('commit_msg_ui_allowlist_prose_update_is_not_growth', () => {
  const file = 'ui/tests/unit/guards/allowlists/r98-demo/files.json';
  const body = (items) => `${JSON.stringify(items, null, 2)}\n`;
  const item = (extra) => ({ file: 'features/files/A.tsx', instance: 'A', close: 'header ✕', ...extra });
  const dir = initHookRepo({ [file]: body([item({ via: 'native close button', ruling: 'old', count: 2 })]) });
  try {
    // The code migrated: `via` and the ruling text change, identity and count stay.
    writeFixtureFile(dir, file, body([item({ via: 'Dialog title', ruling: 'migrated', count: 2 })]));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const updated = gitCommit(dir, 'refactor: dialog close via shared title');
    assert.equal(updated.status, 0, updated.stdout + updated.stderr);
    // A higher count is still growth.
    writeFixtureFile(dir, file, body([item({ via: 'Dialog title', ruling: 'migrated', count: 3 })]));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const before = commitCount(dir);
    const grown = gitCommit(dir, 'chore: grow count');
    assert.notEqual(grown.status, 0, grown.stdout + grown.stderr);
    assert.match(grown.stdout + grown.stderr, /allowlists\/r98-demo/);
    assert.equal(commitCount(dir), before);
    // So is a new identity.
    writeFixtureFile(dir, file, body([item({ via: 'Dialog title', ruling: 'migrated', count: 2 }), { file: 'features/files/B.tsx', instance: 'B', close: 'header ✕', via: 'x', ruling: 'y' }]));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const added = gitCommit(dir, 'chore: add entry');
    assert.notEqual(added.status, 0, added.stdout + added.stderr);
    assert.equal(commitCount(dir), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('commit_msg_ui_allowlist_snippet_edit_in_place_is_not_growth', () => {
  const file = 'ui/tests/unit/guards/allowlists/r97-demo/viewer.json';
  const body = (items) => `${JSON.stringify(items, null, 2)}\n`;
  const item = (snippet) => ({ file: 'features/viewer/ViewerPage.tsx', snippet, reason: 'stock' });
  const dir = initHookRepo({ [file]: body([item('<img style={a} />'), item('<img src={b} />')]) });
  try {
    writeFixtureFile(dir, file, body([item('<img style={previewStyle} />'), item('<img src={b} />')]));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const edited = gitCommit(dir, 'refactor: viewer preview style');
    assert.equal(edited.status, 0, edited.stdout + edited.stderr);
    writeFixtureFile(dir, file, body([item('<img style={previewStyle} />'), item('<img src={b} />'), item('<img src={c} />')]));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const before = commitCount(dir);
    const grown = gitCommit(dir, 'chore: another raw img');
    assert.notEqual(grown.status, 0, grown.stdout + grown.stderr);
    assert.match(grown.stdout + grown.stderr, /allowlists\/r97-demo/);
    assert.equal(commitCount(dir), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('commit_msg_path_keyed_baseline_follows_renames', () => {
  const rel = 'tools/guards/ui-baseline.json';
  const oldCss = 'ui/src/components/styles/features/player.css';
  const newCss = 'ui/src/features/player/player.css';
  const body = (map) => `${JSON.stringify({ 'UI-R20': map }, null, 2)}\n`;
  const dir = initHookRepo({ [rel]: body({ [oldCss]: ['@keyframes a'] }), [oldCss]: '.a { color: red; }\n' });
  try {
    writeFixtureFile(dir, newCss, '.a { color: red; }\n@keyframes a\n');
    assert.equal(runGit(dir, 'rm', '-q', oldCss).status, 0);
    writeFixtureFile(dir, rel, body({ [newCss]: ['@keyframes a'] }));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const moved = gitCommit(dir, 'refactor: move player css');
    assert.equal(moved.status, 0, moved.stdout + moved.stderr);
    writeFixtureFile(dir, rel, body({ [newCss]: ['@keyframes a'], 'ui/src/main.tsx': ['@keyframes b'] }));
    assert.equal(runGit(dir, 'add', '-A').status, 0);
    const before = commitCount(dir);
    const grown = gitCommit(dir, 'chore: grow ui baseline');
    assert.notEqual(grown.status, 0, grown.stdout + grown.stderr);
    assert.match(grown.stdout + grown.stderr, /ui-baseline\.json/);
    assert.equal(commitCount(dir), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('commit_msg_cpd_baseline_guards_pair_count_only', () => {
  const rel = 'tools/guards/cpd-baseline.json';
  const pair = (file, hash) => ({
    first: { file: `crates/core/src/${file}.rs`, start: 1, end: 9 },
    second: { file: 'crates/core/src/z.rs', start: 1, end: 9 },
    tokens: 80,
    hash,
  });
  const body = (clones) => `${JSON.stringify({ clones }, null, 2)}\n`;
  const dir = initHookRepo({ [rel]: body([pair('a', '1111111111111111')]) });
  try {
    // Re-keyed / moved pair, same count: allowed without a waiver.
    writeFixtureFile(dir, rel, body([{ ...pair('moved/a', '1111111111111111'), key: 'aaaaaaaaaaaaaaaa|bbbbbbbbbbbbbbbb' }]));
    assert.equal(runGit(dir, 'add', rel).status, 0);
    const refreshed = gitCommit(dir, 'chore: refresh cpd keys');
    assert.equal(refreshed.status, 0, refreshed.stdout + refreshed.stderr);
    // One more pair: refused without GATE-WAIVER.
    writeFixtureFile(dir, rel, body([pair('a', '1111111111111111'), pair('b', '2222222222222222')]));
    assert.equal(runGit(dir, 'add', rel).status, 0);
    const before = commitCount(dir);
    const grown = gitCommit(dir, 'chore: grow cpd baseline');
    assert.notEqual(grown.status, 0, grown.stdout + grown.stderr);
    assert.match(grown.stdout + grown.stderr, /cpd-baseline\.json/);
    assert.equal(commitCount(dir), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('commit_msg_guards_backend_allowlist_and_inventory', () => {
  const backendEntry = {
    category: 'stock-freeze',
    consent: '2026-12-16',
    path: 'crates/core/src/a.rs',
    reason: 'stock HTTP status classification',
    rule: 'BE-R1',
    snippet: 'status match: response.status != 429',
    snippet_hash: 'aaaaaaaaaaaaaaaa',
  };
  const inventoryEntry = {
    site: 'crates/provider-pikpak/src/ops/a.rs::read',
    class: 'run_retry',
    test: 'retry_policy_a_read',
    planned: true,
  };
  const uiEntry = {
    file: 'components/styles/components/chips.css',
    pattern: '#000',
    reason: 'pre-UI-R67 literal; to tokenise',
    ruling: 'baseline 2026-12-10',
    count: 1,
  };
  const backendRel = 'crates/desktop/tests/backend_foundation_allowlist.json';
  const inventoryRel = 'crates/desktop/tests/fixtures/bef_retry_inventory.json';
  const uiRel = 'ui/tests/unit/guards/ui-r67-allowlist.json';
  const dir = initHookRepo({
    [backendRel]: `${JSON.stringify([backendEntry], null, 2)}\n`,
    [inventoryRel]: `${JSON.stringify([inventoryEntry], null, 2)}\n`,
    [uiRel]: `${JSON.stringify([uiEntry], null, 2)}\n`,
  });
  const stage = (files) => {
    for (const [rel, content] of Object.entries(files)) {
      writeFixtureFile(dir, rel, content);
      assert.equal(runGit(dir, 'add', rel).status, 0);
    }
  };
  try {
    stage({
      [backendRel]: `${JSON.stringify(
        [
          backendEntry,
          { ...backendEntry, snippet: 'new site', snippet_hash: 'bbbbbbbbbbbbbbbb' },
        ],
        null,
        2
      )}\n`,
      [inventoryRel]: `${JSON.stringify(
        [inventoryEntry, { ...inventoryEntry, site: 'crates/provider-pikpak/src/ops/b.rs::read' }],
        null,
        2
      )}\n`,
      [uiRel]: `${JSON.stringify([{ ...uiEntry, count: 2 }], null, 2)}\n`,
    });
    const refused = gitCommit(dir, 'chore: grow allowlists');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /WAIVER/);
    assert.match(refused.stdout + refused.stderr, /backend_foundation_allowlist\.json/);
    assert.match(refused.stdout + refused.stderr, /bef_retry_inventory\.json/);
    assert.match(refused.stdout + refused.stderr, /ui-r67-allowlist\.json/);
    assert.equal(commitCount(dir), 1);

    stage({
      [backendRel]: `${JSON.stringify([{ ...backendEntry, consent: '2026-12-17' }], null, 2)}\n`,
      [inventoryRel]: `${JSON.stringify([inventoryEntry], null, 2)}\n`,
      [uiRel]: `${JSON.stringify([uiEntry], null, 2)}\n`,
    });
    const changed = gitCommit(dir, 'chore: rewrite allowlist string');
    assert.notEqual(changed.status, 0, changed.stdout + changed.stderr);
    assert.match(changed.stdout + changed.stderr, /WAIVER/);
    assert.match(changed.stdout + changed.stderr, /backend_foundation_allowlist\.json/);
    assert.equal(commitCount(dir), 1);

    const accepted = gitCommit(
      dir,
      'chore: allowlist update\n\nGATE-WAIVER: user 2026-12-16 "approved"'
    );
    assert.equal(accepted.status, 0, accepted.stdout + accepted.stderr);
    assert.equal(commitCount(dir), 2);

    stage({
      [backendRel]: '[]\n',
      [inventoryRel]: '[]\n',
      [uiRel]: '[]\n',
    });
    const shrunk = gitCommit(dir, 'chore: shrink allowlists');
    assert.equal(shrunk.status, 0, shrunk.stdout + shrunk.stderr);
    assert.equal(commitCount(dir), 3);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('commit_msg_git_failure_fails_closed', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-nogit-'));
  try {
    writeFixtureFile(
      dir,
      'tools/guards/foundation-gate.mjs',
      readFileSync(gate, 'utf8')
    );
    writeFixtureFile(dir, 'msg.txt', 'chore: smoke\n');
    const res = spawnSync(
      process.execPath,
      [
        path.join(dir, 'tools/guards/foundation-gate.mjs'),
        '--hook',
        'commit-msg',
        path.join(dir, 'msg.txt'),
      ],
      { cwd: dir, encoding: 'utf8' }
    );
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /GATE FAIL/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('pre_commit_runs_all_gates_and_ui_guards', () => {
  const dir = initHookRepo();
  const logPath = path.join(dir, 'gate-test.log');
  try {
    writeFixtureFile(dir, 'ui/src/features/a/ok.ts', 'export const ok = 1;\n');
    assert.equal(runGit(dir, 'add', 'ui/src/features/a/ok.ts').status, 0);
    const res = spawnSync(
      'git',
      ['-C', dir, 'commit', '-q', '-m', 'feat: ui smoke'],
      { encoding: 'utf8', env: { ...process.env, GATE_TEST_LOG: logPath } }
    );
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const entries = readFileSync(logPath, 'utf8')
      .trim()
      .split(/\r?\n/)
      .filter(Boolean)
      .map((line) => JSON.parse(line));
    const gates = entries.map((entry) => entry.gate);
    for (const name of [
      'eslint-gate.mjs',
      'cpd-diff.mjs',
      'reuse.mjs',
      'reuse-catalog.mjs',
      'vitest',
    ]) {
      assert.ok(gates.includes(name), `missing sub-gate ${name}: ${gates.join(', ')}`);
    }
    assert.deepEqual(
      entries.find((entry) => entry.gate === 'eslint-gate.mjs').argv,
      ['--staged']
    );
    assert.deepEqual(
      entries.find((entry) => entry.gate === 'cpd-diff.mjs').argv,
      ['--staged']
    );
    assert.deepEqual(
      entries.find((entry) => entry.gate === 'reuse.mjs').argv,
      ['dup-check', '--staged']
    );
    assert.deepEqual(
      entries.find((entry) => entry.gate === 'reuse-catalog.mjs').argv,
      ['--check']
    );
    const vitestEntry = entries.find((entry) => entry.gate === 'vitest');
    assert.ok(vitestEntry.argv.includes('--root'));
    assert.ok(vitestEntry.argv.includes('ui'));
    assert.ok(vitestEntry.argv.includes('tests/unit/guards'));
    for (const name of ['pre-commit', 'commit-msg', 'pre-merge-commit']) {
      const text = readFileSync(path.join(dir, '.git', 'hooks', name), 'utf8');
      assert.match(text, /run-all\.mjs/);
      assert.doesNotMatch(text, /foundation-gate\.mjs/);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_missing_or_crashing_sub_gate_fails', () => {
  const dir = initHookRepo();
  try {
    const missing = spawnSync(process.execPath, [runner, '--check'], {
      cwd: dir,
      encoding: 'utf8',
    });
    assert.equal(missing.status, 0, missing.stdout + missing.stderr);
    rmSync(path.join(dir, 'tools/guards/eslint-gate.mjs'));
    const absent = spawnSync(process.execPath, [runner, '--check'], {
      cwd: dir,
      encoding: 'utf8',
    });
    assert.notEqual(absent.status, 0, absent.stdout + absent.stderr);
    assert.match(absent.stdout + absent.stderr, /sub-gate eslint-gate missing/);
    writeFixtureFile(dir, 'tools/guards/eslint-gate.mjs', 'throw new Error("boom");\n');
    const crashed = spawnSync(process.execPath, [runner, '--check'], {
      cwd: dir,
      encoding: 'utf8',
    });
    assert.notEqual(crashed.status, 0, crashed.stdout + crashed.stderr);
    assert.match(crashed.stdout + crashed.stderr, /sub-gate eslint-gate failed/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_merge_runs_migrations_append_only', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-merge-'));
  const logPath = path.join(dir, 'heavy-test.log');
  try {
    writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
    writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
    writeStubGates(dir);
    writeFixtureFile(dir, 'tools/guards/foundation-gate.mjs', stubGateContent('foundation-gate.mjs'));
    const heavyStub = [
      '$log = $env:GATE_TEST_LOG',
      'if ($log) { Add-Content -Path $log -Value (@("heavy") + $args -join " ") }',
      'exit 0',
      '',
    ].join('\r\n');
    writeFixtureFile(dir, '.local/tools/heavy.ps1', heavyStub);
    writeFixtureFile(dir, 'tools/guards/run-all.mjs', readFileSync(runner, 'utf8'));
    writeFixtureFile(dir, 'crates/desktop/tests/backend_foundation.rs', 'fn placeholder() {}\n');
    writeFixtureFile(dir, 'crates/desktop/tests/ipc_permissions.rs', 'fn placeholder() {}\n');
    writeFixtureFile(dir, 'crates/desktop/tests/clippy_gate_fixtures.rs', 'fn placeholder() {}\n');
    const migrationsRel = 'crates/storage-sqlite/tests/migrations_append_only.rs';
    writeFixtureFile(dir, migrationsRel, 'fn placeholder() {}\n');
    initFixtureGit(dir);
    commitFixtureAll(dir);
    const env = { ...process.env, GATE_TEST_LOG: logPath };
    const runnerPath = path.join(dir, 'tools/guards/run-all.mjs');
    const res = spawnSync(process.execPath, [runnerPath, '--merge'], {
      cwd: dir,
      encoding: 'utf8',
      env,
    });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const log = readFileSync(logPath, 'utf8');
    assert.match(log, /cargo test -p mypikpak-desktop --test backend_foundation/);
    assert.match(log, /cargo test -p mypikpak-storage-sqlite --test migrations_append_only/);

    rmSync(path.join(dir, migrationsRel));
    writeFileSync(logPath, '', 'utf8');
    const missing = spawnSync(process.execPath, [runnerPath, '--merge'], {
      cwd: dir,
      encoding: 'utf8',
      env,
    });
    assert.notEqual(missing.status, 0, missing.stdout + missing.stderr);
    assert.match(missing.stdout + missing.stderr, /migrations_append_only test missing/);
    assert.doesNotMatch(
      readFileSync(logPath, 'utf8'),
      /migrations_append_only/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('be_r5_detects_multiline_lowercase_and_ddl_sql', () => {
  const dir = makeUiFixture({
    'crates/core/src/multi.rs':
      'pub fn q() -> &\'static str {\n    "select *\nfrom t"\n}\n',
    'crates/core/src/newline.rs':
      'pub fn q() -> &\'static str {\n    "\n  delete from t"\n}\n',
    'crates/core/src/ddl.rs': [
      'pub fn a() -> &\'static str { "alter table t add c" }',
      'pub fn b() -> &\'static str { "drop table t" }',
      'pub fn c() -> &\'static str { "replace into t values (1)" }',
      'pub fn d() -> &\'static str { "attach database \'x\' as y" }',
      '',
    ].join('\n'),
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL BE-R5 crates\/core\/src\/multi\.rs: baseline 0 → now 1/
    );
    assert.match(
      res.stdout,
      /GATE FAIL BE-R5 crates\/core\/src\/newline\.rs: baseline 0 → now 1/
    );
    assert.match(
      res.stdout,
      /GATE FAIL BE-R5 crates\/core\/src\/ddl\.rs: baseline 0 → now 4/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('backend_gate_has_rule_for_every_be_r_id', () => {
  const ids = BACKEND_RULES.map((rule) => rule.id);
  for (let n = 1; n <= 10; n += 1) {
    assert.ok(ids.includes(`BE-R${n}`), `missing rule BE-R${n}`);
  }
  const dir = makeUiFixture({
    'crates/core/src/x.rs': 'pub fn f() { let _ = Duration::from_secs(5); }\n',
    // N03 (backend-foundation.md R3): only the exact plan-named limits file is exempt.
    'crates/domain/src/limits.rs': 'pub const T: Duration = Duration::from_secs(5);\n',
    'crates/core/src/limits.rs': 'pub const T: Duration = Duration::from_secs(5);\n',
    'crates/desktop/src/limits.rs': 'pub const T: Duration = Duration::from_secs(5);\n',
    'crates/scrape/src/limits.rs': 'pub const T: Duration = Duration::from_secs(5);\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL BE-R10 crates\/core\/src\/x\.rs: baseline 0 → now 1/
    );
    assert.doesNotMatch(res.stdout, /BE-R10 crates\/domain\/src\/limits\.rs/);
    assert.doesNotMatch(res.stdout, /BE-R10 crates\/core\/src\/limits\.rs/);
    assert.doesNotMatch(res.stdout, /BE-R10 crates\/desktop\/src\/limits\.rs/);
    assert.match(res.stdout, /GATE FAIL BE-R10 crates\/scrape\/src\/limits\.rs/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

function runInstaller(script, cwd) {
  let res = spawnSync(
    'pwsh',
    ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script],
    { cwd, encoding: 'utf8' }
  );
  if (res.error && res.error.code === 'ENOENT') {
    res = spawnSync(
      'powershell',
      ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script],
      { cwd, encoding: 'utf8' }
    );
  }
  return res;
}

test('entry_tables_in_sync', () => {
  const repoRoot = path.join(here, '..', '..');
  const rustRel = 'crates/desktop/tests/backend_foundation.rs';
  const rustText = readFileSync(path.join(repoRoot, rustRel), 'utf8');
  const consts = new Map();
  for (const match of rustText.matchAll(
    /const\s+([A-Za-z0-9_]+)\s*:\s*&str\s*=\s*"([^"]+)"\s*;/g
  )) {
    consts.set(match[1], match[2]);
  }
  const block = rustText.match(
    /const\s+ENTRY_PATHS\s*:\s*&\[\(&str,\s*&str\)\]\s*=\s*&\[([\s\S]*?)\];/
  );
  assert.ok(block, `ENTRY_PATHS table not found in ${rustRel}`);
  const rustEntries = {};
  for (const match of block[1].matchAll(/\(\s*([A-Za-z0-9_]+)\s*,\s*"([^"]+)"\s*\)/g)) {
    const rule = consts.get(match[1]) ?? match[1];
    if (!rustEntries[rule]) rustEntries[rule] = [];
    rustEntries[rule].push(match[2]);
  }
  for (const paths of Object.values(rustEntries)) paths.sort();
  const gateEntries = {};
  for (const rule of Object.keys(BACKEND_ENTRY_PATHS)) {
    gateEntries[rule] = [...BACKEND_ENTRY_PATHS[rule]].sort();
  }
  assert.ok(Object.keys(rustEntries).length > 0, 'ENTRY_PATHS parsed no entries');
  assert.deepEqual(gateEntries, rustEntries);
});

test('install_hooks_worktree_subdir_preserves_hooks_and_runs_on_windows', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-install-'));
  const wtBase = mkdtempSync(path.join(tmpdir(), 'foundation-gate-wt-'));
  try {
    writeFixtureFile(
      dir,
      'tools/guards/foundation-gate.mjs',
      readFileSync(gate, 'utf8')
    );
    writeFixtureFile(dir, 'tools/guards/run-all.mjs', readFileSync(runner, 'utf8'));
    writeFixtureFile(
      dir,
      'tools/install-hooks.ps1',
      readFileSync(path.join(here, '..', 'install-hooks.ps1'), 'utf8')
    );
    writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
    writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
    writeStubGates(dir);
    for (const name of ['pre-commit', 'commit-msg', 'pre-merge-commit']) {
      writeFixtureFile(
        dir,
        `tools/guards/hooks/${name}`,
        readFileSync(path.join(here, 'hooks', name), 'utf8')
      );
    }
    assert.equal(runGit(dir, 'init', '-q').status, 0);
    assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
    assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
    assert.equal(runGit(dir, 'config', 'core.autocrlf', 'false').status, 0);
    assert.equal(runGit(dir, 'config', 'commit.gpgsign', 'false').status, 0);
    assert.equal(runGit(dir, 'add', '.').status, 0);
    assert.equal(runGit(dir, 'commit', '-q', '-m', 'init').status, 0);

    const existingHook = path.join(dir, '.git', 'hooks', 'pre-commit');
    writeFileSync(existingHook, '#!/bin/sh\necho EXISTING_USER_HOOK\n');

    const wt = path.join(wtBase, 'wt');
    const added = runGit(dir, 'worktree', 'add', '-q', '-b', 'lane', wt);
    assert.equal(added.status, 0, added.stdout + added.stderr);
    const subdir = path.join(wt, 'nested', 'deeper');
    mkdirSync(subdir, { recursive: true });

    const installer = path.join(wt, 'tools', 'install-hooks.ps1');
    const installed = runInstaller(installer, subdir);
    assert.equal(installed.status, 0, installed.stdout + installed.stderr);
    const hooksDir = path.join(dir, '.git', 'hooks');
    const preText = readFileSync(path.join(hooksDir, 'pre-commit'), 'utf8');
    assert.match(preText, /run-all\.mjs/);
    assert.ok(!preText.includes('\r\n'), 'hook must use LF line endings');
    const backups = readdirSync(hooksDir).filter((f) =>
      f.startsWith('pre-commit.backup')
    );
    assert.ok(backups.length >= 1, 'existing hook must be backed up');
    const backupText = readFileSync(path.join(hooksDir, backups[0]), 'utf8');
    assert.match(backupText, /EXISTING_USER_HOOK/);

    const installedAgain = runInstaller(installer, subdir);
    assert.equal(installedAgain.status, 0, installedAgain.stdout + installedAgain.stderr);
    assert.equal(
      readdirSync(hooksDir).filter((f) => f.startsWith('pre-commit.backup')).length,
      backups.length
    );

    const logPath = path.join(dir, 'gate-test.log');
    writeFixtureFile(wt, 'notes.txt', 'hello\n');
    assert.equal(runGit(wt, 'add', 'notes.txt').status, 0);
    const commit = spawnSync(
      'git',
      ['-C', wt, 'commit', '-q', '-m', 'chore: hook smoke'],
      { encoding: 'utf8', env: { ...process.env, GATE_TEST_LOG: logPath } }
    );
    assert.equal(commit.status, 0, commit.stdout + commit.stderr);
    assert.match(readFileSync(logPath, 'utf8'), /eslint-gate\.mjs/);

    writeFixtureFile(wt, 'crates/core/src/bad.rs', 'pub fn bad() { println!("x"); }\n');
    assert.equal(runGit(wt, 'add', 'crates/core/src/bad.rs').status, 0);
    const refused = spawnSync(
      'git',
      ['-C', wt, 'commit', '-q', '-m', 'feat: bad'],
      { encoding: 'utf8' }
    );
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /GATE FAIL BE-R6/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(wtBase, { recursive: true, force: true });
  }
});

test('run_all_cargo_line_goes_through_cmd_c', () => {
  // heavy.ps1 is PowerShell: a bare `-p` argument is parsed as its own
  // (ambiguous) parameter, so the cargo line must be wrapped in cmd /c "..." locally.
  const source = readFileSync(new URL('./run-all.mjs', import.meta.url), 'utf8');
  assert.match(source, /heavyPs1, 'cmd', '\/c', cargoLine\]/);
  assert.doesNotMatch(source, /heavyPs1, \.\.\.cargoArgs/);
  assert.doesNotMatch(source, /C:\/Users\/|C:\\\\Users\\\\/);
  assert.match(source, /isGitHubHostedWindows\(\)/);
});

test('ui_entry_paths_exempt_only_their_files', () => {
  // UIF Phase 1: tokens.css / motion-reduced.css own literal motion;
  // the same declarations anywhere else still fail.
  const dir = makeUiFixture({
    'ui/src/components/styles/tokens.css': ':root { --z-x: 3; } .t { z-index: 3; transition: opacity 120ms; }\n',
    'ui/src/components/styles/motion-reduced.css': '.m { transition: opacity 120ms; }\n',
    'ui/src/features/a/a.css': '.a { transition: opacity 120ms; }\n',
  });
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL UI-R20 ui\/src\/features\/a\/a\.css/);
    assert.doesNotMatch(res.stdout, /GATE FAIL UI-R2\d[^\n]*tokens\.css/);
    assert.doesNotMatch(res.stdout, /GATE FAIL UI-R20[^\n]*motion-reduced\.css/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('wip_snapshot_mode_only_on_lane_branches', () => {
  // G20-PRE: the pre-commit hook may relax ONLY for MYPIKPAK_WIP_SNAPSHOT=1 on
  // lane branches; master and int/* stay strict.
  const hook = readFileSync(new URL('./hooks/pre-commit', import.meta.url), 'utf8');
  assert.match(hook, /MYPIKPAK_WIP_SNAPSHOT/);
  assert.match(hook, /master\|int\/\*\|detached\) ;;/);
  assert.match(hook, /exit "\$rc"/);
});

function failingStubGateContent(name) {
  return [
    "import { appendFileSync } from 'node:fs';",
    'const log = process.env.GATE_TEST_LOG;',
    'if (log) appendFileSync(log, JSON.stringify({ gate: ' +
      JSON.stringify(name) +
      ', argv: process.argv.slice(2) }) + "\\n");',
    `console.error("GATE FAIL: stub ${name} failing");`,
    'process.exit(1);',
    '',
  ].join('\n');
}

function prepareStagedFixture(dir) {
  writeFixtureFile(dir, 'notes.txt', 'hello\n');
  assert.equal(runGit(dir, 'add', 'notes.txt').status, 0);
}

function writeMessage(dir, name, message) {
  const msgPath = path.join(dir, name);
  writeFileSync(msgPath, message, 'utf8');
  return msgPath;
}

function runRunner(dir, args, env = {}) {
  return spawnSync(
    process.execPath,
    [path.join(dir, 'tools/guards/run-all.mjs'), ...args],
    { cwd: dir, encoding: 'utf8', env: { ...process.env, ...env } }
  );
}

test('run_all_wip_on_lane_downgrades_subgates', () => {
  const dir = initHookRepo({}, 'feat/lane');
  try {
    writeFixtureFile(dir, 'tools/guards/eslint-gate.mjs', failingStubGateContent('eslint-gate.mjs'));
    writeFixtureFile(dir, 'tools/guards/cpd-diff.mjs', failingStubGateContent('cpd-diff.mjs'));
    prepareStagedFixture(dir);
    const msgPath = writeMessage(dir, 'wip-msg.txt', 'wip(lane): hand-off snapshot\n');
    const res = runRunner(dir, ['--staged', '--commit-msg', msgPath]);
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const out = res.stdout + res.stderr;
    assert.match(out, /GATE WARN: wip\( snapshot on lane branch; eslint-gate failed \(downgraded\)/);
    assert.match(out, /GATE WARN: wip\( snapshot on lane branch; cpd-diff failed \(downgraded\)/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_wip_on_int_stays_strict', () => {
  const dir = initHookRepo({}, 'int/0.12.0');
  try {
    writeFixtureFile(dir, 'tools/guards/eslint-gate.mjs', failingStubGateContent('eslint-gate.mjs'));
    writeFixtureFile(dir, 'tools/guards/cpd-diff.mjs', failingStubGateContent('cpd-diff.mjs'));
    prepareStagedFixture(dir);
    const msgPath = writeMessage(dir, 'wip-msg.txt', 'wip(lane): hand-off snapshot\n');
    const res = runRunner(dir, ['--staged', '--commit-msg', msgPath]);
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /GATE FAIL/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_non_wip_on_lane_strict', () => {
  const dir = initHookRepo({}, 'feat/lane');
  try {
    writeFixtureFile(dir, 'tools/guards/eslint-gate.mjs', failingStubGateContent('eslint-gate.mjs'));
    writeFixtureFile(dir, 'tools/guards/cpd-diff.mjs', failingStubGateContent('cpd-diff.mjs'));
    prepareStagedFixture(dir);
    const msgPath = writeMessage(dir, 'feat-msg.txt', 'feat: normal commit\n');
    const res = runRunner(dir, ['--staged', '--commit-msg', msgPath]);
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /GATE FAIL/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_wip_secret_still_fails', () => {
  const dir = initHookRepo({}, 'feat/lane');
  try {
    const machinePath = ['C:', 'Users', 'alice', 'private.txt'].join('\\');
    writeFixtureFile(dir, 'notes.txt', `path = ${machinePath}\n`);
    assert.equal(runGit(dir, 'add', 'notes.txt').status, 0);
    const msgPath = writeMessage(dir, 'wip-msg.txt', 'wip(lane): snapshot with secret\n');
    const res = runRunner(dir, ['--staged', '--commit-msg', msgPath]);
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    const out = res.stdout + res.stderr;
    assert.match(out, /GATE FAIL/);
    assert.match(out, /G17|machine path/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_pre_commit_wip_env_downgrades_subgates_on_lane', () => {
  const dir = initHookRepo({}, 'feat/lane');
  try {
    writeFixtureFile(dir, 'tools/guards/cpd-diff.mjs', failingStubGateContent('cpd-diff.mjs'));
    prepareStagedFixture(dir);
    const res = runRunner(dir, ['--staged'], { MYPIKPAK_WIP_SNAPSHOT: '1' });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(
      res.stdout + res.stderr,
      /GATE WARN: wip\( snapshot on lane branch; cpd-diff failed \(downgraded\)/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_merge_runs_clippy_gate', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-merge-clippy-'));
  const logPath = path.join(dir, 'heavy-test.log');
  try {
    writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
    writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
    writeStubGates(dir);
    writeFixtureFile(dir, 'tools/guards/foundation-gate.mjs', stubGateContent('foundation-gate.mjs'));
    const heavyStub = [
      '$log = $env:GATE_TEST_LOG',
      'if ($log) { Add-Content -Path $log -Value (@("heavy") + $args -join " ") }',
      'exit 0',
      '',
    ].join('\r\n');
    writeFixtureFile(dir, '.local/tools/heavy.ps1', heavyStub);
    writeFixtureFile(dir, 'tools/guards/run-all.mjs', readFileSync(runner, 'utf8'));
    writeFixtureFile(dir, 'crates/desktop/tests/backend_foundation.rs', 'fn placeholder() {}\n');
    writeFixtureFile(dir, 'crates/desktop/tests/ipc_permissions.rs', 'fn placeholder() {}\n');
    writeFixtureFile(dir, 'crates/desktop/tests/clippy_gate_fixtures.rs', 'fn placeholder() {}\n');
    writeFixtureFile(dir, 'crates/storage-sqlite/tests/migrations_append_only.rs', 'fn placeholder() {}\n');
    initFixtureGit(dir);
    commitFixtureAll(dir);
    const env = { ...process.env, GATE_TEST_LOG: logPath };
    const runnerPath = path.join(dir, 'tools/guards/run-all.mjs');
    const res = spawnSync(process.execPath, [runnerPath, '--merge'], {
      cwd: dir,
      encoding: 'utf8',
      env,
    });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const log = readFileSync(logPath, 'utf8');
    assert.match(log, /cargo clippy --workspace --all-targets -- -D warnings/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

function mergeRunnerFixture(prefix) {
  const dir = mkdtempSync(path.join(tmpdir(), prefix));
  writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
  writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
  writeStubGates(dir);
  writeFixtureFile(dir, 'tools/guards/foundation-gate.mjs', stubGateContent('foundation-gate.mjs'));
  writeFixtureFile(dir, '.local/tools/heavy.ps1', 'exit 0\r\n');
  writeFixtureFile(dir, 'tools/guards/run-all.mjs', readFileSync(runner, 'utf8'));
  writeFixtureFile(dir, 'crates/desktop/tests/backend_foundation.rs', 'fn placeholder() {}\n');
  writeFixtureFile(dir, 'crates/desktop/tests/ipc_permissions.rs', 'fn placeholder() {}\n');
  writeFixtureFile(dir, 'crates/desktop/tests/clippy_gate_fixtures.rs', 'fn placeholder() {}\n');
  writeFixtureFile(dir, 'crates/storage-sqlite/tests/migrations_append_only.rs', 'fn placeholder() {}\n');
  initFixtureGit(dir);
  commitFixtureAll(dir);
  const run = (extraEnv = {}) =>
    spawnSync(process.execPath, [path.join(dir, 'tools/guards/run-all.mjs'), '--merge'], {
      cwd: dir,
      encoding: 'utf8',
      env: { ...process.env, ...extraEnv },
    });
  return { dir, run };
}

test('run_all_merge_runs_ui_typecheck', () => {
  const { dir, run } = mergeRunnerFixture('foundation-gate-merge-tsc-');
  try {
    writeFixtureFile(dir, 'ui/package.json', '{"name":"ui"}\n');
    writeFixtureFile(dir, 'ui/node_modules/typescript/bin/tsc', 'console.error("TS2345 demo"); process.exit(2);\n');
    const broken = run();
    assert.equal(broken.status, 1, broken.stdout + broken.stderr);
    assert.match(broken.stderr, /GATE FAIL: ui-typecheck gate failed/);
    writeFixtureFile(dir, 'ui/node_modules/typescript/bin/tsc', 'process.exit(0);\n');
    const fixed = run();
    assert.equal(fixed.status, 0, fixed.stdout + fixed.stderr);
    assert.match(fixed.stdout, /GATE OK ui-typecheck/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_merge_runs_guard_selftests', () => {
  const { dir, run } = mergeRunnerFixture('foundation-gate-merge-selftest-');
  try {
    const failing = "import test from 'node:test';\nimport assert from 'node:assert/strict';\ntest('t', () => assert.equal(1, 2));\n";
    writeFixtureFile(dir, 'tools/guards/demo.test.mjs', failing);
    const broken = run();
    assert.equal(broken.status, 1, broken.stdout + broken.stderr);
    assert.match(broken.stderr, /GATE FAIL: guard-selftests gate failed/);
    writeFixtureFile(dir, 'tools/guards/demo.test.mjs', failing.replace('assert.equal(1, 2)', 'assert.equal(1, 1)'));
    const fixed = run();
    assert.equal(fixed.status, 0, fixed.stdout + fixed.stderr);
    assert.match(fixed.stdout, /GATE OK guard-selftests/);
    // Run as from a git hook: the self-tests must not inherit git's repository variables.
    writeFixtureFile(
      dir,
      'tools/guards/demo.test.mjs',
      "import test from 'node:test';\nimport assert from 'node:assert/strict';\n" +
        "test('no git env', () => { assert.equal(process.env.GIT_DIR, undefined); assert.equal(process.env.GIT_INDEX_FILE, undefined); });\n"
    );
    const hooked = run({ GIT_DIR: path.join(dir, '.git'), GIT_INDEX_FILE: path.join(dir, '.git', 'index') });
    assert.match(hooked.stdout + hooked.stderr, /GATE OK guard-selftests/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('run_all_merge_runs_bindings_are_current', () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'foundation-gate-merge-bindings-'));
  const logPath = path.join(dir, 'heavy-test.log');
  try {
    writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
    writeFixtureFile(dir, 'tools/guards/ui-baseline.json', '{"ui":{}}\n');
    writeStubGates(dir);
    writeFixtureFile(dir, 'tools/guards/foundation-gate.mjs', stubGateContent('foundation-gate.mjs'));
    const heavyStub = [
      '$log = $env:GATE_TEST_LOG',
      'if ($log) { Add-Content -Path $log -Value (@("heavy") + $args -join " ") }',
      'exit 0',
      '',
    ].join('\r\n');
    writeFixtureFile(dir, '.local/tools/heavy.ps1', heavyStub);
    writeFixtureFile(dir, 'tools/guards/run-all.mjs', readFileSync(runner, 'utf8'));
    writeFixtureFile(dir, 'crates/desktop/tests/backend_foundation.rs', 'fn placeholder() {}\n');
    writeFixtureFile(dir, 'crates/desktop/tests/ipc_permissions.rs', 'fn placeholder() {}\n');
    writeFixtureFile(dir, 'crates/desktop/tests/clippy_gate_fixtures.rs', 'fn placeholder() {}\n');
    writeFixtureFile(
      dir,
      'crates/storage-sqlite/tests/migrations_append_only.rs',
      'fn placeholder() {}\n'
    );
    initFixtureGit(dir);
    commitFixtureAll(dir);
    const env = { ...process.env, GATE_TEST_LOG: logPath };
    const runnerPath = path.join(dir, 'tools/guards/run-all.mjs');
    const res = spawnSync(process.execPath, [runnerPath, '--merge'], {
      cwd: dir,
      encoding: 'utf8',
      env,
    });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const log = readFileSync(logPath, 'utf8');
    assert.match(log, /cargo test -p mypikpak-desktop --test ipc_permissions bindings_are_current/);
    assert.match(log, /cargo test -p mypikpak-desktop --test backend_foundation/);
    assert.match(log, /cargo test -p mypikpak-storage-sqlite --test migrations_append_only/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

const INVENTORY_REL = 'crates/desktop/tests/fixtures/bef_retry_inventory.json';
const inventoryBody = (items) => `${JSON.stringify(items, null, 2)}\n`;
const plannedEntry = {
  site: 'crates/provider-pikpak/src/ops/a.rs::read',
  class: 'run_retry',
  test: 'retry_policy_a_read',
  planned: true,
};
const boundEntry = {
  site: 'crates/provider-pikpak/src/ops/a.rs::read',
  class: 'run_retry',
  test: 'retry_policy_a_read',
};

test('inventory_binding_planned_entry_is_not_an_increase', () => {
  const dir = initHookRepo({ [INVENTORY_REL]: inventoryBody([plannedEntry]) });
  const stage = (items) => {
    writeFixtureFile(dir, INVENTORY_REL, inventoryBody(items));
    assert.equal(runGit(dir, 'add', INVENTORY_REL).status, 0);
  };
  try {
    stage([{ site: plannedEntry.site, class: plannedEntry.class, test: 'bound_retry_policy_a_read' }]);
    const bound = gitCommit(dir, 'test: bind planned retry inventory entry');
    assert.equal(bound.status, 0, bound.stdout + bound.stderr);
    assert.equal(commitCount(dir), 2);
    stage([]);
    const removed = gitCommit(dir, 'test: remove retired inventory entry');
    assert.equal(removed.status, 0, removed.stdout + removed.stderr);
    assert.equal(commitCount(dir), 3);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('inventory_rebinding_bound_entry_needs_waiver', () => {
  const dir = initHookRepo({ [INVENTORY_REL]: inventoryBody([boundEntry]) });
  try {
    writeFixtureFile(
      dir,
      INVENTORY_REL,
      inventoryBody([{ ...boundEntry, test: 'retry_policy_a_read_v2' }])
    );
    assert.equal(runGit(dir, 'add', INVENTORY_REL).status, 0);
    const refused = gitCommit(dir, 'test: rebind inventory entry to another test');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /WAIVER/);
    assert.match(refused.stdout + refused.stderr, /bef_retry_inventory\.json/);
    assert.equal(commitCount(dir), 1);
    const accepted = gitCommit(
      dir,
      'test: rebind inventory entry\n\nGATE-WAIVER: user 2026-12-20 "approved"'
    );
    assert.equal(accepted.status, 0, accepted.stdout + accepted.stderr);
    assert.equal(commitCount(dir), 2);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('inventory_new_site_or_planned_flag_needs_waiver', () => {
  const dir = initHookRepo({ [INVENTORY_REL]: inventoryBody([boundEntry]) });
  const cases = [
    ['new site', [boundEntry, { ...boundEntry, site: 'crates/provider-pikpak/src/ops/b.rs::read' }]],
    ['changed class', [{ ...boundEntry, class: 'protocol' }]],
    ['added planned flag', [{ ...boundEntry, planned: true }]],
    ['duplicate entry', [boundEntry, boundEntry]],
  ];
  try {
    for (const [label, items] of cases) {
      writeFixtureFile(dir, INVENTORY_REL, inventoryBody(items));
      assert.equal(runGit(dir, 'add', INVENTORY_REL).status, 0);
      const refused = gitCommit(dir, `test: ${label}`);
      assert.notEqual(refused.status, 0, `${label}: ${refused.stdout}${refused.stderr}`);
      assert.match(
        refused.stdout + refused.stderr,
        /bef_retry_inventory\.json/,
        `${label}: ${refused.stdout}${refused.stderr}`
      );
      assert.equal(commitCount(dir), 1, label);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('check_fails_on_stale_baseline_bucket', () => {
  const line = 'fn a() { println!("one"); }';
  const backendDir = makeFixture(
    { 'crates/core/src/a.rs': `${line}\n` },
    { 'BE-R6': { 'crates/core/src/a.rs': [line, line] } }
  );
  const uiDir = makeUiFixture(
    { 'ui/src/features/a/a.css': '.a { color: red; }\n' },
    { 'UI-R20': { 'ui/src/features/a/a.css': ['@keyframes a', '@keyframes a'] } }
  );
  try {
    for (const dir of [backendDir, uiDir]) {
      const res = runGate(dir, '--check');
      assert.equal(res.status, 1, res.stdout + res.stderr);
      assert.match(res.stdout, /is stale/);
      assert.match(res.stdout, /fix: node tools\/guards\/foundation-gate\.mjs --shrink/);
    }
  } finally {
    rmSync(backendDir, { recursive: true, force: true });
    rmSync(uiDir, { recursive: true, force: true });
  }
});

test('staged_fix_without_baseline_shrink_fails', () => {
  const rel = 'crates/core/src/a.rs';
  const line = 'fn a() { println!("one"); }';
  const dir = initHookRepo({
    [rel]: `${line}\n`,
    'tools/guards/backend-baseline.json': `${JSON.stringify(
      { 'BE-R6': { [rel]: [line] } },
      null,
      2
    )}\n`,
  });
  try {
    writeFixtureFile(dir, rel, 'fn a() {}\n');
    assert.equal(runGit(dir, 'add', rel).status, 0);
    const before = commitCount(dir);
    const res = gitCommit(dir, 'fix: remove println');
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /stale/);
    assert.match(res.stdout + res.stderr, /fix: node tools\/guards\/foundation-gate\.mjs --shrink/);
    assert.equal(commitCount(dir), before);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('staged_delete_or_rename_cannot_leave_allowance_behind', () => {
  const rel = 'crates/core/src/a.rs';
  const line = 'fn a() { println!("one"); }';
  const baselineRel = 'tools/guards/backend-baseline.json';
  const baseline = (file) => `${JSON.stringify({ 'BE-R6': { [file]: [line] } }, null, 2)}\n`;
  for (const [label, stage, rekeyed] of [
    ['delete', (dir) => runGit(dir, 'rm', '-q', rel), '{}\n'],
    ['rename', (dir) => runGit(dir, 'mv', rel, 'crates/core/src/b.rs'), baseline('crates/core/src/b.rs')],
  ]) {
    const dir = initHookRepo({ [rel]: `${line}\n`, [baselineRel]: baseline(rel) });
    try {
      assert.equal(stage(dir).status, 0, label);
      const before = commitCount(dir);
      const refused = gitCommit(dir, `refactor: ${label}`);
      const out = refused.stdout + refused.stderr;
      assert.notEqual(refused.status, 0, `${label}: ${out}`);
      assert.match(out, /crates\/core\/src\/a\.rs.*stale|stale.*crates\/core\/src\/a\.rs/s, label);
      assert.equal(commitCount(dir), before);
      writeFixtureFile(dir, baselineRel, rekeyed);
      assert.equal(runGit(dir, 'add', baselineRel).status, 0);
      const accepted = gitCommit(dir, `refactor: ${label} with its allowance`);
      assert.equal(accepted.status, 0, `${label}: ${accepted.stdout}${accepted.stderr}`);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
});

test('eslint_site_key_widened_to_its_tag_is_an_increase', () => {
  const file = (entries) => ({ 'no-restricted-syntax': { 'ui/src/features/a.tsx': entries } });
  const site = '(G7) site:0123456789abcdef01234567';
  assert.equal(eslintBaselineHasIncrease(file([site]), file(['(G7)'])), true);
  assert.equal(eslintBaselineHasIncrease(file([site, '(G7)']), file([site, '(G7)'])), false);
  assert.equal(eslintBaselineHasIncrease(file(['(G7)']), file([site])), false);
});

test('staged_fix_with_baseline_shrink_passes', () => {
  const rel = 'crates/core/src/a.rs';
  const line = 'fn a() { println!("one"); }';
  const dir = initHookRepo({
    [rel]: `${line}\n`,
    'tools/guards/backend-baseline.json': `${JSON.stringify(
      { 'BE-R6': { [rel]: [line] } },
      null,
      2
    )}\n`,
  });
  try {
    writeFixtureFile(dir, rel, 'fn a() {}\n');
    writeFixtureFile(dir, 'tools/guards/backend-baseline.json', '{}\n');
    assert.equal(runGit(dir, 'add', rel, 'tools/guards/backend-baseline.json').status, 0);
    const before = commitCount(dir);
    const res = gitCommit(dir, 'fix: remove println and shrink baseline');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.equal(commitCount(dir), before + 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('shrink_never_grows_baseline', () => {
  const raisedLine = 'fn r() { println!("a"); println!("b"); }';
  const goneLine = 'fn g() { println!("old"); }';
  const dir = makeFixture(
    {
      'crates/core/src/raised.rs': `${raisedLine}\n`,
      'crates/core/src/gone.rs': 'fn g() {}\n',
      'crates/core/src/new.rs': 'fn n() { println!("new"); }\n',
    },
    {
      'BE-R6': {
        'crates/core/src/raised.rs': [raisedLine],
        'crates/core/src/gone.rs': [goneLine],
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
      'BE-R6': { 'crates/core/src/raised.rs': [raisedLine] },
    });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

const ESLINT_HEX_A = 'a'.repeat(24);
const ESLINT_HEX_B = 'b'.repeat(24);
const ESLINT_HEX_C = 'c'.repeat(24);
const eslintBaselineBody = (entries) => ({
  'no-restricted-syntax': {
    'ui/src/features/a/Foo.tsx': entries,
  },
});

test('eslint_site_key_substitution_is_an_increase', () => {
  const old = eslintBaselineBody([`(G7) site:${ESLINT_HEX_A}`]);
  const next = eslintBaselineBody([`(G7) site:${ESLINT_HEX_B}`]);
  assert.equal(eslintBaselineHasIncrease(JSON.stringify(old), JSON.stringify(next)), true);
  assert.equal(eslintBaselineHasIncrease(old, next), true);
});

test('eslint_legacy_tag_to_site_key_narrowing_is_not_an_increase', () => {
  const legacyMessage =
    'Raw <button> is restricted in ui/src/features/** (G7). fix: use Button from ui/src/components/index.ts.';
  const old = eslintBaselineBody(['G7', legacyMessage]);
  const narrowed = eslintBaselineBody([
    `(G7) site:${ESLINT_HEX_A}`,
    `(G7) site:${ESLINT_HEX_B}`,
  ]);
  assert.equal(eslintBaselineHasIncrease(old, narrowed), false);
  const oneLegacy = eslintBaselineBody(['G7']);
  const twoSitesFromOne = eslintBaselineBody([
    `(G7) site:${ESLINT_HEX_A}`,
    `(G7) site:${ESLINT_HEX_B}`,
  ]);
  assert.equal(eslintBaselineHasIncrease(oneLegacy, twoSitesFromOne), true);
  const keptLegacyAndExtraSite = eslintBaselineBody([
    'G7',
    `(G7) site:${ESLINT_HEX_A}`,
    `(G7) site:${ESLINT_HEX_B}`,
  ]);
  assert.equal(eslintBaselineHasIncrease(old, keptLegacyAndExtraSite), true);
});

test('eslint_site_key_removal_is_a_shrink', () => {
  const old = eslintBaselineBody([
    `(G7) site:${ESLINT_HEX_A}`,
    `(G7) site:${ESLINT_HEX_B}`,
  ]);
  const removed = eslintBaselineBody([`(G7) site:${ESLINT_HEX_A}`]);
  assert.equal(eslintBaselineHasIncrease(old, removed), false);
  const added = eslintBaselineBody([
    `(G7) site:${ESLINT_HEX_A}`,
    `(G7) site:${ESLINT_HEX_B}`,
    `(G7) site:${ESLINT_HEX_C}`,
  ]);
  assert.equal(eslintBaselineHasIncrease(removed, added), true);
});

test('eslint_site_key_entries_keep_tag_identity', () => {
  assert.equal(eslintEntryIdentity(`(G7) site:${ESLINT_HEX_A}`), 'G7');
  assert.equal(eslintEntryIdentity(`(UI-R30) site:${ESLINT_HEX_B}`), 'UI-R30');
  assert.equal(eslintEntryIdentity(`(G7/UI-R30) site:${ESLINT_HEX_C}`), 'UI-R30');
});

test('lc126_gt3_sync_command_detection', () => {
  const allowed = new Set(['capability_get', 'duplicates_find']);
  assert.deepEqual(
    findSyncCommandViolations('#[tauri::command]\npub fn plain_sync() {}\n', allowed),
    ['plain_sync']
  );
  assert.deepEqual(
    findSyncCommandViolations('#[command(rename_all = "snake_case")]\npub fn arg_sync() {}\n', allowed),
    ['arg_sync']
  );
  assert.deepEqual(
    findSyncCommandViolations(
      '#[tauri::command]\n// comment in between\n#[specta::specta]\n/* block */ pub(crate) fn attr_sync() {}\n',
      allowed
    ),
    ['attr_sync']
  );
  assert.deepEqual(
    findSyncCommandViolations(
      '// #[tauri::command]\npub fn commented_out() {}\n/* #[command]\npub fn block_commented() {} */\nlet s = "#[tauri::command] pub fn in_string() {}";\n',
      allowed
    ),
    []
  );
  assert.deepEqual(
    findSyncCommandViolations(
      '#[tauri::command]\npub fn capability_get() {}\n#[command]\npub fn duplicates_find() {}\n',
      allowed
    ),
    []
  );
  assert.deepEqual(
    findSyncCommandViolations(
      '#[tauri::command]\npub async fn async_cmd() {}\n#[command(rename_all = "snake_case")]\n#[specta::specta]\npub(crate) async fn async_with_attr() {}\n',
      allowed
    ),
    []
  );
});

test('lc126_gt3_staged_sync_command_fails_even_with_waiver', () => {
  const backendRel = 'crates/desktop/tests/backend_foundation.rs';
  const cmdRel = 'crates/desktop/src/commands/new_sync.rs';
  const baseBackend = [
    'const SYNC_MEMORY_COMMANDS: &[&str] = &[',
    '    "capability_get",',
    '];',
    '',
  ].join('\n');
  const dir = initHookRepo({ [backendRel]: baseBackend });
  try {
    writeFixtureFile(dir, cmdRel, '#[tauri::command]\npub fn rogue_sync() {}\n');
    writeFixtureFile(dir, 'ui/src/ipc/generated/bindings.ts', 'export const ok = true;\n');
    assert.equal(runGit(dir, 'add', cmdRel, 'ui/src/ipc/generated/bindings.ts').status, 0);
    const refused = gitCommit(dir, 'feat: sync cmd\n\nGATE-WAIVER: user 2026-12-29 "ok"');
    assert.notEqual(refused.status, 0, refused.stdout + refused.stderr);
    assert.match(refused.stdout + refused.stderr, /LC-126/);
    assert.match(refused.stdout + refused.stderr, /rogue_sync/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('lc126_g4_shows_answer_and_g5_need_waiver_and_to_repair_never_grows', () => {
  const registerRel = 'ui/tests/unit/guards/ux01-confirm-register.ts';
  const backendRel = 'crates/desktop/tests/backend_foundation.rs';
  const baseRegister = [
    'export const UX01_CONFIRM_REGISTER = [',
    '  { kind: "shows-answer" },',
    '  { kind: "to-repair" },',
    '];',
    '',
  ].join('\n');
  const baseBackend = [
    'const SYNC_MEMORY_COMMANDS: &[&str] = &[',
    '    "capability_get",',
    '];',
    '',
  ].join('\n');

  assert.deepEqual(countUx01RegisterKinds(baseRegister), { showsAnswer: 1, toRepair: 1 });
  assert.deepEqual(parseSyncCommandList(baseBackend, 'SYNC_MEMORY_COMMANDS'), ['capability_get']);

  const dir = initHookRepo({ [registerRel]: baseRegister, [backendRel]: baseBackend });
  try {
    // 1. Growing shows-answer without waiver fails; with waiver passes.
    writeFixtureFile(dir, registerRel, baseRegister.replace('];', '  { kind: "shows-answer" },\n];'));
    assert.equal(runGit(dir, 'add', registerRel).status, 0);
    const showsRefused = gitCommit(dir, 'feat: add shows-answer');
    assert.notEqual(showsRefused.status, 0, showsRefused.stdout + showsRefused.stderr);
    assert.match(showsRefused.stdout + showsRefused.stderr, /WAIVER/);
    const showsWaived = gitCommit(dir, 'feat: add shows-answer\n\nGATE-WAIVER: user 2026-12-29 "ok"');
    assert.equal(showsWaived.status, 0, showsWaived.stdout + showsWaived.stderr);

    // 2. Growing to-repair fails even WITH a GATE-WAIVER.
    writeFixtureFile(dir, registerRel, baseRegister.replace('];', '  { kind: "shows-answer" },\n  { kind: "to-repair" },\n];'));
    assert.equal(runGit(dir, 'add', registerRel).status, 0);
    const repairWaived = gitCommit(dir, 'feat: add to-repair\n\nGATE-WAIVER: user 2026-12-29 "ok"');
    assert.notEqual(repairWaived.status, 0, repairWaived.stdout + repairWaived.stderr);
    assert.match(repairWaived.stdout + repairWaived.stderr, /to-repair may never grow/);

    // Reset register to clean HEAD state before testing G5.
    writeFixtureFile(dir, registerRel, baseRegister.replace('];', '  { kind: "shows-answer" },\n];'));
    assert.equal(runGit(dir, 'add', registerRel).status, 0);

    // 3. Growing G5 SYNC_MEMORY_COMMANDS without waiver fails; with waiver passes.
    writeFixtureFile(dir, backendRel, baseBackend.replace('"capability_get",', '"capability_get",\n    "extra_sync",'));
    assert.equal(runGit(dir, 'add', backendRel).status, 0);
    const syncRefused = gitCommit(dir, 'feat: add sync command');
    assert.notEqual(syncRefused.status, 0, syncRefused.stdout + syncRefused.stderr);
    assert.match(syncRefused.stdout + syncRefused.stderr, /WAIVER/);
    const syncWaived = gitCommit(dir, 'feat: add sync command\n\nGATE-WAIVER: user 2026-12-29 "ok"');
    assert.equal(syncWaived.status, 0, syncWaived.stdout + syncWaived.stderr);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('lc126_the_first_commit_sets_the_lists_and_the_next_one_cannot_grow_them', () => {
  const registerRel = 'ui/tests/unit/guards/ux01-confirm-register.ts';
  const backendRel = 'crates/desktop/tests/backend_foundation.rs';
  const list = (...names) => `const SYNC_MEMORY_COMMANDS: &[&str] = &[${names.map((name) => `"${name}"`).join(', ')}];\n`;
  const dir = initHookRepo({ [backendRel]: '// no list yet\n' });
  try {
    writeFixtureFile(dir, registerRel, 'export const R = [{ kind: "to-repair" }, { kind: "shows-answer" }];\n');
    writeFixtureFile(dir, backendRel, list('capability_get'));
    assert.equal(runGit(dir, 'add', registerRel, backendRel).status, 0);
    const first = gitCommit(dir, 'test: bring the lists');
    assert.equal(first.status, 0, first.stdout + first.stderr);

    writeFixtureFile(dir, backendRel, list('capability_get', 'another_one'));
    assert.equal(runGit(dir, 'add', backendRel).status, 0);
    const grown = gitCommit(dir, 'test: one more');
    assert.notEqual(grown.status, 0, grown.stdout + grown.stderr);
    assert.match(grown.stdout + grown.stderr, /WAIVER/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
