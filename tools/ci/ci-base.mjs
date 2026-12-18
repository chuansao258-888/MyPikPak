#!/usr/bin/env node
import { spawnSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

const SHA_RE = /^[0-9a-fA-F]{40}$/;
const ZERO_SHA_RE = /^0{40}$/;

function defaultRunGit(args) {
  return spawnSync('git', args, {
    encoding: 'utf8',
    maxBuffer: 16 * 1024 * 1024,
  });
}

function checkSha(value, label) {
  const trimmed = String(value ?? '').trim();
  if (!SHA_RE.test(trimmed)) {
    throw new Error(`${label} must be a 40-character hex SHA (got "${trimmed}")`);
  }
  return trimmed.toLowerCase();
}

function gitMergeBase(args, runGit, label) {
  const result = runGit(args);
  if (result.error) throw new Error(`git merge-base failed: ${result.error.message}`);
  if (result.status !== 0) {
    const detail = String(result.stderr ?? '').trim() || `exit ${result.status}`;
    throw new Error(`git merge-base failed: ${detail}`);
  }
  const first = String(result.stdout ?? '').trim().split(/\s+/)[0] ?? '';
  return checkSha(first, label);
}

export function resolveBaseSha(options = {}) {
  const eventName = String(options.eventName ?? process.env.GITHUB_EVENT_NAME ?? '').trim();
  const runGit = options.runGit ?? defaultRunGit;

  if (eventName === 'workflow_call' || eventName === 'workflow_dispatch') {
    const input = options.inputBase ?? process.env.INPUT_BASE ?? '';
    const trimmed = String(input).trim();
    if (!trimmed) throw new Error(`${eventName} requires base input`);
    return checkSha(trimmed, `${eventName} base`);
  }

  if (eventName === 'pull_request') {
    const baseRef = String(
      options.prBaseRef ?? process.env.GITHUB_BASE_REF ?? process.env.PR_BASE_REF ?? ''
    ).trim();
    if (!baseRef) throw new Error('pull_request requires GITHUB_BASE_REF');
    if (!/^[A-Za-z0-9._/-]+$/.test(baseRef)) {
      throw new Error(`pull_request base ref is invalid: ${baseRef}`);
    }
    return gitMergeBase(
      ['merge-base', `origin/${baseRef}`, 'HEAD'],
      runGit,
      'pull_request merge-base'
    );
  }

  if (eventName === 'schedule') {
    const result = runGit(['describe', '--tags', '--abbrev=0', '--match', 'v[0-9]*', 'HEAD^']);
    if (result.status !== 0) throw new Error('Cannot resolve nightly comparison tag');
    return gitMergeBase(['rev-parse', '--verify', '--end-of-options',
      result.stdout.trim() + '^{commit}'], runGit, 'nightly tag');
  }

  if (eventName === 'push') {
    const before = String(options.pushBefore ?? process.env.PUSH_BEFORE ?? '').trim();
    if (!before) throw new Error('push requires github.event.before');
    const candidate = checkSha(before, 'push before');
    if (!ZERO_SHA_RE.test(candidate)) return candidate;
    try {
      return gitMergeBase(['merge-base', 'origin/master', 'HEAD'], runGit, 'push base');
    } catch (error) {
      throw new Error(
        `cannot resolve push base for a new branch (before is all zeroes): ${error.message}`
      );
    }
  }

  throw new Error(`unsupported CI event: ${eventName || '(missing GITHUB_EVENT_NAME)'}`);
}

export function main() {
  const base = resolveBaseSha();
  process.stdout.write(`${base}\n`);
  return 0;
}

const invokedDirectly =
  process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href;

if (invokedDirectly) {
  try {
    main();
  } catch (error) {
    console.error(`CI base error: ${error.message}`);
    process.exitCode = 1;
  }
}
