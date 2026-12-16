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
        'user.email=test@example.com',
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
