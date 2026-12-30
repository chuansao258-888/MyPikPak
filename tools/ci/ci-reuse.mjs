import {
  isCiToolsFile,
  isPackagingSensitive,
  isReleaseMetaDoc,
} from './release-policy.mjs';

export const LANES = Object.freeze(['unit', 'visual', 'e2e', 'rust', 'app']);
export const MAX_ELIGIBLE_RUNS = 30;
export const E2E_SHARDS_FULL = 8;
export const E2E_SHARD_JOB_NAMES = Object.freeze(
  Array.from({ length: E2E_SHARDS_FULL }, (_, index) => `E2E shard ${index + 1}`)
);

const SHA_RE = /^[0-9a-f]{40}$/i;
const ROOT_MD_RE = /^[^/]+\.md$/;
const RUST_UI_EXCEPTIONS = new Set([
  'ui/src/ipc/generated/bindings.ts',
  'ui/src/components/styles/tokens.css',
]);
export const SCOPED_LOCAL_FEATURE = /^ui\/src\/features\/(duplicates|trash)\/[\w/-]+\.(?:ts|tsx|css)$/;
export const SCOPED_SPEC = /^ui\/tests\/e2e\/[\w/-]+\.spec\.ts$/;

function norm(file) {
  return String(file).replace(/\\/g, '/');
}

function isSharedAllLaneFile(file) {
  if (file === '.github/workflows/ci.yml') return true;
  if (file.startsWith('.github/actions/setup/')) return true;
  if (file.startsWith('.github/actions/ui-browser/')) return true;
  return false;
}

// Generated from every symbol in crates/ and ui/; only the fast gates read it.
const SYMBOL_CATALOGUE = 'tools/guards/reuse-catalog.json';

function isCommonIgnored(file) {
  if (file === SYMBOL_CATALOGUE) return true;
  if (isReleaseMetaDoc(file)) return true;
  if (ROOT_MD_RE.test(file)) return true;
  if (isCiToolsFile(file)) return true;
  return false;
}

export function isScopedE2eFile(rawFile) {
  const file = norm(rawFile);
  return SCOPED_LOCAL_FEATURE.test(file) || SCOPED_SPEC.test(file);
}

export function laneIgnores(lane, rawFile) {
  const file = norm(rawFile);
  if (!file) return true;
  if (isSharedAllLaneFile(file)) return false;

  if (lane === 'app') {
    if (file.startsWith('.github/actions/package/')) return false;
    return !isPackagingSensitive(file);
  }

  if (isCommonIgnored(file)) return true;

  switch (lane) {
    case 'unit':
      return (
        file.startsWith('tools/api-probe/') ||
        file.startsWith('tools/visual/')
      );
    case 'visual':
      return (
        file.startsWith('crates/') ||
        file.startsWith('specs/ipc/') ||
        file.startsWith('tools/api-probe/') ||
        file.startsWith('tools/guards/') ||
        file.startsWith('ui/tests/')
      );
    case 'e2e':
      return (
        file.startsWith('crates/') ||
        file.startsWith('specs/ipc/') ||
        file.startsWith('tools/api-probe/') ||
        file.startsWith('tools/guards/') ||
        file.startsWith('tools/visual/') ||
        file.startsWith('ui/tests/unit/')
      );
    case 'rust':
      if (RUST_UI_EXCEPTIONS.has(file)) return false;
      return (
        file.startsWith('tools/visual/') ||
        file.startsWith('ui/tests/') ||
        file.startsWith('ui/preview/') ||
        file.startsWith('ui/src/')
      );
    default:
      return false;
  }
}

const SINGLE_LANE_JOB_NAME = Object.freeze({
  unit: 'UI unit',
  visual: 'UI visual',
  rust: 'Rust full',
  app: 'Windows app build',
});

function isFailedJob(job, attempt) {
  return (
    job.run_attempt === attempt &&
    job.status === 'completed' &&
    (job.conclusion === 'failure' || job.conclusion === 'timed_out')
  );
}

function isSuccessJob(job, attempt) {
  return (
    job.run_attempt === attempt &&
    job.status === 'completed' &&
    job.conclusion === 'success'
  );
}

function isFullE2eRun(shards) {
  if (shards.length !== E2E_SHARD_JOB_NAMES.length) return false;
  const names = new Set(shards.map((job) => job.name));
  return E2E_SHARD_JOB_NAMES.every((name) => names.has(name));
}

function laneStatusInRun(lane, jobs, attempt) {
  if (!Array.isArray(jobs)) return 'ignore';

  if (lane === 'e2e') {
    const shards = jobs.filter((job) => typeof job?.name === 'string' && /^E2E shard \d+$/.test(job.name));
    if (shards.length === 0) return 'none';
    const anyFailed = shards.some((job) => isFailedJob(job, attempt));
    const allSuccess = shards.every((job) => isSuccessJob(job, attempt));
    if (!isFullE2eRun(shards)) {
      if (anyFailed) return 'scoped-failed';
      if (allSuccess) return 'scoped-success';
      return 'ignore';
    }
    if (anyFailed) return 'failed';
    return allSuccess ? 'success' : 'ignore';
  }

  const jobName = SINGLE_LANE_JOB_NAME[lane];
  const matches = jobs.filter((job) => job?.name === jobName);
  if (matches.length === 0) return 'none';
  if (matches.some((job) => isFailedJob(job, attempt))) return 'failed';
  if (matches.length !== 1) return 'ignore';
  return isSuccessJob(matches[0], attempt) ? 'success' : 'ignore';
}

function runTimestamp(run) {
  const value = Date.parse(run?.run_started_at ?? run?.created_at ?? '');
  return Number.isFinite(value) ? value : 0;
}

function isEligibleRun(run, { repo, ownRunId, isAncestor }) {
  if (!run || typeof run !== 'object') return false;
  if (ownRunId && String(run.id) === String(ownRunId)) return false;
  if (run.path && run.path !== '.github/workflows/ci.yml') return false;
  if (repo) {
    if (run.repository?.full_name !== repo) return false;
    if (run.head_repository?.full_name !== repo) return false;
  }
  if (run.event !== 'push' && run.event !== 'schedule') return false;
  if (run.head_branch !== 'master' && !(typeof run.head_branch === 'string' && run.head_branch.startsWith('int/'))) {
    return false;
  }
  if (!Number.isSafeInteger(run.run_attempt) || run.run_attempt < 1) return false;
  if (typeof run.head_sha !== 'string' || !SHA_RE.test(run.head_sha)) return false;
  return Boolean(isAncestor(run.head_sha.toLowerCase()));
}

function allLanesFallback(base, visualBase, reason) {
  const lanes = {};
  for (const lane of LANES) {
    lanes[lane] = {
      run: true,
      reason,
      commit: null,
      runUrl: null,
      files: [],
    };
  }
  return {
    lanes,
    e2eScope: 'full',
    e2eBase: base,
    visualBase,
  };
}

export function decideLanes({
  base,
  repo = '',
  ownRunId = '',
  runs,
  getJobs,
  isAncestor,
  filesSince,
  isMeta = () => false,
  nearestTag = () => base,
  log = console.error,
}) {
  const safeNearestTag = () => {
    try {
      const tag = nearestTag();
      return typeof tag === 'string' && SHA_RE.test(tag) ? tag.toLowerCase() : base;
    } catch {
      return base;
    }
  };

  try {
    const rawRuns = typeof runs === 'function' ? runs() : runs;
    if (!Array.isArray(rawRuns)) {
      throw new Error('runs list is not an array');
    }

    const sorted = [...rawRuns].sort((a, b) => {
      const diff = runTimestamp(b) - runTimestamp(a);
      if (diff !== 0) return diff;
      return Number(b?.id ?? 0) - Number(a?.id ?? 0);
    });

    const decided = new Map();
    let e2eLatestEnded = null;
    let visualSuccessCommit = null;
    let eligibleCount = 0;

    for (const run of sorted) {
      if (eligibleCount >= MAX_ELIGIBLE_RUNS) break;
      if (decided.size === LANES.length && visualSuccessCommit !== null) break;
      if (!isEligibleRun(run, { repo, ownRunId, isAncestor })) continue;
      eligibleCount += 1;

      const jobs = getJobs(run, run.run_attempt);
      if (!Array.isArray(jobs)) {
        throw new Error(`jobs for run ${run.id} is not an array`);
      }

      for (const lane of LANES) {
        const status = laneStatusInRun(lane, jobs, run.run_attempt);
        if (lane === 'visual' && status === 'success' && visualSuccessCommit === null) {
          visualSuccessCommit = run.head_sha.toLowerCase();
        }
        if (lane === 'e2e' && e2eLatestEnded === null &&
            (status === 'success' || status === 'failed' || status === 'scoped-success' || status === 'scoped-failed')) {
          e2eLatestEnded = { outcome: status, run };
        }
        if (decided.has(lane)) continue;
        if (status === 'success' || status === 'failed') {
          decided.set(lane, { outcome: status, run });
        }
      }
    }

    const lanes = {};
    const relevantByLane = new Map();

    for (const lane of LANES) {
      const entry = decided.get(lane);
      if (!entry) {
        if (lane === 'e2e' && e2eLatestEnded?.outcome === 'scoped-failed') {
          lanes[lane] = {
            run: true,
            reason: 'last ended scoped e2e run failed',
            commit: e2eLatestEnded.run.head_sha.toLowerCase(),
            runUrl: typeof e2eLatestEnded.run.html_url === 'string' ? e2eLatestEnded.run.html_url : null,
            files: [],
          };
          continue;
        }
        lanes[lane] = {
          run: true,
          reason: 'no evidence',
          commit: null,
          runUrl: null,
          files: [],
        };
        continue;
      }

      const commit = entry.run.head_sha.toLowerCase();
      const runUrl = typeof entry.run.html_url === 'string' ? entry.run.html_url : null;

      if (entry.outcome === 'failed') {
        lanes[lane] = {
          run: true,
          reason: 'last ended run failed',
          commit,
          runUrl,
          files: [],
        };
        continue;
      }

      const changed = filesSince(commit);
      if (!Array.isArray(changed)) {
        throw new Error(`filesSince(${commit}) did not return an array`);
      }
      const relevant = changed.filter((file) => {
        if (isMeta(file, commit)) return false;
        return !laneIgnores(lane, file);
      });
      relevantByLane.set(lane, relevant);

      if (lane === 'e2e' && e2eLatestEnded?.outcome === 'scoped-failed') {
        lanes[lane] = {
          run: true,
          reason: 'last ended scoped e2e run failed',
          commit: e2eLatestEnded.run.head_sha.toLowerCase(),
          runUrl: typeof e2eLatestEnded.run.html_url === 'string' ? e2eLatestEnded.run.html_url : null,
          files: relevant.slice(0, 5),
        };
      } else if (relevant.length === 0) {
        lanes[lane] = {
          run: false,
          reason: 'reused (no relevant changes)',
          commit,
          runUrl,
          files: [],
        };
      } else {
        lanes[lane] = {
          run: true,
          reason: 'changed files since last success',
          commit,
          runUrl,
          files: relevant.slice(0, 5),
        };
      }
    }

    const visualBase = visualSuccessCommit ?? safeNearestTag();

    let e2eScope = 'full';
    let e2eBase = base;
    const e2eEntry = decided.get('e2e');
    if (lanes.e2e.run && e2eEntry?.outcome === 'success') {
      const relevant = relevantByLane.get('e2e') ?? [];
      if (relevant.length > 0 && relevant.every(isScopedE2eFile)) {
        e2eScope = 'scoped';
        e2eBase = e2eEntry.run.head_sha.toLowerCase();
      }
    }

    return {
      lanes,
      e2eScope,
      e2eBase,
      visualBase,
    };
  } catch (error) {
    const reason = `fallback: ${error?.message ?? String(error)}`;
    log(`ci-reuse: ${reason}; running every lane`);
    return allLanesFallback(base, safeNearestTag(), reason);
  }
}
