import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const required = ['Fast gates', 'UI full', 'Rust full', 'Windows app build', 'ci-required'];

export function verifyRun(run, jobs, { repo, sha, workflowId, id }) {
  if (String(run.id) !== id || !Number.isSafeInteger(workflowId) || run.workflow_id !== workflowId ||
      run.path !== '.github/workflows/ci.yml' || run.event !== 'push' ||
      run.repository?.full_name !== repo || run.head_repository?.full_name !== repo ||
      run.head_branch !== 'master' || run.head_sha !== sha ||
      run.status !== 'completed' || run.conclusion !== 'success' ||
      !Number.isSafeInteger(run.run_attempt) || run.run_attempt < 1) {
    throw new Error('CD3 expected successful master push CI for the exact release commit');
  }
  if (jobs.length !== required.length || !required.every(name => jobs.some(job =>
    job.name === name && job.run_attempt === run.run_attempt &&
    job.status === 'completed' && job.conclusion === 'success'))) {
    throw new Error('CD3 requires every full CI job to succeed on the same attempt');
  }
  return run.run_attempt;
}

export function verifyEvidence(evidence, expected, files) {
  if (files.length !== 2 || !files.includes(expected.installer) || !files.includes('ci-evidence.json')) {
    throw new Error('CD3 unexpected installer artifact contents');
  }
  for (const [key, value] of Object.entries({ ...expected, tier: 'full' })) {
    if (!value || evidence[key] !== value) throw new Error('CD3 mismatch in ' + key);
  }
}

function source(env) {
  const id = env.CI_RUN_ID || env.GITHUB_RUN_ID;
  if (!/^[1-9][0-9]*$/.test(id)) throw new Error('CD3 invalid CI run id');
  let attempt = env.GITHUB_RUN_ATTEMPT;
  if (env.CI_RUN_ID) {
    const repo = env.GITHUB_REPOSITORY;
    const api = suffix => JSON.parse(execFileSync('gh', ['api', 'repos/' + repo + '/actions/' + suffix],
      { encoding: 'utf8', timeout: 30000 }));
    const workflowId = api('workflows/ci.yml').id;
    const run = api('runs/' + id);
    const result = api('runs/' + id + '/attempts/' + run.run_attempt + '/jobs?per_page=100');
    if (result.total_count !== result.jobs.length) throw new Error('CD3 incomplete jobs');
    attempt = verifyRun(run, result.jobs, { repo, sha: env.GITHUB_SHA, workflowId, id });
  }
  if (!/^[1-9][0-9]*$/.test(attempt)) throw new Error('CD3 invalid CI attempt');
  appendFileSync(env.GITHUB_OUTPUT, 'run_id=' + id + '\nattempt=' + attempt + '\n');
}

function verify(env) {
  const folder = 'target/release/bundle/nsis';
  const files = readdirSync(folder, { withFileTypes: true });
  if (files.some(file => !file.isFile())) throw new Error('CD3 expected regular files');
  const installer = env.RELEASE_INSTALLER;
  const sha256 = createHash('sha256').update(readFileSync(path.join(folder, installer))).digest('hex');
  const evidence = JSON.parse(readFileSync(path.join(folder, 'ci-evidence.json'), 'utf8'));
  verifyEvidence(evidence, { sha: env.GITHUB_SHA, base: env.RELEASE_BASE, installer, sha256 },
    files.map(file => file.name));
  console.log('CD3 verified ' + installer + ' SHA256=' + sha256);
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  if (process.argv[2] === 'source') source(process.env);
  else if (process.argv[2] === 'verify') verify(process.env);
  else throw new Error('Expected source or verify');
}
