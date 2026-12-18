import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { checkStableEnvironment } from './release-environment.mjs';

const owner = { type: 'User', reviewer: { login: 'owner' } };
const master = { name: 'master', type: 'branch' };
const required = { type: 'required_reviewers', reviewers: [owner] };
const environment = {
  name: 'stable', can_admins_bypass: false, protection_rules: [required],
  deployment_branch_policy: { protected_branches: false, custom_branch_policies: true },
};
const branches = { total_count: 1, branch_policies: [master] };

test('stable requires the owner alone with no bypass and master as the sole branch', () => {
  const check = (env, policies = branches) => checkStableEnvironment(env, policies, 'Owner');
  check(environment);
  for (const bad of [
    null, {}, { ...environment, name: 'beta' }, { ...environment, can_admins_bypass: true },
    { ...environment, protection_rules: [] }, { ...environment, deployment_branch_policy: null },
    ...[[owner, owner], [], [{ type: 'Team', reviewer: { login: 'owner' } }],
      [{ type: 'User', reviewer: { login: 'other' } }]].map(reviewers =>
      ({ ...environment, protection_rules: [{ ...required, reviewers }] })),
  ]) assert.throws(() => check(bad));
  for (const policies of [null, {}, { ...branches, total_count: 2 },
    { ...branches, branch_policies: [master, master] },
    { ...branches, branch_policies: [{ ...master, type: 'tag' }] },
    { ...branches, branch_policies: [{ ...master, name: '*' }] },
  ]) assert.throws(() => check(environment, policies));
});

test('stable policy preflight and publication both check GitHub, beta needs no reviewer', () => {
  const source = readFileSync(new URL('../../.github/workflows/release.yml', import.meta.url), 'utf8').replace(/\r/g, '');
  for (const job of ['preflight', 'publish']) {
    const block = source.split('  ' + job + ':\n')[1].split(/\n  \w+:\n/)[0];
    assert.match(block, /actions: read/);
    assert.match(block, /if: inputs.channel == 'stable'\n        env:\n          GH_TOKEN: \$\{\{ github.token \}\}\n        run: node tools\/ci\/release-environment.mjs/);
    assert.ok(block.indexOf('release-environment.mjs') < block.indexOf('release.mjs ' + job));
  }
});
