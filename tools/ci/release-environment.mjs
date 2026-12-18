import { execFileSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

// GitHub accepts any one listed reviewer. Additional users or teams would
// allow the stable release to proceed without the repository owner.
export function checkStableEnvironment(environment, policies, owner) {
  const policy = environment?.deployment_branch_policy;
  const rules = environment?.protection_rules?.filter(rule => rule.type === 'required_reviewers');
  const reviewers = rules?.[0]?.reviewers;
  if (environment?.name !== 'stable' || environment.can_admins_bypass !== false ||
      rules?.length !== 1 || reviewers?.length !== 1 || reviewers[0].type !== 'User' ||
      !owner || reviewers[0].reviewer?.login?.toLowerCase() !== owner.toLowerCase()) {
    throw new Error('Stable requires the repository owner as sole reviewer with administrator bypass disabled');
  }
  const branches = policies?.branch_policies;
  if (policy?.protected_branches !== false || policy.custom_branch_policies !== true ||
      policies?.total_count !== 1 || branches?.length !== 1 ||
      branches[0].type !== 'branch' || branches[0].name !== 'master') {
    throw new Error('Stable must allow only the master branch and no tags');
  }
}

if (process.argv[1] && pathToFileURL(process.argv[1]).href === import.meta.url) {
  const route = 'repos/' + process.env.GITHUB_REPOSITORY + '/environments/stable';
  const get = endpoint => JSON.parse(execFileSync('gh', ['api', endpoint], {
    encoding: 'utf8', timeout: 30000,
  }));
  checkStableEnvironment(get(route), get(route + '/deployment-branch-policies'), process.env.GITHUB_REPOSITORY_OWNER);
  console.log('Stable protection verified for master and owner approval');
}
