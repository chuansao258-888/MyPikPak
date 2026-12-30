import { spawnSync } from 'node:child_process';

function ghFail(message) {
  const error = new Error(message);
  error.name = 'GitHubRunsError';
  throw error;
}

export function ghApiJson(endpoint, { run = spawnSync, env = process.env } = {}) {
  const result = run('gh', ['api', endpoint], {
    encoding: 'utf8',
    timeout: 60000,
    maxBuffer: 64 * 1024 * 1024,
    env,
  });
  if (result.error) ghFail(`gh api ${endpoint} could not start: ${result.error.message}`);
  if (result.status !== 0) {
    ghFail(`gh api ${endpoint} failed: ${(result.stderr || result.stdout || '').trim()}`);
  }
  try {
    return JSON.parse(result.stdout);
  } catch (err) {
    ghFail(`gh api ${endpoint} returned invalid JSON: ${err.message}`);
  }
}

export function ghWorkflowId(repo, workflow, options = {}) {
  const data = ghApiJson(`repos/${repo}/actions/workflows/${workflow}`, options);
  if (!Number.isSafeInteger(data?.id)) ghFail(`gh api workflows/${workflow} returned no workflow id`);
  return data.id;
}

export function defaultListRuns({ repo, workflow, sha, ...options }) {
  const runs = [];
  for (let page = 1; page <= 50; page += 1) {
    const data = ghApiJson(
      `repos/${repo}/actions/workflows/${workflow}/runs?head_sha=${sha}&per_page=100&page=${page}`,
      options
    );
    if (!Array.isArray(data?.workflow_runs)) ghFail(`gh api workflow runs for ${workflow} returned no runs`);
    runs.push(...data.workflow_runs);
    const total = Number(data.total_count ?? runs.length);
    if (data.workflow_runs.length < 100 || runs.length >= total) break;
  }
  return runs;
}

export function defaultListCiRuns({ repo, maxPages = 5, ...options }) {
  const runs = [];
  for (let page = 1; page <= maxPages; page += 1) {
    const data = ghApiJson(
      `repos/${repo}/actions/workflows/ci.yml/runs?per_page=100&page=${page}`,
      options
    );
    if (!Array.isArray(data?.workflow_runs)) ghFail('gh api workflow runs for ci.yml returned no runs');
    runs.push(...data.workflow_runs);
    const total = Number(data.total_count ?? runs.length);
    if (data.workflow_runs.length < 100 || runs.length >= total) break;
  }
  return runs;
}

export function defaultGetJobs({ repo, runId, attempt, ...options }) {
  const jobs = [];
  let total = null;
  for (let page = 1; page <= 50; page += 1) {
    const data = ghApiJson(
      `repos/${repo}/actions/runs/${runId}/attempts/${attempt}/jobs?per_page=100&page=${page}`,
      options
    );
    if (!Array.isArray(data?.jobs)) ghFail(`gh api jobs for run ${runId} returned no jobs`);
    if (total === null) total = Number(data.total_count ?? data.jobs.length);
    jobs.push(...data.jobs);
    if (data.jobs.length < 100 || jobs.length >= total) break;
  }
  if (jobs.length !== total) ghFail(`gh api jobs for run ${runId} attempt ${attempt} are incomplete`);
  return jobs;
}
