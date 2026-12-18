import { execFileSync } from 'node:child_process';
import { appendFileSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
import {
  isCiToolsFile,
  isPackagingSensitive,
  isReleaseMetaDoc,
  isReleaseMetaFile,
} from './release-policy.mjs';

const hash = /^[a-f0-9]{40}$/;
const localFeature = /^ui\/src\/features\/(duplicates|trash)\/[\w/-]+\.(?:ts|tsx|css)$/;
const spec = /^ui\/tests\/e2e\/[\w/-]+\.spec\.ts$/;
export const E2E_SHARDS_FULL = 4;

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

export function classify({ event, ref }, files, isMeta = () => false) {
  if (!['push', 'pull_request'].includes(event) || !files.length) return 'full';
  const releaseMeta = (file) => isReleaseMetaDoc(file) || isMeta(file);
  if (files.every(releaseMeta)) return 'docs';
  if (files.some(isCiToolsFile) && files.every((file) => releaseMeta(file) || isCiToolsFile(file))) {
    return 'ci-tools';
  }
  if (!files.every((file) => releaseMeta(file) || localFeature.test(file) || spec.test(file) ||
    /^ui\/tests\/unit\/[\w-]+\.test\.tsx?$/.test(file))) return 'full';
  return ref === 'refs/heads/master' ? 'master-ui' : 'ui';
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

export function resolvePlan(context, base, run = gitRun) {
  const { event, ref, sha } = context;
  if (event === 'push' && ref.startsWith('refs/heads/int/') &&
      sha === run('rev-parse', 'origin/master')) {
    return { tier: 'duplicate', base, package: false, e2eShards: e2eShardsFor('duplicate') };
  }
  const files = changes(base, run);
  const contents = new Map();
  const text = (revision, file) => {
    const key = `${revision}:${file}`;
    if (!contents.has(key)) contents.set(key, readAt(run, revision, file));
    return contents.get(key);
  };
  const isMeta = (file) => isReleaseMetaFile(file, text(base, file), text('HEAD', file));
  const tier = classify(context, files, isMeta);
  const packaging = ['push', 'pull_request'].includes(event) &&
    !['docs', 'duplicate', 'ci-tools'].includes(tier) &&
    files.some((file) => {
      if (!isPackagingSensitive(file)) return false;
      return !isMeta(file);
    });
  return { tier, base, package: packaging, e2eShards: e2eShardsFor(tier) };
}

export function scopedSpecs(files) {
  const names = new Set(['auth2b-login','m2-browse','j5-search','m8b-player','col1-collections',
    'cons-r16-control-size-matrix']);
  for (const file of files) {
    if (spec.test(file)) names.add(file.split('/').at(-1).split('.')[0]);
    switch (file.match(localFeature)?.[1]) {
      case 'duplicates': names.add('dup-duplicates'); break;
      case 'trash': names.add('m4-trash'); names.add('trh-trash-fresh'); break;
    }
  }
  return [...names];
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { GITHUB_EVENT_NAME: event, GITHUB_REF: ref, GITHUB_SHA: sha, BASE_SHA: base } = process.env;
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
          '\n'
      );
      writeFileSync(
        'ci-plan.json',
        JSON.stringify({
          sha,
          base: plan.base,
          tier: plan.tier,
          package: plan.package,
          e2eShards: plan.e2eShards,
          event,
        }) + '\n'
      );
      console.log(plan);
      break;
    }
    case 'specs':
      console.log('(' + scopedSpecs(changes(base, gitRun)).join('|') + ')\\.spec\\.ts$');
      break;
    default: throw new Error('Expected plan or specs');
  }
}
