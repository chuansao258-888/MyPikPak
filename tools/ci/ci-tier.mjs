import { execFileSync, spawnSync } from 'node:child_process';
import { appendFileSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import {
  decideLanes,
  E2E_SHARDS_FULL,
  LANES,
  SCOPED_LOCAL_FEATURE,
  SCOPED_SPEC,
} from './ci-reuse.mjs';
import { defaultGetJobs, defaultListCiRuns } from './github-runs.mjs';
import { RUST_PART_NAMES } from './rust-parts.mjs';
import {
  isCiToolsFile,
  isPackagingSensitive,
  isReleaseMetaDoc,
  isReleaseMetaFile,
  isVersionSource,
} from './release-policy.mjs';

const hash = /^[a-f0-9]{40}$/;
export { E2E_SHARDS_FULL };

export function e2eShardsFor(tier) {
  return tier === 'full' ? E2E_SHARDS_FULL : 1;
}

export function e2eShardsList(shards) {
  return Array.from({ length: shards }, (_, index) => index + 1);
}

function gitRun(...args) {
  // `git show <base>:<new file>` fails by design for added files; keep that expected
  // stderr out of the CI log (readAt turns the failure into null).
  const output = execFileSync('git', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  return args[0] === 'show' ? output : output.trimEnd();
}

function gitStatus(...args) {
  const result = spawnSync('git', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
  if (result.error) throw result.error;
  return result.status;
}

function resolveNearestTag(run, fallback) {
  try {
    const tag = String(run('describe', '--tags', '--abbrev=0', '--match', 'v[0-9]*', 'HEAD^') ?? '').trim();
    if (!tag) return fallback;
    const sha = String(run('rev-parse', '--verify', '--end-of-options', `${tag}^{commit}`) ?? '').trim().toLowerCase();
    return hash.test(sha) ? sha : fallback;
  } catch {
    return fallback;
  }
}

export function classify({ event }, files, isMeta = () => false) {
  if (!['push', 'pull_request'].includes(event) || !files.length) return 'full';
  const releaseMeta = (file) => isReleaseMetaDoc(file) || isMeta(file);
  if (files.every(releaseMeta)) return 'docs';
  if (files.some(isCiToolsFile) && files.every((file) => releaseMeta(file) || isCiToolsFile(file))) {
    return 'ci-tools';
  }
  if (!files.every((file) => releaseMeta(file) || SCOPED_LOCAL_FEATURE.test(file) || SCOPED_SPEC.test(file) ||
    /^ui\/tests\/unit\/[\w-]+\.test\.tsx?$/.test(file))) return 'full';
  return 'ui';
}

function changes(base, run) {
  if (!hash.test(base)) throw new Error('Invalid CI base');
  // A rename out of a shared module must still include the removed path.
  return run('diff', '--no-renames', '--name-only', '-z', base, 'HEAD').split('\0').filter(Boolean);
}

function readAt(run, revision, file) {
  try {
    const value = run('show', `${revision}:${file}`);
    return typeof value === 'string' ? value : null;
  } catch {
    return null;
  }
}

function makeFixedLanes(enabled, reason, base) {
  const lanes = {};
  for (const lane of LANES) {
    const run = Boolean(enabled[lane]);
    lanes[lane] = {
      run,
      reason,
      commit: null,
      runUrl: null,
      files: [],
    };
  }
  return lanes;
}

export function resolvePlan(context, base, run = gitRun, reuseDeps = {}) {
  const { event, ref, sha } = context;

  if (event === 'push' && ref.startsWith('refs/heads/int/') &&
      sha === run('rev-parse', 'origin/master')) {
    const lanes = makeFixedLanes(
      { unit: false, visual: false, e2e: false, rust: false, app: false },
      'duplicate of origin/master',
      base
    );
    return {
      tier: 'duplicate',
      base,
      visualBase: base,
      package: false,
      e2eShards: 1,
      e2eScope: 'scoped',
      e2eBase: base,
      lanes,
    };
  }

  if (['schedule', 'workflow_dispatch', 'workflow_call'].includes(event)) {
    const lanes = makeFixedLanes(
      { unit: true, visual: true, e2e: true, rust: true, app: false },
      event,
      base
    );
    return {
      tier: 'full',
      base,
      visualBase: base,
      package: false,
      e2eShards: E2E_SHARDS_FULL,
      e2eScope: 'full',
      e2eBase: base,
      lanes,
    };
  }

  const contents = new Map();
  const text = (revision, file) => {
    const key = `${revision}:${file}`;
    if (!contents.has(key)) contents.set(key, readAt(run, revision, file));
    return contents.get(key);
  };
  // Only version sources need their text; two git calls for every changed file took a minute.
  const isMeta = (file, revision = base) => isVersionSource(file)
    ? isReleaseMetaFile(file, text(revision, file), text('HEAD', file))
    : isReleaseMetaDoc(file);

  if (event === 'push') {
    const repo = reuseDeps.repo ?? process.env.GITHUB_REPOSITORY ?? '';
    const ownRunId = reuseDeps.ownRunId ?? process.env.GITHUB_RUN_ID ?? '';
    const decision = decideLanes({
      base,
      repo,
      ownRunId,
      runs: reuseDeps.runs ?? (() => {
        if (!repo) throw new Error('GITHUB_REPOSITORY is not set');
        return defaultListCiRuns({ repo });
      }),
      getJobs: reuseDeps.getJobs ?? ((targetRun, attempt) => {
        if (!repo) throw new Error('GITHUB_REPOSITORY is not set');
        return defaultGetJobs({ repo, runId: targetRun.id, attempt });
      }),
      isAncestor: reuseDeps.isAncestor ?? ((commit) => gitStatus('merge-base', '--is-ancestor', commit, 'HEAD') === 0),
      filesSince: reuseDeps.filesSince ?? ((commit) => changes(commit, run)),
      isMeta,
      nearestTag: reuseDeps.nearestTag ?? (() => resolveNearestTag(run, base)),
      log: reuseDeps.log,
    });
    const { lanes, e2eScope, e2eBase, visualBase } = decision;
    const allFull =
      lanes.unit.run &&
      lanes.visual.run &&
      lanes.rust.run &&
      lanes.e2e.run &&
      e2eScope === 'full';
    const anyRun = LANES.some((lane) => lanes[lane].run);
    const tier = allFull ? 'full' : anyRun ? 'partial' : 'none';
    const e2eShards = lanes.e2e.run && e2eScope === 'full' ? E2E_SHARDS_FULL : 1;
    return {
      tier,
      base,
      visualBase,
      package: lanes.app.run,
      e2eShards,
      e2eScope,
      e2eBase,
      lanes,
    };
  }

  const files = changes(base, run);
  const tier = classify(context, files, (file) => isMeta(file, base));
  const packaging = event === 'pull_request' &&
    !['docs', 'duplicate', 'ci-tools'].includes(tier) &&
    files.some((file) => {
      if (!isPackagingSensitive(file)) return false;
      return !isMeta(file, base);
    });
  const e2eShards = e2eShardsFor(tier);
  const runUi = tier === 'full' || tier === 'ui';
  const lanes = makeFixedLanes(
    {
      unit: runUi,
      visual: runUi,
      e2e: runUi,
      rust: tier === 'full',
      app: packaging,
    },
    tier,
    base
  );
  return {
    tier,
    base,
    visualBase: base,
    package: packaging,
    e2eShards,
    e2eScope: tier === 'full' ? 'full' : 'scoped',
    e2eBase: base,
    lanes,
  };
}

export function formatStepSummary(plan) {
  const lines = [
    '| Lane | Status | Commit | Run | Reason / Files |',
    '| --- | --- | --- | --- | --- |',
  ];
  for (const lane of LANES) {
    const info = plan.lanes?.[lane];
    if (!info) continue;
    const status = info.run ? 'run' : info.commit ? 'reused' : 'not needed';
    const commit = info.commit ? info.commit.slice(0, 8) : '-';
    const link = info.runUrl ? `[run](${info.runUrl})` : '-';
    const detail = info.files?.length
      ? `${info.reason}: ${info.files.join(', ')}`
      : info.reason;
    lines.push(`| ${lane} | ${status} | ${commit} | ${link} | ${detail} |`);
  }
  return lines.join('\n') + '\n';
}

export function scopedSpecs(files) {
  const names = new Set(['auth2b-login','m2-browse','j5-search','m8b-player','col1-collections',
    'cons-r16-control-size-matrix']);
  for (const file of files) {
    if (SCOPED_SPEC.test(file)) names.add(file.split('/').at(-1).split('.')[0]);
    switch (file.match(SCOPED_LOCAL_FEATURE)?.[1]) {
      case 'duplicates': names.add('dup-duplicates'); break;
      case 'trash': names.add('m4-trash'); names.add('trh-trash-fresh'); break;
    }
  }
  return [...names];
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { GITHUB_EVENT_NAME: event, GITHUB_REF: ref, GITHUB_SHA: sha, E2E_BASE: e2eBaseEnv } = process.env;
  if (gitRun('rev-parse', 'HEAD') !== sha) throw new Error('Checkout does not match run');
  switch (process.argv[2]) {
    case 'plan': {
      const plan = resolvePlan({ event, ref, sha }, process.argv[3]);
      const shards = e2eShardsList(plan.e2eShards);
      appendFileSync(
        process.env.GITHUB_OUTPUT,
        'tier=' + plan.tier +
          '\nbase_sha=' + plan.base +
          '\npackage=' + plan.package +
          '\ne2e_shards=' + plan.e2eShards +
          '\ne2e_shards_list=' + JSON.stringify(shards) +
          '\nrun_unit=' + plan.lanes.unit.run +
          '\nrun_visual=' + plan.lanes.visual.run +
          '\nrun_e2e=' + plan.lanes.e2e.run +
          '\nrun_rust=' + plan.lanes.rust.run +
          '\ne2e_scope=' + plan.e2eScope +
          '\ne2e_base=' + plan.e2eBase +
          '\nvisual_base=' + plan.visualBase +
          '\nrust_parts_list=' + JSON.stringify(RUST_PART_NAMES) +
          '\n'
      );
      if (process.env.GITHUB_STEP_SUMMARY) {
        appendFileSync(process.env.GITHUB_STEP_SUMMARY, formatStepSummary(plan));
      }
      writeFileSync(
        'ci-plan.json',
        JSON.stringify({
          sha,
          base: plan.base,
          visualBase: plan.visualBase,
          tier: plan.tier,
          package: plan.package,
          e2eShards: plan.e2eShards,
          event,
          lanes: plan.lanes,
        }) + '\n'
      );
      console.log(plan);
      break;
    }
    case 'specs':
      console.log('(' + scopedSpecs(changes(e2eBaseEnv, gitRun)).join('|') + ')\\.spec\\.ts$');
      break;
    default: throw new Error('Expected plan or specs');
  }
}
