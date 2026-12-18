#!/usr/bin/env node
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  ReleasePolicyError,
  assertVersionNotReused,
  isCiToolsFile,
  isReleaseMetaFile,
  normalizeNotesForCompare,
  parseCargoWorkspaceVersion,
  selectPreviousTag,
  validateAttestations,
  validateChangelog,
  validateStableBetaSelection,
  validateStableSources,
  validateVersionState,
} from './release-policy.mjs';

function fail(message) {
  throw new ReleasePolicyError(message);
}

function readText(root, relative) {
  const full = path.join(root, relative);
  try {
    return fs.readFileSync(full, 'utf8');
  } catch (err) {
    if (err && err.code === 'ENOENT') fail(`${relative} is missing`);
    fail(`cannot read ${relative}: ${err.message}`);
  }
}

function tryGit(root, args, options = {}) {
  const result = spawnSync('git', ['-C', root, ...args], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
    ...options,
  });
  if (result.error) fail(`git ${args[0]} could not start: ${result.error.message}`);
  return result;
}

function gitText(root, args) {
  const result = tryGit(root, args);
  if (result.status !== 0) {
    fail(`git ${args.join(' ')} failed: ${(result.stderr || result.stdout || '').trim()}`);
  }
  return result.stdout;
}

function envBoolean(name) {
  const raw = process.env[name];
  if (raw === 'true') return true;
  if (raw === undefined || raw === '' || raw === 'false') return false;
  fail(`${name} must be true or false`);
}

function validateAttestationsFromEnv(visualEvidence) {
  validateAttestations({
    channel: process.env.RELEASE_CHANNEL,
    noP1: envBoolean('RELEASE_NO_P1'),
    visualEvidence,
    liveChecksConfirmed: envBoolean('RELEASE_LIVE_CHECKS_CONFIRMED'),
    noOpenIssues: envBoolean('RELEASE_NO_OPEN_ISSUES'),
  });
}

function requireMasterDispatch() {
  const ref = process.env.RELEASE_REF;
  if (ref !== 'refs/heads/master') {
    fail(`release workflow must be dispatched from master (got ${ref || 'unset'})`);
  }
}

function expectedCommitFromEnv() {
  const raw = (process.env.RELEASE_EXPECTED_COMMIT || '').trim().toLowerCase();
  if (!/^[0-9a-f]{40}$/.test(raw)) {
    fail('RELEASE_EXPECTED_COMMIT must be a 40-character commit SHA');
  }
  return raw;
}

function verifyRemoteTagAbsent(root, tag) {
  const remote = tryGit(root, ['remote', 'get-url', 'origin']);
  if (remote.status !== 0) return;
  const result = spawnSync('git', ['ls-remote', '--tags', 'origin', `refs/tags/${tag}`], {
    cwd: root,
    encoding: 'utf8',
    timeout: 60000,
  });
  if (result.error || result.status !== 0) {
    fail(`cannot verify that remote tag ${tag} is unused: ${(result.stderr || result.error?.message || '').trim()}`);
  }
  if (result.stdout.trim()) fail(`remote tag ${tag} already exists; versions are never reused`);
}

function readFileAtRevision(root, revision, file) {
  if (revision === 'HEAD') {
    const full = path.join(root, file);
    return fs.existsSync(full) ? fs.readFileSync(full, 'utf8') : null;
  }
  const result = spawnSync('git', ['-C', root, 'show', `${revision}:${file}`], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  if (result.error) fail(`git show ${revision}:${file} could not start: ${result.error.message}`);
  return result.status === 0 ? result.stdout : null;
}

function ghApiJson(endpoint) {
  const result = spawnSync('gh', ['api', endpoint], {
    encoding: 'utf8',
    timeout: 60000,
    maxBuffer: 64 * 1024 * 1024,
    env: process.env,
  });
  if (result.error) fail(`gh api ${endpoint} could not start: ${result.error.message}`);
  if (result.status !== 0) {
    fail(`gh api ${endpoint} failed: ${(result.stderr || result.stdout || '').trim()}`);
  }
  try {
    return JSON.parse(result.stdout);
  } catch (err) {
    fail(`gh api ${endpoint} returned invalid JSON: ${err.message}`);
  }
}

function ghWorkflowId(repo, workflow) {
  const data = ghApiJson(`repos/${repo}/actions/workflows/${workflow}`);
  if (!Number.isSafeInteger(data?.id)) fail(`gh api workflows/${workflow} returned no workflow id`);
  return data.id;
}

export function defaultListRuns({ repo, workflow, sha }) {
  const runs = [];
  for (let page = 1; page <= 50; page += 1) {
    const data = ghApiJson(
      `repos/${repo}/actions/workflows/${workflow}/runs?head_sha=${sha}&per_page=100&page=${page}`
    );
    if (!Array.isArray(data?.workflow_runs)) fail(`gh api workflow runs for ${workflow} returned no runs`);
    runs.push(...data.workflow_runs);
    const total = Number(data.total_count ?? runs.length);
    if (data.workflow_runs.length < 100 || runs.length >= total) break;
  }
  return runs;
}

export function defaultGetJobs({ repo, runId, attempt }) {
  const jobs = [];
  let total = null;
  for (let page = 1; page <= 50; page += 1) {
    const data = ghApiJson(
      `repos/${repo}/actions/runs/${runId}/attempts/${attempt}/jobs?per_page=100&page=${page}`
    );
    if (!Array.isArray(data?.jobs)) fail(`gh api jobs for run ${runId} returned no jobs`);
    if (total === null) total = Number(data.total_count ?? data.jobs.length);
    jobs.push(...data.jobs);
    if (data.jobs.length < 100 || jobs.length >= total) break;
  }
  if (jobs.length !== total) fail(`gh api jobs for run ${runId} attempt ${attempt} are incomplete`);
  return jobs;
}

export function defaultReadCiPlan({ repo, runId, attempt }) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'mypikpak-ci-plan-'));
  try {
    const result = spawnSync(
      'gh',
      ['run', 'download', String(runId), '--repo', repo, '--name', `ci-plan-${attempt}`, '--dir', dir],
      { encoding: 'utf8', timeout: 120000, maxBuffer: 16 * 1024 * 1024, env: process.env }
    );
    if (result.error || result.status !== 0) return null;
    const file = path.join(dir, 'ci-plan.json');
    if (!fs.existsSync(file)) return null;
    const plan = JSON.parse(fs.readFileSync(file, 'utf8'));
    return isValidCiPlan(plan) ? plan : null;
  } catch {
    return null;
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

export function isValidCiPlan(plan) {
  return Boolean(plan) && typeof plan === 'object' &&
    typeof plan.sha === 'string' && /^[0-9a-f]{40}$/.test(plan.sha) &&
    typeof plan.base === 'string' && /^[0-9a-f]{40}$/.test(plan.base) &&
    typeof plan.tier === 'string' && typeof plan.package === 'boolean' &&
    Number.isInteger(plan.e2eShards) && plan.e2eShards >= 1 &&
    typeof plan.event === 'string';
}

export const REQUIRED_CI_JOBS = ['Fast gates', 'UI full', 'Rust full', 'ci-required'];
export const RELEASE_CI_JOB_PREFIX = 'CI / ';

export function verifyRunIdentity(run, { repo, sha, id, workflowPath, workflowId, events }) {
  if (String(run.id) !== String(id) || !Number.isSafeInteger(workflowId) || run.workflow_id !== workflowId ||
      run.path !== workflowPath || !events.includes(run.event) ||
      run.repository?.full_name !== repo || run.head_repository?.full_name !== repo ||
      run.head_branch !== 'master' || run.head_sha !== sha ||
      run.status !== 'completed' || run.conclusion !== 'success' ||
      !Number.isSafeInteger(run.run_attempt) || run.run_attempt < 1) {
    fail(`expected successful master CI run for ${sha}`);
  }
  return run.run_attempt;
}

export function verifyRunJobs(jobs, { attempt, packageFlag, prefix = '', e2eShards }) {
  if (!Array.isArray(jobs)) fail('CI run jobs do not match the expected job set');
  if (!Number.isInteger(e2eShards) || e2eShards < 1) {
    fail('CI plan has an invalid e2e shard count');
  }
  const scoped = prefix
    ? jobs.filter((job) => typeof job.name === 'string' && job.name.startsWith(prefix))
    : jobs;
  const shards = Array.from({ length: e2eShards }, (_, index) => `E2E shard ${index + 1}`);
  const expected = [
    ...REQUIRED_CI_JOBS.map((name) => ({ name: prefix + name, conclusion: 'success' })),
    { name: prefix + 'UI unit', conclusion: 'success' },
    ...shards.map((name) => ({ name: prefix + name, conclusion: 'success' })),
    { name: prefix + 'Windows app build', conclusion: packageFlag ? 'success' : 'skipped' },
  ];
  if (scoped.length !== expected.length) {
    fail('CI run jobs do not match the expected job set');
  }
  for (const { name, conclusion } of expected) {
    const matches = scoped.filter((job) => job.name === name);
    if (matches.length !== 1) fail(`CI job ${name} is missing or duplicated`);
    const job = matches[0];
    if (job.run_attempt !== attempt || job.status !== 'completed' || job.conclusion !== conclusion) {
      fail(`CI job ${name} did not finish ${conclusion} on attempt ${attempt}`);
    }
  }
  if (prefix) {
    const preflight = jobs.filter((job) => job.name === 'Release preflight');
    if (preflight.length !== 1) fail('release preflight job is missing or duplicated');
    const job = preflight[0];
    if (job.run_attempt !== attempt || job.status !== 'completed' || job.conclusion !== 'success') {
      fail(`release preflight job did not finish success on attempt ${attempt}`);
    }
  }
  return attempt;
}

export function selectCiEvidence({
  repo,
  head,
  base,
  channel,
  betaSha = null,
  history,
  workflowIds,
  rangeIsReleaseMeta,
  isAncestorOfBeta = () => true,
  listRuns,
  getJobs,
  readPlan,
}) {
  for (const sha of history) {
    if (sha !== head && !rangeIsReleaseMeta(sha)) continue;
    if (channel === 'stable' && betaSha && !isAncestorOfBeta(sha)) continue;
    const runs = [...(listRuns(sha) || [])].sort((a, b) => Number(b.id) - Number(a.id));
    for (const run of runs) {
      const workflowPath = run.path;
      const kind = workflowPath === '.github/workflows/ci.yml' ? 'ci'
        : workflowPath === '.github/workflows/release.yml' ? 'release' : null;
      if (!kind) continue;
      const events = kind === 'ci' ? ['push', 'schedule'] : ['workflow_dispatch'];
      const workflowId = workflowIds[kind];
      try {
        const attempt = verifyRunIdentity(run, {
          repo,
          sha,
          id: run.id,
          workflowPath,
          workflowId,
          events,
        });
        const plan = readPlan(run, attempt);
        if (!isValidCiPlan(plan) || plan.sha !== sha || plan.tier !== 'full') continue;
        const jobs = getJobs(run, attempt);
        verifyRunJobs(jobs, {
          attempt,
          packageFlag: plan.package,
          prefix: kind === 'release' ? RELEASE_CI_JOB_PREFIX : '',
          e2eShards: plan.e2eShards,
        });
        return {
          tests: 'reuse',
          runId: String(run.id),
          attempt,
          plan,
          visualAuto: plan.base === base,
        };
      } catch {
        continue;
      }
    }
  }
  return { tests: 'run', runId: '', attempt: '', plan: null, visualAuto: true };
}

export function verifyPublishVisual({ state, plan, visualEvidence }) {
  const auto = isValidCiPlan(plan) && plan.tier === 'full' && plan.base === state.base;
  if (!auto && visualEvidence !== true) {
    fail(
      'release requires explicit visual-evidence attestation (visual_evidence=true); the selected CI compared against a different base'
    );
  }
  return auto ? 'auto' : 'attested';
}

export function releaseMetaRange(root, from, to) {
  const diff = tryGit(root, ['diff', '--no-renames', '--name-only', '-z', from, to]);
  if (diff.status !== 0) return false;
  const files = diff.stdout.split('\0').filter(Boolean);
  return files.every((file) =>
    isCiToolsFile(file) ||
    isReleaseMetaFile(file, readFileAtRevision(root, from, file), readFileAtRevision(root, to, file))
  );
}

function selectCiFromEnv(root) {
  const state = resolveReleaseState({ root });
  const repo = process.env.GITHUB_REPOSITORY || '';
  if (!/^[^/\s]+\/[^/\s]+$/.test(repo)) fail('GITHUB_REPOSITORY is required');
  const head = state.commit;
  const history = gitText(root, ['rev-list', '--first-parent', 'HEAD'])
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  let betaSha = null;
  if (state.channel === 'stable') {
    betaSha = gitText(root, ['rev-parse', '--verify', `refs/tags/${state.betaTag}^{commit}`])
      .trim()
      .toLowerCase();
  }
  const workflowIds = {
    ci: ghWorkflowId(repo, 'ci.yml'),
    release: ghWorkflowId(repo, 'release.yml'),
  };
  const runsCache = new Map();
  const listRuns = (sha) => {
    if (!runsCache.has(sha)) {
      runsCache.set(sha, [
        ...defaultListRuns({ repo, workflow: 'ci.yml', sha }),
        ...defaultListRuns({ repo, workflow: 'release.yml', sha }),
      ]);
    }
    return runsCache.get(sha);
  };
  const selection = selectCiEvidence({
    repo,
    head,
    base: state.base,
    channel: state.channel,
    betaSha,
    history,
    workflowIds,
    rangeIsReleaseMeta: (sha) => releaseMetaRange(root, sha, head),
    isAncestorOfBeta: (sha) => {
      if (!betaSha) return true;
      return tryGit(root, ['merge-base', '--is-ancestor', sha, betaSha]).status === 0;
    },
    listRuns,
    getJobs: (run, attempt) => defaultGetJobs({ repo, runId: run.id, attempt }),
    readPlan: (run, attempt) => defaultReadCiPlan({ repo, runId: run.id, attempt }),
  });
  if (selection.tests === 'run') {
    const runId = String(process.env.GITHUB_RUN_ID || '');
    const attempt = String(process.env.GITHUB_RUN_ATTEMPT || '');
    if (!/^[1-9][0-9]*$/.test(runId) || !/^[1-9][0-9]*$/.test(attempt)) {
      fail('select-ci requires GITHUB_RUN_ID and GITHUB_RUN_ATTEMPT when tests run');
    }
    selection.runId = runId;
    selection.attempt = Number(attempt);
    selection.visualAuto = true;
  }
  return { state, selection };
}

export function resolveReleaseState({ root }) {
  requireMasterDispatch();
  const expectedCommit = expectedCommitFromEnv();
  const channel = process.env.RELEASE_CHANNEL;
  if (channel !== 'beta' && channel !== 'stable') {
    fail(`unknown release channel "${channel}" (expected beta or stable)`);
  }

  const cargoToml = readText(root, 'Cargo.toml');
  const version = parseCargoWorkspaceVersion(cargoToml);
  const tauriConfText = readText(root, 'crates/desktop/tauri.conf.json');
  const uiPackageText = readText(root, 'ui/package.json');
  const cargoLockText = readText(root, 'Cargo.lock');
  const packageLockText = readText(root, 'ui/package-lock.json');
  const enMarkdown = readText(root, 'CHANGELOG.md');
  const zhMarkdown = readText(root, 'CHANGELOG.zh-CN.md');

  validateVersionState({
    version,
    channel,
    cargoToml,
    tauriConfText,
    uiPackageText,
    cargoLockText,
    packageLockText,
  });
  const notes = validateChangelog({ version, channel, enMarkdown, zhMarkdown });

  const head = gitText(root, ['rev-parse', 'HEAD']).trim().toLowerCase();
  if (head !== expectedCommit) {
    fail(`HEAD ${head} does not match the dispatched commit ${expectedCommit} (master moved or wrong ref checked out)`);
  }

  const tags = gitText(root, ['tag', '--list'])
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
  const tag = assertVersionNotReused({ version, tags });
  verifyRemoteTagAbsent(root, tag);

  const previousTag = selectPreviousTag({
    version,
    tags,
    requestedTag: (process.env.RELEASE_PREVIOUS_TAG || '').trim(),
  });
  const baseResult = tryGit(root, ['rev-parse', '--verify', `refs/tags/${previousTag}^{commit}`]);
  if (baseResult.status !== 0) {
    fail(`previous release tag ${previousTag} does not resolve to a commit`);
  }
  const base = baseResult.stdout.trim().toLowerCase();
  const ancestor = tryGit(root, ['merge-base', '--is-ancestor', base, head]);
  if (ancestor.status !== 0) {
    fail(`previous release tag ${previousTag} (${base}) is not an ancestor of HEAD ${head}`);
  }

  let betaTag = null;
  let betaVersion = null;
  if (channel === 'stable') {
    const selection = validateStableBetaSelection({ version, tags });
    betaTag = selection.betaTag;
    betaVersion = selection.betaVersion;
    const betaResult = tryGit(root, ['rev-parse', '--verify', `refs/tags/${betaTag}^{commit}`]);
    if (betaResult.status !== 0) fail(`latest beta tag ${betaTag} does not resolve to a commit`);
    const betaSha = betaResult.stdout.trim().toLowerCase();
    const betaAncestor = tryGit(root, ['merge-base', '--is-ancestor', betaSha, head]);
    if (betaAncestor.status !== 0) {
      fail(`latest beta tag ${betaTag} (${betaSha}) is not an ancestor of HEAD ${head}`);
    }
    const diff = tryGit(root, ['diff', '--name-only', '--no-renames', betaSha, head]);
    if (diff.status !== 0) {
      fail(`git diff ${betaTag}..HEAD failed: ${(diff.stderr || diff.stdout || '').trim()}`);
    }
    const changedFiles = diff.stdout
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    const checkedFiles = Array.from(
      new Set([
        ...changedFiles,
        'Cargo.toml',
        'Cargo.lock',
        'crates/desktop/tauri.conf.json',
        'ui/package.json',
        'ui/package-lock.json',
      ])
    );
    validateStableSources({
      betaTag,
      betaVersion,
      targetVersion: version,
      changedFiles: checkedFiles,
      readFile: (revision, file) => readFileAtRevision(root, revision, file),
    });
  }

  return {
    root,
    channel,
    version,
    tag,
    previousTag,
    base,
    commit: head,
    betaTag,
    betaVersion,
    installerName: `MyPikPak_${version}_x64-setup.exe`,
    notes,
  };
}

function assertExpectedBase(state) {
  const expected = (process.env.RELEASE_EXPECTED_BASE || '').trim().toLowerCase();
  if (expected && expected !== state.base) {
    fail(`CI base SHA changed: resolved ${state.base}, expected ${expected}`);
  }
}

function ensureCleanTrackedTree(root) {
  const status = gitText(root, ['status', '--porcelain', '--untracked-files=no']);
  if (status.trim()) {
    fail(`working tree has tracked changes:\n${status.trimEnd()}`);
  }
}

function quoteCmdArg(value) {
  if (/^[A-Za-z0-9_./:=+\\-]+$/.test(value)) return value;
  return `"${String(value).replace(/"/g, '\\"')}"`;
}

function spawnExternal(command, args, options) {
  if (process.platform === 'win32' && (command === 'npm' || command === 'npx')) {
    const line = [command, ...args].map(quoteCmdArg).join(' ');
    return spawnSync(process.env.ComSpec || 'cmd.exe', ['/d', '/s', '/c', line], options);
  }
  return spawnSync(command, args, options);
}

function runStep(name, command, args, { cwd, env = process.env } = {}) {
  console.log(`==> ${name}: ${command} ${args.join(' ')}`);
  const result = spawnExternal(command, args, {
    cwd,
    env,
    stdio: 'inherit',
  });
  if (result.error) fail(`${name} could not start: ${result.error.message}`);
  if (result.status !== 0) fail(`${name} failed (exit ${result.status})`);
  return result;
}

function captureStep(name, command, args, { cwd, env = process.env } = {}) {
  console.log(`==> ${name}: ${command} ${args.join(' ')}`);
  const result = spawnExternal(command, args, {
    cwd,
    env,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
  if (result.error) fail(`${name} could not start: ${result.error.message}`);
  if (result.status !== 0) {
    fail(`${name} failed (exit ${result.status}): ${(result.stderr || result.stdout || '').trim()}`);
  }
  return result.stdout;
}

export function releasePaths(root, state) {
  const releasesDir = path.join(root, '.local', 'releases');
  const versionDir = path.join(releasesDir, `v${state.version}`);
  return {
    releasesDir,
    versionDir,
    installerPath: path.join(versionDir, state.installerName),
    notesPath: path.join(versionDir, 'notes.md'),
    metadataPath: path.join(versionDir, 'release.json'),
    checksumsPath: path.join(releasesDir, 'SHA256SUMS.txt'),
  };
}

export function sha256File(file) {
  const hash = crypto.createHash('sha256');
  const fd = fs.openSync(file, 'r');
  try {
    const buffer = Buffer.allocUnsafe(1024 * 1024);
    let read;
    while ((read = fs.readSync(fd, buffer, 0, buffer.length, null)) > 0) {
      hash.update(buffer.subarray(0, read));
    }
  } finally {
    fs.closeSync(fd);
  }
  return hash.digest('hex');
}

function sha256Text(text) {
  return crypto.createHash('sha256').update(text, 'utf8').digest('hex');
}

export function buildGhCreateArgs({
  tag,
  version,
  channel,
  installerPath,
  checksumsPath,
  notesPath,
}) {
  const args = ['release', 'create', tag, installerPath];
  if (checksumsPath) args.push(checksumsPath);
  args.push('--title', `MyPikPak ${version}`, '--notes-file', notesPath, '--verify-tag');
  if (channel === 'beta') args.push('--prerelease');
  return args;
}

export function buildGhVerifyArgs(tag) {
  return ['release', 'view', tag, '--json', 'body,isPrerelease,isDraft,tagName'];
}

export function buildLocalReleasePlan({
  root,
  version,
  channel,
  baseSha,
  commit,
  tag,
  installerPath,
  checksumsPath,
  notesPath,
}) {
  const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
  const paths = releasePaths(root, {
    version,
    installerName: path.basename(installerPath),
  });
  return [
    {
      name: 'foundation gates',
      command: process.execPath,
      args: ['tools/guards/run-all.mjs', '--merge', '--base', baseSha],
    },
    { name: 'ui app build', command: npm, args: ['--prefix', 'ui', 'run', 'build'] },
    { name: 'release build', command: 'pwsh', args: ['-NoProfile', '-File', 'scripts/build-release.ps1'] },
    {
      name: 'fake-symbol scan',
      command: 'powershell',
      args: [
        '-NoProfile',
        '-ExecutionPolicy',
        'Bypass',
        '-File',
        'tools/check-release-fake.ps1',
        '-Path',
        installerPath,
      ],
    },
    { name: 'prepare artifacts', command: process.execPath, args: ['tools/ci/release.mjs', 'prepare-artifacts'] },
    { name: 'tag exact commit', command: 'git', args: ['tag', tag, commit] },
    { name: 'push exact tag', command: 'git', args: ['push', 'origin', `refs/tags/${tag}`] },
    {
      name: 'create github release',
      command: 'gh',
      args: buildGhCreateArgs({
        tag,
        version,
        channel,
        installerPath,
        checksumsPath: checksumsPath ?? paths.checksumsPath,
        notesPath: notesPath ?? paths.notesPath,
      }),
    },
    { name: 'verify release notes', command: 'gh', args: buildGhVerifyArgs(tag) },
  ];
}

function prepareArtifacts({ root, state, sourceInstaller }) {
  const paths = releasePaths(root, state);
  if (!fs.existsSync(sourceInstaller)) fail(`installer not found: ${sourceInstaller}`);
  fs.mkdirSync(paths.versionDir, { recursive: true });
  fs.copyFileSync(sourceInstaller, paths.installerPath);
  const sha256 = sha256File(paths.installerPath);
  const entry = `${sha256} *v${state.version}/${state.installerName}\n`;
  const existing = fs.existsSync(paths.checksumsPath)
    ? fs.readFileSync(paths.checksumsPath, 'utf8')
    : '';
  const separator = existing && !existing.endsWith('\n') ? '\n' : '';
  fs.writeFileSync(paths.checksumsPath, `${existing}${separator}${entry}`, 'utf8');
  const notesContent = `${state.notes.body}\n`;
  fs.writeFileSync(paths.notesPath, notesContent, 'utf8');
  const metadata = {
    version: state.version,
    tag: state.tag,
    channel: state.channel,
    commit: state.commit,
    base: state.base,
    previous_tag: state.previousTag,
    beta_tag: state.betaTag,
    installer: state.installerName,
    sha256,
    notes_sha256: sha256Text(notesContent),
  };
  fs.writeFileSync(paths.metadataPath, `${JSON.stringify(metadata, null, 2)}\n`, 'utf8');
  return { ...paths, sha256, notesContent, metadata };
}

function readJsonFile(file, label) {
  let text;
  try {
    text = fs.readFileSync(file, 'utf8');
  } catch (err) {
    if (err && err.code === 'ENOENT') fail(`${label} is missing: ${file}`);
    fail(`cannot read ${label}: ${err.message}`);
  }
  try {
    return JSON.parse(text);
  } catch (err) {
    fail(`${label} is not valid JSON: ${err.message}`);
  }
}

function publishRelease({ root, state }) {
  const paths = releasePaths(root, state);
  if (!fs.existsSync(paths.metadataPath)) {
    fail(`release artifacts are missing (${paths.metadataPath}); the build job must run first`);
  }
  if (!fs.existsSync(paths.installerPath)) fail(`release installer is missing: ${paths.installerPath}`);
  if (!fs.existsSync(paths.notesPath)) fail(`release notes file is missing: ${paths.notesPath}`);
  if (!fs.existsSync(paths.checksumsPath)) fail(`checksum file is missing: ${paths.checksumsPath}`);
  const metadata = readJsonFile(paths.metadataPath, 'release metadata');
  const expectedMetadata = {
    version: state.version,
    tag: state.tag,
    channel: state.channel,
    commit: state.commit,
    base: state.base,
    previous_tag: state.previousTag,
    installer: state.installerName,
  };
  for (const [key, expected] of Object.entries(expectedMetadata)) {
    if (metadata[key] !== expected) {
      fail(`artifact metadata ${key} is ${metadata[key]}, expected ${expected}; rebuild artifacts`);
    }
  }
  if (metadata.beta_tag !== state.betaTag) {
    fail(`artifact metadata beta_tag is ${metadata.beta_tag}, expected ${state.betaTag}`);
  }
  const sha256 = sha256File(paths.installerPath);
  if (metadata.sha256 !== sha256) {
    fail(`installer SHA-256 ${sha256} differs from artifact metadata ${metadata.sha256}`);
  }
  const checksums = fs.readFileSync(paths.checksumsPath, 'utf8');
  const entry = `${sha256} *v${state.version}/${state.installerName}`;
  if (!checksums.split(/\r?\n/).includes(entry)) {
    fail(`SHA256SUMS.txt does not contain the computed installer entry: ${entry}`);
  }
  const notesContent = fs.readFileSync(paths.notesPath, 'utf8');
  if (normalizeNotesForCompare(notesContent) !== normalizeNotesForCompare(state.notes.body)) {
    fail('artifact notes.md differs from the generated bilingual release notes');
  }
  if (metadata.notes_sha256 !== sha256Text(notesContent)) {
    fail('artifact metadata notes_sha256 does not match notes.md');
  }

  ensureCleanTrackedTree(root);
  const head = gitText(root, ['rev-parse', 'HEAD']).trim().toLowerCase();
  if (head !== state.commit) fail(`HEAD changed from ${state.commit} to ${head} before tagging`);

  const existingTag = tryGit(root, ['rev-parse', '--verify', `refs/tags/${state.tag}`]);
  if (existingTag.status === 0) fail(`tag ${state.tag} already exists; versions are never reused`);
  runStep('tag exact commit', 'git', ['tag', state.tag, state.commit], { cwd: root });
  const tagged = gitText(root, ['rev-parse', `refs/tags/${state.tag}^{commit}`]).trim().toLowerCase();
  if (tagged !== state.commit) {
    fail(`tag ${state.tag} points at ${tagged}, expected ${state.commit}`);
  }
  runStep('push exact tag', 'git', ['push', 'origin', `refs/tags/${state.tag}`], { cwd: root });

  runStep(
    'create github release',
    'gh',
    buildGhCreateArgs({
      tag: state.tag,
      version: state.version,
      channel: state.channel,
      installerPath: paths.installerPath,
      checksumsPath: paths.checksumsPath,
      notesPath: paths.notesPath,
    }),
    { cwd: root }
  );
  const viewOutput = captureStep('verify published release notes', 'gh', buildGhVerifyArgs(state.tag), {
    cwd: root,
  });
  let published;
  try {
    published = JSON.parse(viewOutput);
  } catch (err) {
    fail(`gh release view returned invalid JSON: ${err.message}`);
  }
  if (published.tagName !== state.tag) fail(`published release tag is ${published.tagName}, expected ${state.tag}`);
  if (published.isDraft !== false) fail('published release is still a draft');
  if (published.isPrerelease !== (state.channel === 'beta')) {
    fail(
      `published release isPrerelease=${published.isPrerelease}, expected ${state.channel === 'beta'} for ${state.channel}`
    );
  }
  if (normalizeNotesForCompare(published.body) !== normalizeNotesForCompare(state.notes.body)) {
    fail('published release notes body differs from the generated notes');
  }
  console.log(`RELEASE OK ${state.tag} commit=${state.commit} sha256=${sha256}`);
}

function writeGithubOutputs(outputs) {
  const file = process.env.GITHUB_OUTPUT;
  if (!file) return;
  let text = '';
  for (const [key, value] of Object.entries(outputs)) {
    if (!/^[A-Za-z0-9_]+$/.test(key)) fail(`invalid output name ${key}`);
    if (/[\r\n]/.test(String(value))) fail(`output ${key} must be a single line`);
    text += `${key}=${value}\n`;
  }
  fs.appendFileSync(file, text, 'utf8');
}

function parseCliArgs(argv) {
  const [command, ...rest] = argv;
  if (command !== 'preflight' && command !== 'prepare-artifacts' && command !== 'publish' &&
      command !== 'select-ci') {
    fail('usage: node tools/ci/release.mjs <preflight|select-ci|prepare-artifacts|publish> [--root <dir>]');
  }
  let root = process.cwd();
  for (let i = 0; i < rest.length; i += 1) {
    if (rest[i] === '--root') {
      const value = rest[i + 1];
      if (!value) fail('--root requires a directory');
      root = path.resolve(value);
      i += 1;
    } else {
      fail(`unknown argument ${rest[i]}`);
    }
  }
  return { command, root };
}

export function main(argv = process.argv.slice(2)) {
  const { command, root } = parseCliArgs(argv);
  if (command === 'select-ci') {
    const { selection } = selectCiFromEnv(root);
    writeGithubOutputs({
      tests: selection.tests,
      ci_run: selection.runId,
      ci_attempt: String(selection.attempt),
      visual_auto: selection.visualAuto ? 'true' : 'false',
    });
    console.log(
      `SELECT-CI tests=${selection.tests} run=${selection.runId || ''} attempt=${selection.attempt || ''} visual_auto=${selection.visualAuto}`
    );
    return;
  }
  if (command === 'preflight') {
    const state = resolveReleaseState({ root });
    const visualAuto = envBoolean('RELEASE_VISUAL_AUTO');
    const visualEvidence = envBoolean('RELEASE_VISUAL_EVIDENCE');
    validateAttestationsFromEnv(visualAuto || visualEvidence);
    writeGithubOutputs({
      version: state.version,
      tag: state.tag,
      base: state.base,
      previous_tag: state.previousTag,
      commit: state.commit,
      channel: state.channel,
      installer_name: state.installerName,
    });
    console.log(
      `PREFLIGHT OK ${state.tag} channel=${state.channel} base=${state.base} commit=${state.commit}`
    );
    return;
  }
  if (command === 'prepare-artifacts') {
    const state = resolveReleaseState({ root });
    assertExpectedBase(state);
    ensureCleanTrackedTree(root);
    const sourceInstaller = path.join(
      root,
      'target',
      'release',
      'bundle',
      'nsis',
      state.installerName
    );
    const prepared = prepareArtifacts({ root, state, sourceInstaller });
    console.log(
      `ARTIFACTS OK ${state.tag} installer=${prepared.installerPath} sha256=${prepared.sha256}`
    );
    return;
  }
  const state = resolveReleaseState({ root });
  assertExpectedBase(state);
  const repo = process.env.GITHUB_REPOSITORY || '';
  if (!/^[^/\s]+\/[^/\s]+$/.test(repo)) fail('GITHUB_REPOSITORY is required');
  const runId = String(process.env.RELEASE_CI_RUN || '');
  const attempt = String(process.env.RELEASE_CI_ATTEMPT || '');
  if (!/^[1-9][0-9]*$/.test(runId) || !/^[1-9][0-9]*$/.test(attempt)) {
    fail('RELEASE_CI_RUN and RELEASE_CI_ATTEMPT are required');
  }
  const plan = defaultReadCiPlan({ repo, runId, attempt });
  const visualEvidence = envBoolean('RELEASE_VISUAL_EVIDENCE');
  const visual = verifyPublishVisual({ state, plan, visualEvidence });
  validateAttestationsFromEnv(visual === 'auto' ? true : visualEvidence);
  publishRelease({ root, state });
}

const isMain =
  process.argv[1] && path.resolve(process.argv[1]) === path.resolve(fileURLToPath(import.meta.url));

if (isMain) {
  try {
    main();
  } catch (err) {
    console.error(`RELEASE FAIL: ${err.message}`);
    process.exitCode = 1;
  }
}
