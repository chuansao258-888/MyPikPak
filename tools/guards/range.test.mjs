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

const here = path.dirname(fileURLToPath(import.meta.url));
const range = path.join(here, 'range.mjs');
const runner = path.join(here, 'run-all.mjs');

function writeFixtureFile(root, rel, content) {
  const full = path.join(root, rel);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content, 'utf8');
}

function makeRepo(files = {}) {
  const root = mkdtempSync(path.join(tmpdir(), 'range-test-'));
  for (const [rel, content] of Object.entries(files)) {
    writeFixtureFile(root, rel, content);
  }
  const git = (args) => {
    const res = spawnSync('git', ['-C', root, ...args], { encoding: 'utf8' });
    assert.equal(res.status, 0, `git ${args.join(' ')} failed: ${res.stderr}`);
    return res;
  };
  git(['init', '-q', '-b', 'master']);
  git(['config', 'user.name', 'range test']);
  git(['config', 'user.email', 'range-test@local']);
  git(['config', 'core.autocrlf', 'false']);
  git(['config', 'commit.gpgsign', 'false']);
  git(['add', '-A']);
  git(['commit', '-q', '-m', 'init']);
  return {
    root,
    git,
    write(rel, content) {
      writeFixtureFile(root, rel, content);
    },
    remove(rel) {
      rmSync(path.join(root, rel), { force: true });
    },
    commit(message) {
      git(['add', '-A']);
      git(['commit', '-q', '-m', message]);
    },
    head() {
      return git(['rev-parse', 'HEAD']).stdout.trim();
    },
    cleanup() {
      rmSync(root, { recursive: true, force: true });
    },
  };
}

function runRange(cwd, ...args) {
  return spawnSync(process.execPath, [range, ...args], {
    cwd,
    encoding: 'utf8',
  });
}

function runRunner(cwd, args, extraEnv = {}) {
  return spawnSync(process.execPath, [path.join(cwd, 'tools/guards/run-all.mjs'), ...args], {
    cwd,
    encoding: 'utf8',
    env: { ...process.env, CI: '', GITHUB_ACTIONS: '', ...extraEnv },
  });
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

function writeStubGates(root) {
  for (const name of ['range.mjs', 'foundation-gate.mjs', 'eslint-gate.mjs', 'cpd-diff.mjs', 'reuse.mjs', 'reuse-catalog.mjs']) {
    writeFixtureFile(root, `tools/guards/${name}`, stubGateContent(name));
  }
  writeFixtureFile(root, 'ui/node_modules/vitest/vitest.mjs', stubGateContent('vitest'));
}

const baseline = (sites) =>
  `${JSON.stringify({ 'BE-R6': { 'crates/core/src/a.rs': sites } }, null, 2)}\n`;

test('committed-base', () => {
  const repo = makeRepo({
    'tools/guards/backend-baseline.json': baseline(['fn a() { println!("a"); }']),
    'crates/core/src/a.rs': 'fn a() { println!("a"); }\n',
  });
  try {
    const base = repo.head();
    repo.write(
      'tools/guards/backend-baseline.json',
      baseline(['fn a() { println!("a"); }', 'fn b() { println!("b"); }'])
    );
    repo.commit('feat: broaden baseline');
    repo.write('notes.txt', 'second commit\n');
    repo.commit('chore: unrelated second commit');

    // Worktree is clean: the violation exists only in committed history.
    const res = runRange(repo.root, '--base', base);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL/);
    assert.match(res.stdout, /backend-baseline\.json/);

    const clean = runRange(repo.root, '--base', 'HEAD');
    assert.equal(clean.status, 0, clean.stdout + clean.stderr);
    assert.match(clean.stdout, /GATE OK/);
  } finally {
    repo.cleanup();
  }
});

test('baseline-swap', () => {
  const splitFile = 'ui/tests/unit/guards/allowlists/r21-zindex/files.json';
  const repo = makeRepo({
    'tools/guards/backend-baseline.json': baseline(['fn a() { println!("a"); }']),
    'crates/core/src/a.rs': 'fn a() { println!("a"); }\n',
    [splitFile]: `${JSON.stringify(
      [{ file: 'app/a.css', snippet: '.a { z-index: 1; }', reason: 'old' }],
      null,
      2
    )}\n`,
    'ui/tests/unit/guards/r30-thumb-allowlist.json': `${JSON.stringify(
      [{ file: 'app/b.tsx', snippet: '<img />', reason: 'old' }],
      null,
      2
    )}\n`,
  });
  try {
    const base = repo.head();
    // Replacement with different entries (same count): not a pure shrink.
    repo.write(
      'tools/guards/backend-baseline.json',
      baseline(['fn b() { println!("b"); }'])
    );
    repo.write(
      splitFile,
      `${JSON.stringify(
        [{ file: 'app/other.css', snippet: '.b { z-index: 2; }', reason: 'new' }],
        null,
        2
      )}\n`
    );
    // Split allowlist migration with the same union must remain allowed.
    repo.remove('ui/tests/unit/guards/r30-thumb-allowlist.json');
    repo.write(
      'ui/tests/unit/guards/allowlists/r30-thumb/files.json',
      `${JSON.stringify(
        [{ file: 'app/b.tsx', snippet: '<img />', reason: 'old' }],
        null,
        2
      )}\n`
    );
    repo.commit('chore: swap baselines\n\nGATE-WAIVER: user 2026-12-17 "self-authorized"');

    const res = runRange(repo.root, '--base', base);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL/);
    assert.match(res.stdout, /backend-baseline\.json/);
    assert.match(res.stdout, /r21-zindex/);
    assert.doesNotMatch(res.stdout, /r30-thumb/);
    assert.doesNotMatch(res.stdout, /GATE WAIVER accepted/);
  } finally {
    repo.cleanup();
  }
});

test('missing-base', () => {
  const repo = makeRepo({
    'tools/guards/backend-baseline.json': '{}\n',
  });
  try {
    writeFixtureFile(repo.root, 'tools/guards/run-all.mjs', writeRunnerSource());

    const missing = runRange(repo.root);
    assert.notEqual(missing.status, 0, missing.stdout + missing.stderr);
    assert.match(missing.stderr + missing.stdout, /--base/);

    const invalid = runRange(repo.root, '--base', 'definitely-not-a-ref');
    assert.notEqual(invalid.status, 0, invalid.stdout + invalid.stderr);
    assert.match(invalid.stderr + invalid.stdout, /invalid --base|--base/i);

    const optionLike = runRange(repo.root, '--base', '--staged');
    assert.notEqual(optionLike.status, 0, optionLike.stdout + optionLike.stderr);

    const ci = runRunner(repo.root, ['--check'], { CI: 'true' });
    assert.notEqual(ci.status, 0, ci.stdout + ci.stderr);
    assert.match(ci.stderr + ci.stdout, /--base/);

    const missingGate = runRunner(repo.root, ['--check', '--base', 'HEAD']);
    assert.notEqual(missingGate.status, 0, missingGate.stdout + missingGate.stderr);
    assert.match(missingGate.stderr + missingGate.stdout, /range/);
  } finally {
    repo.cleanup();
  }
});

test('missing-test', () => {
  const repo = makeRepo({
    'ui/tests/unit/foo.test.ts':
      'import { it, expect } from "vitest";\nit("x", () => { expect(1).toBe(1); expect(2).toBe(2); });\n',
    'ui/tests/unit/weak.test.ts':
      'import { it, expect } from "vitest";\nit("y", () => { expect(1).toBe(1); expect(2).toBe(2); });\n',
    'crates/core/tests/bar.rs': '#[test]\nfn t() { assert!(true); }\n',
  });
  try {
    const base = repo.head();
    repo.remove('ui/tests/unit/foo.test.ts');
    repo.write(
      'ui/tests/unit/weak.test.ts',
      'import { it, expect } from "vitest";\nit("y", () => { expect(1).toBe(1); });\n'
    );
    repo.write('crates/core/tests/bar.rs', 'fn helper() {}\n');
    repo.commit('test: remove and weaken tests');

    const res = runRange(repo.root, '--base', base);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /G13/);
    assert.match(res.stdout, /foo\.test\.ts/);
    assert.match(res.stdout, /deleted/);
    assert.match(res.stdout, /assertion count dropped/);
  } finally {
    repo.cleanup();
  }
});

test('run_all_propagates_base_to_check_and_merge_gates', () => {
  const repo = makeRepo({
    'tools/guards/backend-baseline.json': '{}\n',
    'tools/guards/ui-baseline.json': '{"ui":{}}\n',
    'crates/desktop/tests/backend_foundation.rs': 'fn placeholder() {}\n',
    'crates/desktop/tests/ipc_permissions.rs': 'fn placeholder() {}\n',
    'crates/desktop/tests/clippy_gate_fixtures.rs': 'fn placeholder() {}\n',
    'crates/storage-sqlite/tests/migrations_append_only.rs': 'fn placeholder() {}\n',
  });
  try {
    const base = repo.head();
    writeStubGates(repo.root);
    writeFixtureFile(repo.root, 'tools/guards/run-all.mjs', readFileSync(runner, 'utf8'));
    writeFixtureFile(repo.root, '.local/tools/heavy.ps1', 'exit 0\r\n');
    repo.commit('chore: add gate stubs');
    const logPath = path.join(repo.root, 'gate-test.log');

    const check = runRunner(repo.root, ['--check', '--base', base], {
      CI: 'true',
      GATE_TEST_LOG: logPath,
    });
    assert.equal(check.status, 0, check.stdout + check.stderr);
    const checkEntries = readFileSync(logPath, 'utf8').trim().split(/\r?\n/).map((l) => JSON.parse(l));
    assert.deepEqual(checkEntries.find((e) => e.gate === 'range.mjs').argv, ['--base', base]);
    assert.deepEqual(checkEntries.find((e) => e.gate === 'cpd-diff.mjs').argv, ['--check', '--base', base]);
    assert.deepEqual(checkEntries.find((e) => e.gate === 'reuse.mjs').argv, ['dup-check', '--base', base]);

    writeFileSync(logPath, '', 'utf8');
    const merge = runRunner(repo.root, ['--merge', '--base', base], {
      CI: 'true',
      GATE_TEST_LOG: logPath,
    });
    assert.equal(merge.status, 0, merge.stdout + merge.stderr);
    const mergeEntries = readFileSync(logPath, 'utf8').trim().split(/\r?\n/).map((l) => JSON.parse(l));
    assert.deepEqual(mergeEntries.find((e) => e.gate === 'range.mjs').argv, ['--base', base]);
    assert.deepEqual(mergeEntries.find((e) => e.gate === 'cpd-diff.mjs').argv, ['--check', '--base', base]);
    assert.deepEqual(mergeEntries.find((e) => e.gate === 'reuse.mjs').argv, ['dup-check', '--base', base]);
    writeFileSync(logPath, '', 'utf8');
    const local = runRunner(repo.root, ['--merge'], { GATE_TEST_LOG: logPath });
    assert.equal(local.status, 0, local.stdout + local.stderr);
    const entries = readFileSync(logPath, 'utf8').trim().split(/\r?\n/).map(line => JSON.parse(line));
    assert.deepEqual(entries.find(e => e.gate === 'range.mjs').argv, ['--base', base]);
  } finally {
    repo.cleanup();
  }
});

test('range_flags_secrets_and_new_deps_without_self_waiver', () => {
  const repo = makeRepo({
    'Cargo.toml': '[workspace]\nmembers = ["crates/a"]\n\n[workspace.dependencies]\n',
    'crates/a/Cargo.toml': '[package]\nname = "a"\nversion = "0.1.0"\n\n[dependencies]\n',
  });
  try {
    const base = repo.head();
    repo.write(
      'crates/a/Cargo.toml',
      '[package]\nname = "a"\nversion = "0.1.0"\n\n[dependencies]\nserde = "=1.0.0"\n'
    );
    const machinePath = ['C:', 'Users', 'alice', 'secret.txt'].join('\\');
    repo.write('notes.txt', `path = ${machinePath}\n`);
    repo.commit('feat: add dep and path\n\nDEP-WAIVER: serde' + '@1.0.0 self-approved');

    const res = runRange(repo.root, '--base', base);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /G16/);
    assert.match(res.stdout, /serde/);
    assert.match(res.stdout, /G17/);
    assert.match(res.stdout, /machine path/);
  } finally {
    repo.cleanup();
  }
});

test('range_inventory_binding_is_not_an_increase', () => {
  const rel = 'crates/desktop/tests/fixtures/bef_retry_inventory.json';
  const body = (items) => `${JSON.stringify(items, null, 2)}\n`;
  const planned = {
    site: 'crates/provider-pikpak/src/ops/a.rs::read',
    class: 'run_retry',
    test: 'retry_policy_a_read',
    planned: true,
  };
  const repo = makeRepo({
    [rel]: body([planned]),
  });
  try {
    const base = repo.head();
    repo.write(
      rel,
      body([
        {
          site: planned.site,
          class: planned.class,
          test: 'bound_retry_policy_a_read',
        },
      ])
    );
    repo.commit('test: bind planned retry inventory entry');
    const bound = runRange(repo.root, '--base', base);
    assert.equal(bound.status, 0, bound.stdout + bound.stderr);
    assert.match(bound.stdout, /GATE OK/);

    repo.write(
      rel,
      body([
        {
          site: planned.site,
          class: planned.class,
          test: 'bound_retry_policy_a_read',
        },
        {
          site: 'crates/provider-pikpak/src/ops/b.rs::read',
          class: 'run_retry',
          test: 'retry_policy_b_read',
        },
      ])
    );
    repo.commit('test: add retry inventory site');
    const grown = runRange(repo.root, '--base', base);
    assert.equal(grown.status, 1, grown.stdout + grown.stderr);
    assert.match(grown.stdout, /bef_retry_inventory\.json/);
  } finally {
    repo.cleanup();
  }
});

test('range_eslint_baseline_old_text_to_new_tag_is_not_growth', () => {
  const oldButton =
    'Raw <button> is restricted in ui/src/features/** (G7). fix: use Button from ui/src/components/index.ts.';
  const oldImg =
    'Raw <img> is restricted in ui/src/features/** (G7/UI-R30). fix: use Thumb from ui/src/components/Thumb.tsx.';
  const body = (rule) =>
    `${JSON.stringify(
      {
        'no-restricted-syntax': {
          'ui/src/features/a/Foo.tsx': rule,
        },
      },
      null,
      2
    )}\n`;
  const repo = makeRepo({
    'tools/guards/eslint-baseline.json': body([oldButton, oldImg]),
  });
  try {
    const base = repo.head();
    repo.write('tools/guards/eslint-baseline.json', body(['G7', 'UI-R30']));
    repo.commit('chore: migrate eslint baseline to tag form');

    const res = runRange(repo.root, '--base', base);
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    repo.cleanup();
  }
});

test('range_eslint_baseline_tag_count_growth_fails', () => {
  const body = (rule) =>
    `${JSON.stringify(
      {
        'no-restricted-syntax': {
          'ui/src/features/a/Foo.tsx': rule,
        },
      },
      null,
      2
    )}\n`;
  const repo = makeRepo({
    'tools/guards/eslint-baseline.json': body(['G7']),
  });
  try {
    const base = repo.head();
    repo.write('tools/guards/eslint-baseline.json', body(['G7', 'G7']));
    repo.commit('chore: grow eslint baseline tag count');

    const res = runRange(repo.root, '--base', base);
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL/);
    assert.match(res.stdout, /eslint-baseline\.json/);
    assert.match(res.stdout, /growth/);
  } finally {
    repo.cleanup();
  }
});

function writeRunnerSource() {
  // Copy the real runner into the fixture so the fixture stays isolated.
  return readFileSync(runner, 'utf8');
}
