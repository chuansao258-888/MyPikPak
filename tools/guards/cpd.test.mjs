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

const here = path.dirname(fileURLToPath(import.meta.url));
const cpd = path.join(here, 'cpd-diff.mjs');
const repoRoot = path.resolve(here, '..', '..');
const jscpdBin = path.join(repoRoot, 'ui', 'node_modules', 'jscpd', 'bin', 'jscpd');
const BASELINE_REL = 'tools/guards/cpd-baseline.json';

const DUPLICATE_TS = `export function computeTotals(items: number[]): number {
  let total = 0;
  for (const item of items) {
    if (item > 0) {
      total += item;
    } else {
      total -= item;
    }
  }
  const normalized = total * 2 + 10;
  const capped = Math.min(1000, Math.max(0, normalized));
  return capped;
}
`;

// Recorded jscpd token scores for the threshold calibration corpus (MIN_TOKENS = 50).
// below-threshold: 49 mild tokens -> not reported; above-threshold: 54 mild tokens -> reported.
const BELOW_THRESHOLD_TS = `export function scaleRange(n: number): number {
  const limit = 100;
  const floor = 1;
  if (n > limit) {
    return limit;
  }
  if (n < floor) {
    return floor;
  }
  return n * 2;
}
`;

const ABOVE_THRESHOLD_TS = `export function scaleRange(n: number): number {
  const limit = 100;
  const floor = 1;
  const step = 2;
  if (n > limit) {
    return limit;
  }
  if (n < floor) {
    return floor;
  }
  return n * step;
}
`;

const THRESHOLD_CORPUS = [
  { name: 'below-threshold', tokens: 91, flagged: false, source: BELOW_THRESHOLD_TS },
  { name: 'above-threshold', tokens: 101, flagged: true, source: ABOVE_THRESHOLD_TS },
];

function writeFixtureFile(dir, rel, content) {
  const full = path.join(dir, rel);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content);
}

function makeFixture() {
  return mkdtempSync(path.join(tmpdir(), 'cpd-diff-'));
}

function runCpd(dir, ...args) {
  return spawnSync(process.execPath, [cpd, ...args], {
    cwd: dir,
    encoding: 'utf8',
  });
}

function runCpdWithEnv(dir, args, env) {
  return spawnSync(process.execPath, [cpd, ...args], {
    cwd: dir,
    encoding: 'utf8',
    env: { ...process.env, ...env },
  });
}

function runGit(dir, ...args) {
  return spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8' });
}

test('cpd_flags_new_clone', () => {
  const dir = makeFixture();
  try {
    assert.equal(runGit(dir, '-c', 'core.autocrlf=false', 'init', '-q').status, 0);
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify({ clones: [] }, null, 2)}\n`
    );
    assert.equal(
      runGit(
        dir,
        'add',
        'ui/src/features/a.ts',
        'ui/src/features/b.ts',
        BASELINE_REL
      ).status,
      0
    );

    const res = runCpd(dir, '--check', '--staged');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL CPD /);
    assert.match(res.stdout, /ui\/src\/features\/[ab]\.ts:\d+-\d+/);
    assert.match(res.stdout, /ui\/src\/features\/a\.ts:\d+-\d+/);
    assert.match(res.stdout, /ui\/src\/features\/b\.ts:\d+-\d+/);
    assert.match(res.stdout, /fix: /);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_ignores_baseline_clone', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);

    const write = runCpd(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const baseline = JSON.parse(readFileSync(path.join(dir, BASELINE_REL), 'utf8'));
    assert.ok(baseline.clones.length >= 1);
    assert.ok(baseline.clones.every((clone) => typeof clone.hash === 'string'));

    const check = runCpd(dir, '--check');
    assert.equal(check.status, 0, check.stdout + check.stderr);
    assert.match(check.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_skips_tests_dir', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/tests/dup-a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/tests/dup-b.ts', DUPLICATE_TS);
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify({ clones: [] }, null, 2)}\n`
    );

    const res = runCpd(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('staged_mode_uses_index_baseline', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);
    const write = runCpd(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const raisedBaseline = readFileSync(path.join(dir, BASELINE_REL), 'utf8');
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify({ clones: [] }, null, 2)}\n`
    );
    assert.equal(runGit(dir, '-c', 'core.autocrlf=false', 'init', '-q').status, 0);
    assert.equal(
      runGit(
        dir,
        'add',
        'ui/src/features/a.ts',
        'ui/src/features/b.ts',
        BASELINE_REL
      ).status,
      0
    );
    writeFixtureFile(dir, BASELINE_REL, raisedBaseline);
    const res = runCpd(dir, '--check', '--staged');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL CPD /);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('line_shift_above_baseline_clone_passes', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);
    const write = runCpd(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    writeFixtureFile(
      dir,
      'ui/src/features/a.ts',
      `// shifted line 1\n// shifted line 2\n// shifted line 3\n${DUPLICATE_TS}`
    );
    const res = runCpd(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('shrink_refreshes_shifted_clone_keys', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);
    const write = runCpd(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    writeFixtureFile(
      dir,
      'ui/src/features/a.ts',
      `// shifted line 1\n// shifted line 2\n// shifted line 3\n${DUPLICATE_TS}`
    );
    const shrink = runCpd(dir, '--shrink');
    assert.equal(shrink.status, 0, shrink.stdout + shrink.stderr);
    const baseline = JSON.parse(readFileSync(path.join(dir, BASELINE_REL), 'utf8'));
    assert.ok(baseline.clones.length >= 1);
    const shifted = baseline.clones.find(
      (clone) => clone.first.file === 'ui/src/features/a.ts'
    );
    assert.ok(shifted);
    assert.equal(shifted.first.start, 4);
    assert.ok(shifted.first.end > 13);
    assert.match(shifted.hash, /^[0-9a-f]{16}$/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_excludes_same_file_self_clone', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/self.ts', `${DUPLICATE_TS}\n${DUPLICATE_TS}`);
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify({ clones: [] }, null, 2)}\n`
    );
    const res = runCpd(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('invalid_threshold_fails_closed', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify({ clones: [] }, null, 2)}\n`
    );
    for (const bad of ['NaN', '0', '-5', 'Infinity', '']) {
      const res = runCpdWithEnv(dir, ['--check'], { CPD_MIN_TOKENS: bad });
      assert.equal(res.status, 1, `CPD_MIN_TOKENS=${bad}: ${res.stdout}${res.stderr}`);
      assert.match(res.stderr, /CPD_MIN_TOKENS must be a finite positive number/);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('gated_check_ignores_env_threshold_override', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify({ clones: [] }, null, 2)}\n`
    );
    const res = runCpdWithEnv(dir, ['--check'], { CPD_MIN_TOKENS: '999999' });
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL CPD /);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('threshold_boundary_corpus', () => {
  for (const entry of THRESHOLD_CORPUS) {
    const dir = makeFixture();
    try {
      const corpusRoot = path.join(dir, 'ui/src/features/corpus');
      writeFixtureFile(dir, 'ui/src/features/corpus/a.ts', entry.source);
      writeFixtureFile(dir, 'ui/src/features/corpus/b.ts', entry.source);
      writeFixtureFile(
        dir,
        BASELINE_REL,
        `${JSON.stringify({ clones: [] }, null, 2)}\n`
      );

      const outDir = mkdtempSync(path.join(tmpdir(), 'cpd-corpus-'));
      try {
        const measure = spawnSync(
          process.execPath,
          [
            jscpdBin,
            '--min-tokens',
            '1',
            '--min-lines',
            '5',
            '--format',
            'typescript',
            '--reporters',
            'json',
            '--output',
            outDir,
            '--silent',
            '--noTips',
            '.',
          ],
          { cwd: corpusRoot, encoding: 'utf8' }
        );
        assert.equal(measure.status, 0, measure.stdout + measure.stderr);
        const report = JSON.parse(
          readFileSync(path.join(outDir, 'jscpd-report.json'), 'utf8')
        );
        const measured = report.duplicates.reduce(
          (max, duplicate) => Math.max(max, Number(duplicate.tokens)),
          0
        );
        assert.equal(
          measured,
          entry.tokens,
          `recorded token score for ${entry.name}`
        );
      } finally {
        rmSync(outDir, { recursive: true, force: true });
      }

      const res = runCpd(dir, '--check');
      if (entry.flagged) {
        assert.equal(res.status, 1, res.stdout + res.stderr);
        assert.match(
          res.stdout,
          /GATE FAIL CPD ui\/src\/features\/corpus\/a\.ts:\d+-\d+ <-> ui\/src\/features\/corpus\/b\.ts:\d+-\d+/
        );
        assert.match(res.stdout, new RegExp(`\\(tokens ${entry.tokens}\\)`));
      } else {
        assert.equal(res.status, 0, res.stdout + res.stderr);
        assert.match(res.stdout, /GATE OK/);
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
});

test('cpd_pure_move_is_not_new', () => {
  const dir = makeFixture();
  try {
    assert.equal(runGit(dir, '-c', 'core.autocrlf=false', 'init', '-q').status, 0);
    assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
    assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
    writeFixtureFile(dir, 'ui/src/features/old/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/old/b.ts', DUPLICATE_TS);
    const write = runCpd(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    assert.equal(runGit(dir, 'add', '.').status, 0);
    assert.equal(runGit(dir, 'commit', '-q', '-m', 'init').status, 0);

    mkdirSync(path.join(dir, 'ui/src/features/moved'), { recursive: true });
    assert.equal(
      runGit(
        dir,
        'mv',
        'ui/src/features/old/b.ts',
        'ui/src/features/moved/b.ts'
      ).status,
      0
    );
    const res = runCpd(dir, '--check', '--staged');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_real_new_clone_fails', () => {
  const dir = makeFixture();
  try {
    assert.equal(runGit(dir, '-c', 'core.autocrlf=false', 'init', '-q').status, 0);
    assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
    assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
    writeFixtureFile(dir, 'ui/src/features/base.ts', 'export const value = 1;\n');
    const write = runCpd(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    assert.equal(runGit(dir, 'add', '.').status, 0);
    assert.equal(runGit(dir, 'commit', '-q', '-m', 'init').status, 0);

    writeFixtureFile(dir, 'ui/src/features/c.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/d.ts', DUPLICATE_TS);
    assert.equal(
      runGit(dir, 'add', 'ui/src/features/c.ts', 'ui/src/features/d.ts').status,
      0
    );
    const res = runCpd(dir, '--check', '--staged');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL CPD /);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_baseline_conversion_does_not_grow', () => {
  const dir = makeFixture();
  try {
    writeFixtureFile(dir, 'ui/src/features/a.ts', DUPLICATE_TS);
    writeFixtureFile(dir, 'ui/src/features/b.ts', DUPLICATE_TS);
    const write = runCpd(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const produced = JSON.parse(readFileSync(path.join(dir, BASELINE_REL), 'utf8'));
    assert.ok(produced.clones.length >= 1);
    const legacyClones = produced.clones.map(({ key, ...rest }) => rest);
    assert.ok(legacyClones.every((clone) => clone.key === undefined));
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify({ clones: legacyClones }, null, 2)}\n`
    );

    const shrink = runCpd(dir, '--shrink');
    assert.equal(shrink.status, 0, shrink.stdout + shrink.stderr);
    const converted = JSON.parse(readFileSync(path.join(dir, BASELINE_REL), 'utf8'));
    assert.ok(converted.clones.length <= legacyClones.length);
    assert.ok(converted.clones.length >= 1);
    for (const clone of converted.clones) {
      assert.match(clone.key, /^[0-9a-f]{16}\|[0-9a-f]{16}$/);
    }
    const check = runCpd(dir, '--check');
    assert.equal(check.status, 0, check.stdout + check.stderr);
    assert.match(check.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

const RUST_SIGNATURE = `    fn query_generations_sorted(
        &self,
        account: &str,
        generations: &[i64],
        folded_keyword: &str,
        filter: Option<SearchFilter>,
        sort: SearchSortSpec,
        after: Option<&SearchSortKey>,
        limit: u64,
    ) -> Result<(Vec<IndexedRow>, bool), DomainError> {
`;

const RUST_SHARED_BODY = `        let mut total = 0u64;
        for item in generations.iter() {
            if *item > 0 {
                total += *item as u64;
            } else {
                total += 1;
            }
        }
        let normalized = total * 2 + 10;
        let capped = normalized.min(1000).max(0);
        Ok((Vec::with_capacity(capped as usize), sort.is_valid() && filter.is_some() && after.is_none() && limit > 0))
`;

function rustFixture(body) {
  const dir = makeFixture();
  assert.equal(runGit(dir, '-c', 'core.autocrlf=false', 'init', '-q').status, 0);
  writeFixtureFile(dir, 'crates/core/src/base.rs', 'pub const VALUE: u32 = 1;\n');
  const write = runCpd(dir, '--write-baseline');
  assert.equal(write.status, 0, write.stdout + write.stderr);
  writeFixtureFile(dir, 'crates/core/src/ports.rs', `pub trait Store {\n${RUST_SIGNATURE}${body.trait}    }\n}\n`);
  writeFixtureFile(dir, 'crates/storage/src/store_impl.rs', `impl Store for Sqlite {\n${RUST_SIGNATURE}${body.impl}    }\n}\n`);
  return dir;
}

test('cpd_rust_trait_impl_signature_mirror_is_not_a_clone', () => {
  const dir = rustFixture({
    trait: '        self.default_query(account, generations)\n',
    impl: '        self.store_query(account, generations, folded_keyword, filter, sort, after, limit)\n',
  });
  try {
    const res = runCpd(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

const RUST_SHARED_IMPORTS = `use std::collections::{HashMap, VecDeque};
use mypikpak_core::transfers::ports::{Clock, TransferFuture, TransferRemote};
use mypikpak_domain::{
    drive::{DriveEntry, EntryCategory, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
    transfers::{
        ChunkFuture, ChunkSource, DownloadSource, DownloadSourceKind, DownloadSourceToken,
        DownloadStream, FolderItem, FolderPage, FolderCursor, FolderRequest,
    },
};

`;

function rustImportFixture(tail) {
  const dir = makeFixture();
  assert.equal(runGit(dir, '-c', 'core.autocrlf=false', 'init', '-q').status, 0);
  writeFixtureFile(dir, 'crates/core/src/base.rs', 'pub const VALUE: u32 = 1;\n');
  const write = runCpd(dir, '--write-baseline');
  assert.equal(write.status, 0, write.stdout + write.stderr);
  writeFixtureFile(dir, 'crates/fake/src/download.rs', `${RUST_SHARED_IMPORTS}${tail.fake}`);
  writeFixtureFile(dir, 'crates/real/src/download.rs', `${RUST_SHARED_IMPORTS}${tail.real}`);
  return dir;
}

test('cpd_rust_shared_import_list_is_not_a_clone', () => {
  const dir = rustImportFixture({
    fake: 'pub struct FakeRemote;\n',
    real: 'pub struct LiveRemote { client: Client }\n',
  });
  try {
    const res = runCpd(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_rust_copied_body_after_shared_imports_still_fails', () => {
  const body = `fn total(generations: &[i64], sort: Sort, filter: Option<u8>, after: Option<u8>, limit: u32) -> Result<(Vec<u8>, bool), ()> {\n${RUST_SHARED_BODY}}\n`;
  const dir = rustImportFixture({ fake: body, real: body });
  try {
    const res = runCpd(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL CPD /);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('cpd_rust_copied_body_behind_same_signature_still_fails', () => {
  const dir = rustFixture({ trait: RUST_SHARED_BODY, impl: RUST_SHARED_BODY });
  try {
    const res = runCpd(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL CPD /);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
