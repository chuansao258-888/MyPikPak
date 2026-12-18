import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';

const git = (...args) => execFileSync('git', args, { encoding: 'utf8' }).trimEnd();
const hash = /^[a-f0-9]{40}$/;
const localFeature = /^ui\/src\/features\/(duplicates|trash)\/[\w/-]+\.(?:ts|tsx|css)$/;
const spec = /^ui\/tests\/e2e\/[\w/-]+\.spec\.ts$/;
const docs = /^(?:README(?:\.zh-CN)?|CHANGELOG(?:\.zh-CN)?)\.md$/;

export function classify({ event, ref }, files) {
  if (!['push', 'pull_request'].includes(event) || !files.length) return 'full';
  if (files.every(file => docs.test(file))) return 'docs';
  if (!files.every(file => docs.test(file) || localFeature.test(file) || spec.test(file) ||
    /^ui\/tests\/unit\/[\w-]+\.test\.tsx?$/.test(file))) return 'full';
  return ref === 'refs/heads/master' ? 'master-ui' : 'ui';
}

function changes(base, run) {
  if (!hash.test(base)) throw new Error('Invalid CI base');
  // A rename out of a shared module must still include the removed path.
  return run('diff', '--no-renames', '--name-only', '-z', base, 'HEAD').split('\0').filter(Boolean);
}

export function resolvePlan(context, base, run = git) {
  const { event, ref, sha } = context;
  if (event === 'push' && ref.startsWith('refs/heads/int/') &&
      sha === run('rev-parse', 'origin/master')) return { tier: 'duplicate', base };
  const files = changes(base, run);
  if (event === 'push' && ref === 'refs/heads/master') {
    const tag = run('describe','--tags','--abbrev=0','--match','v[0-9]*','HEAD^');
    const prior = run('rev-parse', '--verify', '--end-of-options', tag + '^{commit}');
    // A follow-up push can be part of the same unpublished release candidate.
    if (changes(prior, run).some(file =>
      ['Cargo.toml','ui/package.json','crates/desktop/tauri.conf.json'].includes(file))) {
      return { tier: 'full', base: prior };
    }
  }
  return { tier: classify(context, files), base };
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

export function evidence({ sha, base, tier, installer }, bytes) {
  if (!hash.test(sha) || !hash.test(base) || !['full','master-ui'].includes(tier) ||
      !/^MyPikPak_[\w.-]+_x64-setup\.exe$/.test(installer) || !bytes.length) {
    throw new Error('Invalid CI installer evidence');
  }
  return { sha, base, tier, installer, sha256: createHash('sha256').update(bytes).digest('hex') };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const { GITHUB_EVENT_NAME: event, GITHUB_REF: ref, GITHUB_SHA: sha, BASE_SHA: base, TIER: tier } = process.env;
  if (git('rev-parse','HEAD') !== sha) throw new Error('Checkout does not match run');
  switch (process.argv[2]) {
    case 'plan': {
      const plan = resolvePlan({ event, ref, sha }, process.argv[3]);
      appendFileSync(process.env.GITHUB_OUTPUT, 'tier=' + plan.tier + '\nbase_sha=' + plan.base + '\n');
      console.log(plan);
      break;
    }
    case 'specs':
      console.log('(' + scopedSpecs(changes(base, git)).join('|') + ')\\.spec\\.ts$');
      break;
    case 'evidence': {
      const dir = 'target/release/bundle/nsis/';
      const files = readdirSync(dir).filter(name => name.endsWith('-setup.exe'));
      if (files.length !== 1) throw new Error('Expected one installer');
      const data = evidence({ sha, base, tier, installer: files[0] }, readFileSync(dir + files[0]));
      writeFileSync(dir + 'ci-evidence.json', JSON.stringify(data) + '\n');
      break;
    }
    default: throw new Error('Expected plan, specs or evidence');
  }
}
