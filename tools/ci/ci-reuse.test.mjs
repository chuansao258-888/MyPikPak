import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import {
  decideLanes,
  E2E_SHARD_JOB_NAMES,
  E2E_SHARDS_FULL,
  isScopedE2eFile,
  laneIgnores,
  LANES,
  MAX_ELIGIBLE_RUNS,
} from './ci-reuse.mjs';
import { defaultGetJobs, defaultListCiRuns } from './github-runs.mjs';
import { isCiToolsFile } from './release-policy.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const REPO = 'example/repo';
const SHA_A = 'a'.repeat(40);
const SHA_B = 'b'.repeat(40);
const SHA_C = 'c'.repeat(40);
const TAG_SHA = '9'.repeat(40);

function makeRun(id, sha, overrides = {}) {
  return {
    id,
    path: '.github/workflows/ci.yml',
    event: 'push',
    repository: { full_name: REPO },
    head_repository: { full_name: REPO },
    head_branch: 'master',
    head_sha: sha,
    run_attempt: 1,
    run_started_at: new Date(Date.UTC(2026, 11, 30, 0, id)).toISOString(),
    html_url: `https://github.com/${REPO}/actions/runs/${id}`,
    ...overrides,
  };
}

function makeAllJobs(attempt = 1, overrides = {}) {
  const names = [
    'UI unit',
    'UI visual',
    ...E2E_SHARD_JOB_NAMES,
    'Rust full',
    'Windows app build',
  ];
  return names.map((name) => ({
    name,
    run_attempt: attempt,
    status: 'completed',
    conclusion: 'success',
    ...(overrides[name] ?? {}),
  }));
}

function runDecision(options = {}) {
  const runs = options.runs ?? [];
  const jobsByRun = options.jobsByRun ?? new Map();
  const filesByCommit = options.filesByCommit ?? new Map();
  const ancestors = options.ancestors ?? null;
  return decideLanes({
    base: options.base ?? SHA_A,
    repo: REPO,
    ownRunId: options.ownRunId ?? '9999',
    runs,
    getJobs: options.getJobs ?? ((run) => jobsByRun.get(run.id) ?? makeAllJobs(run.run_attempt)),
    isAncestor: options.isAncestor ?? ((sha) => (ancestors ? ancestors.has(sha) : true)),
    filesSince: options.filesSince ?? ((sha) => filesByCommit.get(sha) ?? []),
    isMeta: options.isMeta ?? (() => false),
    nearestTag: options.nearestTag ?? (() => TAG_SHA),
    log: options.log ?? (() => {}),
  });
}

test('CRU-02 evidence skips own run, non-ancestors, cancelled, skipped, doubled and wrong attempt', () => {
  const runs = [
    makeRun(106, SHA_C), // own run id, all green
    makeRun(105, SHA_C, { event: 'pull_request' }),
    makeRun(104, SHA_C, { event: 'workflow_dispatch' }),
    makeRun(103, SHA_C, { head_branch: 'feat/other' }),
    makeRun(102, SHA_C, { head_repository: { full_name: 'fork/repo' } }),
    makeRun(99, SHA_B), // not an ancestor
    makeRun(98, SHA_A), // rust cancelled, unit doubled, visual wrong attempt, e2e scoped (1 shard)
    makeRun(97, SHA_A), // valid full evidence
  ];
  const jobsByRun = new Map([
    [98, [
      { name: 'UI unit', run_attempt: 1, status: 'completed', conclusion: 'success' },
      { name: 'UI unit', run_attempt: 1, status: 'completed', conclusion: 'success' },
      { name: 'UI visual', run_attempt: 2, status: 'completed', conclusion: 'success' },
      { name: 'E2E shard 1', run_attempt: 1, status: 'completed', conclusion: 'success' },
      { name: 'Rust full', run_attempt: 1, status: 'completed', conclusion: 'cancelled' },
      { name: 'Windows app build', run_attempt: 1, status: 'completed', conclusion: 'skipped' },
    ]],
    [97, makeAllJobs(1)],
  ]);
  const res = runDecision({
    ownRunId: '106',
    runs,
    jobsByRun,
    ancestors: new Set([SHA_A, SHA_C]),
    filesByCommit: new Map([[SHA_A, ['README.md']]]),
  });
  for (const lane of LANES) {
    assert.equal(res.lanes[lane].run, false, lane);
    assert.equal(res.lanes[lane].commit, SHA_A, lane);
    assert.match(res.lanes[lane].runUrl, /\/runs\/97$/);
  }
});

test('CRU-02 stops after reading at most 30 eligible runs', () => {
  const runs = Array.from({ length: 40 }, (_, i) => makeRun(100 - i, SHA_A));
  let calls = 0;
  const res = runDecision({
    runs,
    getJobs: () => {
      calls += 1;
      return [{ name: 'UI unit', run_attempt: 1, status: 'completed', conclusion: 'skipped' }];
    },
  });
  assert.equal(calls, MAX_ELIGIBLE_RUNS);
  for (const lane of LANES) assert.equal(res.lanes[lane].run, true);
});

test('CRU-02 jobs count mismatch causes every lane to run', () => {
  const res = runDecision({
    runs: [makeRun(50, SHA_A)],
    getJobs: () =>
      defaultGetJobs({
        repo: REPO,
        runId: 50,
        attempt: 1,
        run: () => ({
          status: 0,
          stdout: JSON.stringify({
            total_count: 5,
            jobs: makeAllJobs(1).slice(0, 2),
          }),
        }),
      }),
  });
  for (const lane of LANES) {
    assert.equal(res.lanes[lane].run, true);
    assert.match(res.lanes[lane].reason, /incomplete/);
  }
});

test('CRU-03 laneIgnores table and PR-3 plan scripts', () => {
  const planScripts = [
    'tools/ci/ci-tier.mjs',
    'tools/ci/ci-base.mjs',
    'tools/ci/ci-config.mjs',
    'tools/ci/ci-reuse.mjs',
    'tools/ci/github-runs.mjs',
    'tools/ci/release-policy.mjs',
    'tools/ci/e2e-last-failed.mjs',
    'tools/ci/rust-parts.mjs',
    'tools/ci/e2e-shards.mjs',
  ];
  for (const file of planScripts) {
    assert.equal(isCiToolsFile(file), false, `not ci-tools: ${file}`);
    for (const lane of LANES) {
      if (lane === 'app') continue;
      assert.equal(laneIgnores(lane, file), false, `${lane} must not ignore ${file}`);
    }
  }
  assert.equal(isCiToolsFile('tools/ci/e2e-durations.json'), true);
  for (const file of ['.github/workflows/ci.yml', '.github/actions/setup/action.yml', '.github/actions/ui-browser/action.yml']) {
    for (const lane of LANES) {
      assert.equal(laneIgnores(lane, file), false, `${lane} must not ignore ${file}`);
    }
  }

  // Common ignored
  for (const lane of ['unit', 'visual', 'e2e', 'rust']) {
    assert.equal(laneIgnores(lane, 'README.md'), true);
    assert.equal(laneIgnores(lane, 'NOTES.md'), true);
    assert.equal(laneIgnores(lane, 'tools/ci/release.mjs'), true);
  }

  // Unknown file always matters
  for (const lane of ['unit', 'visual', 'e2e', 'rust']) {
    assert.equal(laneIgnores(lane, 'mystery/file.xyz'), false);
  }

  // Per-lane examples
  assert.equal(laneIgnores('unit', 'tools/visual/approved.json'), true);
  assert.equal(laneIgnores('visual', 'crates/core/src/lib.rs'), true);
  assert.equal(laneIgnores('e2e', 'crates/core/src/lib.rs'), true);
  assert.equal(laneIgnores('e2e', 'ui/tests/unit/foo.test.ts'), true);
  assert.equal(laneIgnores('rust', 'ui/src/features/files/Files.tsx'), true);
  assert.equal(laneIgnores('rust', 'ui/src/ipc/generated/bindings.ts'), false);
  assert.equal(laneIgnores('rust', 'ui/src/components/styles/tokens.css'), false);
});

test('CRU-03 scenario checks: approval only, one Rust file, e2e spec only, plan script', () => {
  const approval = runDecision({
    runs: [makeRun(10, SHA_A)],
    filesByCommit: new Map([[SHA_A, ['tools/visual/approved.json']]]),
  });
  assert.equal(approval.lanes.visual.run, true);
  assert.equal(approval.lanes.unit.run, false);
  assert.equal(approval.lanes.e2e.run, false);
  assert.equal(approval.lanes.rust.run, false);
  assert.equal(approval.lanes.app.run, false);

  const rustFile = runDecision({
    runs: [makeRun(10, SHA_A)],
    filesByCommit: new Map([[SHA_A, ['crates/core/src/lib.rs']]]),
  });
  assert.equal(rustFile.lanes.unit.run, true);
  assert.equal(rustFile.lanes.rust.run, true);
  assert.equal(rustFile.lanes.visual.run, false);
  assert.equal(rustFile.lanes.e2e.run, false);
  assert.equal(rustFile.lanes.app.run, false);

  const specOnly = runDecision({
    runs: [makeRun(10, SHA_A)],
    filesByCommit: new Map([[SHA_A, ['ui/tests/e2e/m2-browse.spec.ts']]]),
  });
  assert.equal(specOnly.lanes.unit.run, true);
  assert.equal(specOnly.lanes.e2e.run, true);
  assert.equal(specOnly.e2eScope, 'scoped');
  assert.equal(specOnly.e2eBase, SHA_A);
  assert.equal(specOnly.lanes.visual.run, false);
  assert.equal(specOnly.lanes.rust.run, false);
  assert.equal(specOnly.lanes.app.run, false);

  const planScript = runDecision({
    runs: [makeRun(10, SHA_A)],
    filesByCommit: new Map([[SHA_A, ['tools/ci/ci-reuse.mjs']]]),
  });
  for (const lane of ['unit', 'visual', 'e2e', 'rust']) {
    assert.equal(planScript.lanes[lane].run, true);
  }
});

test('CRU-04 red Rust then README-only push still runs Rust', () => {
  const res = runDecision({
    runs: [
      makeRun(20, SHA_B),
      makeRun(10, SHA_A),
    ],
    jobsByRun: new Map([
      [20, makeAllJobs(1, { 'Rust full': { conclusion: 'failure' } })],
      [10, makeAllJobs(1)],
    ]),
    filesByCommit: new Map([
      [SHA_B, ['README.md']],
      [SHA_A, ['README.md']],
    ]),
  });
  assert.equal(res.lanes.rust.run, true);
  assert.equal(res.lanes.rust.commit, SHA_B);
  assert.equal(res.lanes.unit.run, false);
});

test('CRU-04 success at A, failure at B, revert to A content still runs', () => {
  const res = runDecision({
    runs: [
      makeRun(20, SHA_B),
      makeRun(10, SHA_A),
    ],
    jobsByRun: new Map([
      [20, makeAllJobs(1, { 'UI unit': { conclusion: 'failure' } })],
      [10, makeAllJobs(1)],
    ]),
    filesByCommit: new Map([
      [SHA_B, ['crates/core/src/lib.rs']],
      [SHA_A, []], // reverted to A's content
    ]),
  });
  assert.equal(res.lanes.unit.run, true);
  assert.equal(res.lanes.unit.commit, SHA_B);
});

test('CRU-05 visualBase uses last success commit, else nearest tag', () => {
  const withSuccess = runDecision({
    runs: [makeRun(10, SHA_A)],
    filesByCommit: new Map([[SHA_A, ['ui/src/App.tsx']]]),
  });
  assert.equal(withSuccess.visualBase, SHA_A);

  const noEvidence = runDecision({
    runs: [],
    nearestTag: () => TAG_SHA,
  });
  assert.equal(noEvidence.visualBase, TAG_SHA);
});

test('CRU-06 e2eScope is scoped only for scoped files since last full success', () => {
  const scoped = runDecision({
    runs: [makeRun(10, SHA_A)],
    filesByCommit: new Map([[SHA_A, ['ui/src/features/duplicates/Dup.tsx']]]),
  });
  assert.equal(scoped.lanes.e2e.run, true);
  assert.equal(scoped.e2eScope, 'scoped');
  assert.equal(scoped.e2eBase, SHA_A);

  const fullShared = runDecision({
    runs: [makeRun(10, SHA_A)],
    filesByCommit: new Map([[SHA_A, ['ui/src/components/Button.tsx']]]),
  });
  assert.equal(fullShared.e2eScope, 'full');
  assert.equal(fullShared.e2eBase, SHA_A);
});

test('CRU-07 exception during reading falls back to running every lane', () => {
  const logs = [];
  const res = runDecision({
    runs: () => {
      throw new Error('gh unavailable');
    },
    nearestTag: () => TAG_SHA,
    log: (line) => logs.push(line),
  });
  for (const lane of LANES) {
    assert.equal(res.lanes[lane].run, true);
    assert.match(res.lanes[lane].reason, /gh unavailable/);
  }
  assert.equal(res.e2eScope, 'full');
  assert.equal(res.visualBase, TAG_SHA);
  assert.ok(logs.length > 0);
});

test('CRU-03 the symbol catalogue runs no lane and nothing but the guards reads it', () => {
  for (const lane of LANES) {
    assert.equal(laneIgnores(lane, 'tools/guards/reuse-catalog.json'), true, lane);
  }
  assert.equal(laneIgnores('rust', 'tools/guards/foundation-baseline.json'), false);
  const readers = ['crates', 'ui/src', 'ui/preview', 'ui/tests', 'tools/api-probe', 'tools/visual']
    .flatMap((dir) => walkFiles(path.join(ROOT, dir)))
    .filter((file) => /\.(?:rs|toml|ts|tsx|mjs|js|json|ps1)$/.test(file))
    .filter((file) => fs.readFileSync(file, 'utf8').includes('reuse-catalog'));
  assert.deepEqual(readers, []);
});

test('O-1 unit does not ignore ui/tests/e2e files', () => {
  assert.equal(laneIgnores('unit', 'ui/tests/e2e/m2-browse.spec.ts'), false);
  assert.equal(laneIgnores('unit', 'ui/tests/unit/foo.test.ts'), false);
});

test('O-2 int run counts as evidence for master and ordering uses run_started_at', () => {
  const runs = [
    makeRun(10, SHA_B, {
      head_branch: 'int/ci-check',
      run_started_at: '2026-12-30T10:00:00Z',
    }),
    makeRun(99, SHA_A, {
      head_branch: 'master',
      run_started_at: '2026-12-30T09:00:00Z',
    }),
  ];
  const res = runDecision({
    runs,
    jobsByRun: new Map([
      [10, makeAllJobs(1, { 'Rust full': { conclusion: 'failure' } })],
      [99, makeAllJobs(1)],
    ]),
    filesByCommit: new Map([
      [SHA_B, []],
      [SHA_A, []],
    ]),
  });
  // Run 10 has newer run_started_at even though id 10 < 99.
  assert.equal(res.lanes.rust.run, true);
  assert.equal(res.lanes.rust.commit, SHA_B);
  assert.equal(res.lanes.unit.run, false);
  assert.equal(res.lanes.unit.commit, SHA_B);
});

test('O-3 no visual evidence compares against nearest release tag', () => {
  const res = runDecision({
    base: SHA_B,
    runs: [makeRun(10, SHA_A)],
    jobsByRun: new Map([
      [10, makeAllJobs(1).filter((j) => j.name !== 'UI visual')],
    ]),
    nearestTag: () => TAG_SHA,
  });
  assert.equal(res.lanes.visual.run, true);
  assert.equal(res.visualBase, TAG_SHA);
});

test('O-5 app lane depends on .github/actions/package/**', () => {
  assert.equal(laneIgnores('app', '.github/actions/package/action.yml'), false);
  assert.equal(laneIgnores('app', 'README.md'), true);
  const res = runDecision({
    runs: [makeRun(10, SHA_A)],
    filesByCommit: new Map([[SHA_A, ['.github/actions/package/action.yml']]]),
  });
  assert.equal(res.lanes.app.run, true);
  assert.equal(res.lanes.unit.run, false);
  assert.equal(res.lanes.rust.run, false);
});

test('O-6 failed full e2e newer than success forces full e2e', () => {
  const res = runDecision({
    runs: [
      makeRun(20, SHA_B),
      makeRun(10, SHA_A),
    ],
    jobsByRun: new Map([
      [20, makeAllJobs(1, { 'E2E shard 2': { conclusion: 'failure' } })],
      [10, makeAllJobs(1)],
    ]),
    filesByCommit: new Map([
      [SHA_B, ['ui/tests/e2e/m2-browse.spec.ts']],
      [SHA_A, ['ui/tests/e2e/m2-browse.spec.ts']],
    ]),
  });
  assert.equal(res.lanes.e2e.run, true);
  assert.equal(res.e2eScope, 'full');
});

test('F1 failed shard or doubled single job stays failed regardless of other jobs and order', () => {
  for (const other of [
    { status: 'completed', conclusion: 'cancelled' },
    { status: 'completed', conclusion: 'skipped' },
    { status: 'in_progress', conclusion: null },
  ]) {
    for (const failConclusion of ['failure', 'timed_out']) {
      // Failure after cancelled/skipped/unfinished
      const resAfter = runDecision({
        runs: [makeRun(20, SHA_B), makeRun(10, SHA_A)],
        jobsByRun: new Map([
          [20, makeAllJobs(1, {
            'E2E shard 1': other,
            'E2E shard 4': { conclusion: failConclusion },
          })],
          [10, makeAllJobs(1)],
        ]),
        filesByCommit: new Map([[SHA_B, []], [SHA_A, []]]),
      });
      assert.equal(resAfter.lanes.e2e.run, true, `after ${other.conclusion}/${failConclusion}`);
      assert.equal(resAfter.e2eScope, 'full', `after ${other.conclusion}/${failConclusion}`);
      assert.equal(resAfter.lanes.e2e.commit, SHA_B);

      // Failure before cancelled/skipped/unfinished
      const resBefore = runDecision({
        runs: [makeRun(20, SHA_B), makeRun(10, SHA_A)],
        jobsByRun: new Map([
          [20, makeAllJobs(1, {
            'E2E shard 1': { conclusion: failConclusion },
            'E2E shard 4': other,
          })],
          [10, makeAllJobs(1)],
        ]),
        filesByCommit: new Map([[SHA_B, []], [SHA_A, []]]),
      });
      assert.equal(resBefore.lanes.e2e.run, true, `before ${other.conclusion}/${failConclusion}`);
      assert.equal(resBefore.e2eScope, 'full', `before ${other.conclusion}/${failConclusion}`);
      assert.equal(resBefore.lanes.e2e.commit, SHA_B);
    }
  }

  // Doubled single job: any failed one makes the run failed regardless of order
  for (const jobs of [
    [
      { name: 'Rust full', run_attempt: 1, status: 'completed', conclusion: 'success' },
      { name: 'Rust full', run_attempt: 1, status: 'completed', conclusion: 'failure' },
    ],
    [
      { name: 'Rust full', run_attempt: 1, status: 'completed', conclusion: 'timed_out' },
      { name: 'Rust full', run_attempt: 1, status: 'completed', conclusion: 'cancelled' },
    ],
  ]) {
    const res = runDecision({
      runs: [makeRun(20, SHA_B), makeRun(10, SHA_A)],
      jobsByRun: new Map([
        [20, jobs],
        [10, makeAllJobs(1)],
      ]),
      filesByCommit: new Map([[SHA_B, []], [SHA_A, []]]),
    });
    assert.equal(res.lanes.rust.run, true);
    assert.equal(res.lanes.rust.commit, SHA_B);
  }
});

test('F2 scoped e2e failure forces e2e run with O-6 scope and newer scoped success clears only scoped failure', () => {
  const scopedFailJobs = [
    ...makeAllJobs(1).filter((j) => !j.name.startsWith('E2E shard ')),
    { name: 'E2E shard 1', run_attempt: 1, status: 'completed', conclusion: 'failure' },
  ];
  const scopedSuccessJobs = [
    ...makeAllJobs(1).filter((j) => !j.name.startsWith('E2E shard ')),
    { name: 'E2E shard 1', run_attempt: 1, status: 'completed', conclusion: 'success' },
  ];

  // Scoped failure + older full success with scoped file -> forced run, scoped scope
  const forcedScoped = runDecision({
    runs: [makeRun(20, SHA_B), makeRun(10, SHA_A)],
    jobsByRun: new Map([[20, scopedFailJobs], [10, makeAllJobs(1)]]),
    filesByCommit: new Map([[SHA_A, ['ui/tests/e2e/m2-browse.spec.ts']]]),
  });
  assert.equal(forcedScoped.lanes.e2e.run, true);
  assert.equal(forcedScoped.lanes.e2e.commit, SHA_B);
  assert.equal(forcedScoped.e2eScope, 'scoped');
  assert.equal(forcedScoped.e2eBase, SHA_A);

  // Scoped failure + older full success with NO files -> forced run, full scope
  const forcedNoFiles = runDecision({
    runs: [makeRun(20, SHA_B), makeRun(10, SHA_A)],
    jobsByRun: new Map([[20, scopedFailJobs], [10, makeAllJobs(1)]]),
    filesByCommit: new Map([[SHA_A, []]]),
  });
  assert.equal(forcedNoFiles.lanes.e2e.run, true);
  assert.equal(forcedNoFiles.e2eScope, 'full');

  // Scoped failure + older full failure -> forced run, full scope
  const forcedFullFail = runDecision({
    runs: [makeRun(30, SHA_C), makeRun(20, SHA_B), makeRun(10, SHA_A)],
    jobsByRun: new Map([
      [30, scopedFailJobs],
      [20, makeAllJobs(1, { 'E2E shard 2': { conclusion: 'failure' } })],
      [10, makeAllJobs(1)],
    ]),
    filesByCommit: new Map([[SHA_A, ['ui/tests/e2e/m2-browse.spec.ts']]]),
  });
  assert.equal(forcedFullFail.lanes.e2e.run, true);
  assert.equal(forcedFullFail.e2eScope, 'full');

  // Scoped failure + NO older full success -> forced run, full scope
  const forcedNoOlder = runDecision({
    runs: [makeRun(20, SHA_B)],
    jobsByRun: new Map([[20, scopedFailJobs]]),
  });
  assert.equal(forcedNoOlder.lanes.e2e.run, true);
  assert.equal(forcedNoOlder.e2eScope, 'full');

  // Newer scoped success clears older scoped failure; scoped success itself is not evidence
  const clearedByScopedSuccess = runDecision({
    runs: [makeRun(30, SHA_C), makeRun(20, SHA_B), makeRun(10, SHA_A)],
    jobsByRun: new Map([
      [30, scopedSuccessJobs],
      [20, scopedFailJobs],
      [10, makeAllJobs(1)],
    ]),
    filesByCommit: new Map([[SHA_A, ['README.md']]]),
  });
  assert.equal(clearedByScopedSuccess.lanes.e2e.run, false);
  assert.equal(clearedByScopedSuccess.lanes.e2e.commit, SHA_A);

  // Scoped success does NOT clear an older full failure
  const fullFailStillRuns = runDecision({
    runs: [makeRun(30, SHA_C), makeRun(20, SHA_B), makeRun(10, SHA_A)],
    jobsByRun: new Map([
      [30, scopedSuccessJobs],
      [20, makeAllJobs(1, { 'E2E shard 3': { conclusion: 'failure' } })],
      [10, makeAllJobs(1)],
    ]),
    filesByCommit: new Map([[SHA_A, ['ui/tests/e2e/m2-browse.spec.ts']]]),
  });
  assert.equal(fullFailStillRuns.lanes.e2e.run, true);
  assert.equal(fullFailStillRuns.e2eScope, 'full');
  assert.equal(fullFailStillRuns.lanes.e2e.commit, SHA_B);
});

test('F3 E2E_SHARD_JOB_NAMES derives from E2E_SHARDS_FULL and SCOPED_UNIT is dropped', () => {
  assert.equal(E2E_SHARD_JOB_NAMES.length, E2E_SHARDS_FULL);
  assert.deepEqual(
    E2E_SHARD_JOB_NAMES,
    Array.from({ length: E2E_SHARDS_FULL }, (_, i) => `E2E shard ${i + 1}`)
  );
  assert.equal(isScopedE2eFile('ui/tests/unit/foo.test.ts'), false);
  assert.equal(isScopedE2eFile('ui/tests/e2e/m2-browse.spec.ts'), true);
  assert.equal(isScopedE2eFile('ui/src/features/duplicates/Dup.tsx'), true);
});

test('CRU-03 defaultListCiRuns uses per_page=100 and stops cleanly', () => {
  const calls = [];
  const runs = defaultListCiRuns({
    repo: REPO,
    run: (cmd, args) => {
      calls.push([cmd, args]);
      return {
        status: 0,
        stdout: JSON.stringify({ total_count: 1, workflow_runs: [makeRun(1, SHA_A)] }),
      };
    },
  });
  assert.equal(runs.length, 1);
  assert.equal(calls[0][0], 'gh');
  assert.match(calls[0][1][1], /workflows\/ci\.yml\/runs\?per_page=100&page=1/);
});

function walkFiles(dir) {
  const out = [];
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (entry.name === 'node_modules' || entry.name === 'dist' || entry.name === 'target') continue;
      out.push(...walkFiles(full));
    } else {
      out.push(full);
    }
  }
  return out;
}

test('CRU-03 dependency scan: rust/tauri refs into ui/ and ui refs out of ui/ are not ignored', () => {
  const rustFiles = [
    ...walkFiles(path.join(ROOT, 'crates')).filter((f) => f.endsWith('.rs')),
    path.join(ROOT, 'crates/desktop/tauri.conf.json'),
  ].filter((f) => fs.existsSync(f));

  const quoteRe = /["']([^"'\n\\]{1,200})["']/g;
  const rustUiMisses = [];
  for (const file of rustFiles) {
    const text = fs.readFileSync(file, 'utf8');
    const rel = path.relative(ROOT, file).replace(/\\/g, '/');
    for (const match of text.matchAll(quoteRe)) {
      const lit = match[1].replace(/\\/g, '/');
      if (!/(?:^|\/)ui\/(?:src|tests|preview)\//.test(lit)) continue;
      const target = path.posix.normalize(path.posix.join(path.posix.dirname(rel), lit));
      const uiTarget = target.startsWith('ui/') ? target : lit.slice(lit.indexOf('ui/'));
      if (!uiTarget.startsWith('ui/') || uiTarget.includes('*') || uiTarget.includes('{')) continue;
      if (!fs.existsSync(path.join(ROOT, uiTarget))) continue;
      if (laneIgnores('rust', uiTarget)) {
        rustUiMisses.push(`${rel} -> ${uiTarget}`);
      }
    }
  }
  assert.deepEqual(rustUiMisses, [], `rust lane ignores ui/ files referenced by Rust: ${rustUiMisses.join(', ')}`);

  const uiRoots = [
    ...walkFiles(path.join(ROOT, 'ui/src')),
    ...walkFiles(path.join(ROOT, 'ui/preview')),
    ...walkFiles(path.join(ROOT, 'ui/tests/e2e')),
    ...fs.readdirSync(path.join(ROOT, 'ui'))
      .filter((name) => name.endsWith('.config.ts'))
      .map((name) => path.join(ROOT, 'ui', name)),
  ].filter((f) => /\.(?:ts|tsx|js|mjs|css|json)$/.test(f) && fs.existsSync(f));

  const uiOutMisses = [];
  const uiOutSeen = new Set();
  for (const file of uiRoots) {
    const text = fs.readFileSync(file, 'utf8');
    const rel = path.relative(ROOT, file).replace(/\\/g, '/');
    for (const match of text.matchAll(quoteRe)) {
      const lit = match[1].replace(/\?.*$/, ''); // Vite imports end in ?raw or ?url
      if (!lit.startsWith('../')) continue;
      const resolved = path.posix.normalize(path.posix.join(path.posix.dirname(rel), lit));
      if (resolved.startsWith('ui/') || resolved.startsWith('..')) continue;
      if (!fs.existsSync(path.join(ROOT, resolved))) continue;
      uiOutSeen.add(resolved);
      for (const lane of rel.startsWith('ui/tests/') ? ['e2e'] : ['e2e', 'visual']) {
        if (laneIgnores(lane, resolved)) uiOutMisses.push(`${lane}: ${rel} -> ${resolved}`);
      }
    }
  }
  assert.ok(uiOutSeen.has('specs/fixtures/drive/entries.tsv'), 'the scan must see the fixtures of the preview');
  assert.deepEqual(uiOutMisses, [], `a lane ignores files referenced from ui/: ${uiOutMisses.join(', ')}`);
});
