import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { resolveBaseSha } from './ci-base.mjs';
import {
  validatePackageAction,
  validateReadme,
  validateReleaseWorkflow,
  validateSetupAction,
  validateUiBrowserAction,
  validateWorkflow,
} from './ci-config.mjs';
import { verifyRunIdentity, verifyRunJobs } from './release.mjs';
import { E2E_SHARDS_FULL } from './ci-reuse.mjs';
import { RUST_PART_JOB_NAMES } from './rust-parts.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const read = (rel) => readFileSync(path.join(root, rel), 'utf8').replace(/\r\n/g, '\n');
const sha = 'a'.repeat(40);

test('repository CI workflow satisfies the CI contract', () => {
  const errors = validateWorkflow(read('.github/workflows/ci.yml'));
  assert.deepEqual(errors, []);
});

test('CI-B1 rust cache and release-cfg clippy are enforced', () => {
  const valid = read('.github/workflows/ci.yml');
  assert.deepEqual(validateWorkflow(valid), []);
  const rustCacheStep = (key) =>
    `      - name: Rust build cache\n` +
    `        uses: Swatinem/rust-cache@v2\n` +
    `        with:\n` +
    `          key: ${key}\n` +
    `          cache-on-failure: false\n` +
    `          save-if: \${{ github.event_name == 'push' && github.ref == 'refs/heads/master' }}\n\n`;
  const mutations = [
    ['missing CARGO_INCREMENTAL', valid.replace(/^ *CARGO_INCREMENTAL:\s*'0'\s*\n/m, '')],
    ['missing rust cache in rust-lint job', valid.replace(rustCacheStep('rust-lint'), '')],
    ['missing rust cache in rust-tests job', valid.replace(rustCacheStep('rust-${{ matrix.part }}'), '')],
    ['missing rust cache in app job', valid.replace(rustCacheStep('app-release'), '')],
    ['save-if always true', valid.replace(/^ *save-if:.*$/m, '          save-if: true')],
    ['cache-on-failure true', valid.replace(/cache-on-failure:\s*false/, 'cache-on-failure: true')],
    [
      'missing release-cfg clippy line',
      valid.replace(
        /^ *run: cargo clippy -p mypikpak-desktop --lib --config profile\.dev\.debug-assertions=false -- -D warnings\s*\n/m,
        ''
      ),
    ],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateWorkflow(mutated).length > 0, `malformed workflow rejected: ${label}`);
  }
});

test('shared Windows setup action satisfies the CI contract', () => {
  const errors = validateSetupAction(read('.github/actions/setup/action.yml'));
  assert.deepEqual(errors, []);
});

test('repository release workflow and package action satisfy the CI contract', () => {
  assert.deepEqual(validateReleaseWorkflow(read('.github/workflows/release.yml')), []);
  assert.deepEqual(validatePackageAction(read('.github/actions/package/action.yml')), []);
});

test('PR-5 package composite enforced', () => {
  const valid = read('.github/actions/package/action.yml');
  assert.deepEqual(validatePackageAction(valid), []);
  const mutations = [
    ['not composite', valid.replace(/using:\s*composite/, 'using: node24')],
    ['adds inputs', valid.replace(/runs:/, 'inputs:\n  foo:\n    required: false\nruns:')],
    ['reads inputs', valid.replace('npm --prefix ui run build', 'npm --prefix ui run ${{ inputs.mode }}')],
    ['vars context', valid.replace(/runs:/, 'env:\n  MPV_ARCHIVE_URL: ${{ vars.MPV_ARCHIVE_URL }}\nruns:')],
    ['secret reference', valid.replace(/runs:/, 'env:\n  TOKEN: ${{ secrets.TOKEN }}\nruns:')],
    ['missing UI build', valid.replace('npm --prefix ui run build', 'npm --prefix ui run test')],
    ['missing build-release', valid.replace(/scripts\/build-release\.ps1/g, 'scripts/missing.ps1')],
    ['missing fake scan', valid.replaceAll('tools/check-release-fake.ps1', 'tools/missing.ps1')],
    ['missing binary scan', valid.replace("'target/release/mypikpak-desktop.exe'", "'target/release/missing.exe'")],
    ['missing single-NSIS check', valid.replace(/if \(\$installers\.Count -ne 1\)[^\n]*\n/, '')],
    ['missing fail-fast preference', valid.replaceAll("$ErrorActionPreference = 'Stop'\n", '')],
    ['missing exit checks', valid.replaceAll('$LASTEXITCODE -ne 0', '$LASTEXITCODE -ne 42')],
    ['shell not pwsh', valid.replaceAll('shell: pwsh', 'shell: bash')],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validatePackageAction(mutated).length > 0, `malformed package action rejected: ${label}`);
  }
});

test('PR-5 app job packages only via composite and condition', () => {
  const valid = read('.github/workflows/ci.yml');
  assert.deepEqual(validateWorkflow(valid), []);
  const mutations = [
    [
      'missing package condition',
      valid.replace(/^    if: needs\.plan\.outputs\.package == 'true'\s*$/m, ''),
    ],
    [
      'wrong package condition',
      valid.replace(/^    if: needs\.plan\.outputs\.package == 'true'\s*$/m, "    if: needs.plan.outputs.tier == 'full'"),
    ],
    [
      'missing package composite',
      valid.replace(/^      - name: Package Windows installer\n        uses: \.\/\.github\/actions\/package\s*$/m, ''),
    ],
    [
      'direct build-release step in app',
      valid.replace(
        '      - name: Package Windows installer\n        uses: ./.github/actions/package\n',
        '      - name: Package Windows installer\n        run: pwsh -NoProfile -File scripts/build-release.ps1\n'
      ),
    ],
    [
      'direct UI build in app',
      valid.replace(
        '      - name: Package Windows installer\n        uses: ./.github/actions/package\n',
        '      - name: Build UI app bundle\n        run: npm --prefix ui run build\n'
      ),
    ],
    [
      'installer artifact upload in app',
      valid.replace(
        '      - name: Package Windows installer\n        uses: ./.github/actions/package\n',
        '      - name: Package Windows installer\n        uses: ./.github/actions/package\n      - name: Upload\n        uses: actions/upload-artifact@v4\n'
      ),
    ],
    [
      'missing package output',
      valid.replace(/^      package: \$\{\{ steps\.base\.outputs\.package \}\}\s*$/m, ''),
    ],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateWorkflow(mutated).length > 0, `malformed CI workflow rejected: ${label}`);
  }
});

test('CRU-01 CRU-09 CRU-10 CRU-11 workflow mutations reject missing wiring', () => {
  const valid = read('.github/workflows/ci.yml');
  assert.deepEqual(validateWorkflow(valid), []);
  const mutations = [
    ['missing ui-visual job', valid.replace('  ui-visual:', '  ui-other:')],
    ['ui-visual missing upload', valid.replace('          name: ui-visual-${{ github.run_attempt }}', '          name: ui-unit-${{ github.run_attempt }}')],
    ['ui-unit missing app build', valid.replace('      - name: UI app build\n        run: npm --prefix ui run build\n', '')],
    ['ui-unit keeps BASE_SHA', valid.replace("      MYPIKPAK_PREVIEW_PORT: '5173'\n    steps:\n      - name: Checkout (full history)\n        uses: actions/checkout@v4\n        with:\n          fetch-depth: 0\n          persist-credentials: false\n\n      - name: Shared UI browser setup\n        uses: ./.github/actions/ui-browser\n\n      - name: UI typecheck", "      BASE_SHA: x\n      MYPIKPAK_PREVIEW_PORT: '5173'\n    steps:\n      - name: Checkout (full history)\n        uses: actions/checkout@v4\n        with:\n          fetch-depth: 0\n          persist-credentials: false\n\n      - name: Shared UI browser setup\n        uses: ./.github/actions/ui-browser\n\n      - name: UI typecheck")],
    ['plan missing actions read', valid.replace('      contents: read\n      actions: read\n', '      contents: read\n')],
    ['GH_TOKEN moved off plan step', valid.replace('          GH_TOKEN: ${{ github.token }}\n', '')],
    ['extra permissions on e2e', valid.replace('  e2e:\n    name: E2E shard ${{ matrix.shard }}\n', '  e2e:\n    name: E2E shard ${{ matrix.shard }}\n    permissions:\n      contents: read\n')],
    ['drop e2e download-artifact', valid.replace('uses: actions/download-artifact@v4', 'uses: actions/other@v4')],
    ['drop e2e-last-failed call', valid.replace('tools/ci/e2e-last-failed.mjs', 'tools/ci/missing.mjs')],
    ['drop continue-on-error on download', valid.replace('        continue-on-error: true\n', '')],
    ['drop ui-visual from UI full needs', valid.replace('    needs: [plan, ui-unit, ui-visual, e2e]\n', '    needs: [plan, ui-unit, e2e]\n')],
    ['drop flag validation in ci-required', valid.replace("if ($outputs.$flagName -notin @('true', 'false')) {", 'if ($false) {')],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateWorkflow(mutated).length > 0, `malformed workflow rejected: ${label}`);
  }
  const rel = read('.github/workflows/release.yml');
  assert.deepEqual(validateReleaseWorkflow(rel), []);
  const relMissingActions = rel.replace(
    '    permissions:\n      contents: read\n      actions: read\n\n  package:',
    '    permissions:\n      contents: read\n\n  package:'
  );
  assert.notEqual(relMissingActions, rel);
  assert.ok(validateReleaseWorkflow(relMissingActions).length > 0);
});

test('PR-5 release package job shape (MPV env, cache, no merge gates)', () => {
  const valid = read('.github/workflows/release.yml');
  assert.deepEqual(validateReleaseWorkflow(valid), []);
  const mutations = [
    ['missing MPV env', valid.replace(/\n *MPV_ARCHIVE_URL:\s*\$\{\{\s*vars\.MPV_ARCHIVE_URL\s*\}\}\s*\n/g, '\n')],
    ['missing rust cache', valid.replace(/      - name: Rust build cache\n        uses: Swatinem\/rust-cache@v2\n        with:\n          key: app-release\n          cache-on-failure: false\n          save-if: \$\{\{ github\.ref == 'refs\/heads\/master' \}\}\n/, '')],
    ['wrong cache key', valid.replace(/key:\s*app-release/, 'key: rust-full')],
    ['merge gate in package', valid.replace(
      '      - name: Hash release artifacts and prepare notes',
      '      - name: Foundation gates\n        run: node tools/guards/run-all.mjs --merge --base HEAD\n      - name: Hash release artifacts and prepare notes'
    )],
    ['direct build-release step', valid.replace('        uses: ./.github/actions/package', '        run: pwsh -NoProfile -File scripts/build-release.ps1')],
    ['missing package composite', valid.replace(/      - name: Package Windows installer\n        uses: \.\/\.github\/actions\/package\s*\n/, '')],
    ['missing range gate', valid.replace('        run: node tools/guards/run-all.mjs --check --base $env:BASE_SHA\n', '')],
    ['ci_run_id input', valid.replace('      previous_tag:', '      ci_run_id:\n        required: false\n        type: string\n      previous_tag:')],
    ['missing publish visual recheck inputs', valid.replace(/^          RELEASE_CI_RUN:.*\n          RELEASE_CI_ATTEMPT:.*\n/m, '')],
    ['missing package permissions', valid.replace(/      contents: read\n      actions: read\n    env:\n      RELEASE_INSTALLER:/, '      contents: read\n    env:\n      RELEASE_INSTALLER:')],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateReleaseWorkflow(mutated).length > 0, `malformed release workflow rejected: ${label}`);
  }
});

test('CIB2-R1 release preflight installs UI dependencies before the range gate', () => {
  const valid = read('.github/workflows/release.yml');
  assert.deepEqual(validateReleaseWorkflow(valid), []);
  const installStep =
    '      - name: Install UI dependencies\n' +
    '        shell: pwsh\n' +
    '        run: |\n' +
    '          npm --prefix ui ci\n' +
    '          if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }\n';
  assert.ok(valid.includes(installStep));
  const removed = valid.replace(installStep, '');
  assert.notEqual(removed, valid);
  assert.ok(validateReleaseWorkflow(removed).length > 0, 'missing UI dependency install rejected');
  const gateRun = '        run: node tools/guards/run-all.mjs --check --base $env:BASE_SHA\n';
  const movedAfterGate = removed.replace(gateRun, gateRun + installStep);
  assert.notEqual(movedAfterGate, removed);
  assert.ok(validateReleaseWorkflow(movedAfterGate).length > 0, 'install after range gate rejected');
});

test('CD3 ported verifyRun identity checks accept only matching successful runs and jobs', () => {
  const commit = 'a'.repeat(40);
  const run = {
    id: 123,
    workflow_id: 777,
    path: '.github/workflows/ci.yml',
    event: 'push',
    repository: { full_name: 'example/repo' },
    head_repository: { full_name: 'example/repo' },
    head_branch: 'master',
    head_sha: commit,
    run_attempt: 2,
    status: 'completed',
    conclusion: 'success',
  };
  const scope = {
    repo: 'example/repo',
    sha: commit,
    id: '123',
    workflowPath: '.github/workflows/ci.yml',
    workflowId: 777,
    events: ['push', 'schedule'],
  };
  assert.equal(verifyRunIdentity(run, scope), 2);
  for (const bad of [
    { event: 'pull_request' },
    { head_branch: 'int/x' },
    { workflow_id: 778 },
    { id: 124 },
    { path: '.github/workflows/release.yml' },
    { status: 'queued' },
    { conclusion: 'failure' },
    { head_sha: 'b'.repeat(40) },
    { repository: { full_name: 'other/repo' } },
    { head_repository: null },
  ]) {
    assert.throws(() => verifyRunIdentity({ ...run, ...bad }, scope));
  }
  const jobs = ['Plan', 'Fast gates', 'UI full', 'UI unit', 'UI visual', 'Rust lint', ...RUST_PART_JOB_NAMES, 'Rust full', 'ci-required'].map((name) => ({
    name,
    run_attempt: 2,
    status: 'completed',
    conclusion: 'success',
  }));
  for (let shard = 1; shard <= E2E_SHARDS_FULL; shard += 1) {
    jobs.push({
      name: `E2E shard ${shard}`,
      run_attempt: 2,
      status: 'completed',
      conclusion: 'success',
    });
  }
  jobs.push({ name: 'Windows app build', run_attempt: 2, status: 'completed', conclusion: 'skipped' });
  assert.equal(verifyRunJobs(jobs, { attempt: 2, packageFlag: false, e2eShards: E2E_SHARDS_FULL }), 2);
  assert.throws(() => verifyRunJobs(jobs, { attempt: 3, packageFlag: false, e2eShards: E2E_SHARDS_FULL }));
  assert.throws(() => verifyRunJobs(jobs, { attempt: 2, packageFlag: true, e2eShards: E2E_SHARDS_FULL }));
  assert.throws(() => verifyRunJobs(jobs.slice(1), { attempt: 2, packageFlag: false, e2eShards: E2E_SHARDS_FULL }));
  assert.throws(() => verifyRunJobs([...jobs, jobs[0]], { attempt: 2, packageFlag: false, e2eShards: E2E_SHARDS_FULL }));
  assert.throws(() => verifyRunJobs(jobs, { attempt: 2, packageFlag: false, e2eShards: 4 }));
  assert.throws(() => verifyRunJobs(jobs, { attempt: 2, packageFlag: false }));
  assert.throws(() =>
    verifyRunJobs(
      jobs.map((job) => (job.name === 'Fast gates' ? { ...job, run_attempt: 1 } : job)),
      { attempt: 2, packageFlag: false, e2eShards: E2E_SHARDS_FULL }
    )
  );
  for (const bad of ['skipped', 'cancelled', 'failure']) {
    assert.throws(() =>
      verifyRunJobs(
        jobs.map((job) => (job.name === 'Fast gates' ? { ...job, conclusion: bad } : job)),
        { attempt: 2, packageFlag: false, e2eShards: E2E_SHARDS_FULL }
      )
    );
  }
});

test('CD3/CD4 release workflow fails closed on package, smoke and publish verification', () => {
  const yaml = read('.github/workflows/release.yml');
  const validate = (source) => {
    assert.match(source, /needs: \[preflight, package\]/);
    assert.match(source, /needs\.package\.result == 'success'/);
    assert.doesNotMatch(source, /continue-on-error/);
    assert.doesNotMatch(source, /evidence\.mjs|ci-evidence\.json/);
    assert.match(source, /uses: \.\/\.github\/actions\/package/);
    const stages = [
      'uses: ./.github/actions/package',
      'installer-smoke.ps1',
      'release.mjs prepare-artifacts',
      'release.mjs publish',
    ];
    let cursor = 0;
    for (const stage of stages) {
      const next = source.indexOf(stage, cursor);
      assert.ok(next >= cursor, stage);
      cursor = next + stage.length;
    }
    const pkg = source.split('  package:\n')[1].split('  publish:\n')[0];
    assert.match(pkg, /actions: read/);
    assert.match(pkg, /contents: read/);
    assert.match(pkg, /tools\/ci\/installer-smoke\.ps1/);
    assert.doesNotMatch(pkg, /run-all|--merge/);
    assert.doesNotMatch(pkg, /actions\/download-artifact@/);
    assert.doesNotMatch(source, /scripts\/build-release\.ps1/);
  };
  validate(yaml);
  for (const gate of ['uses: ./.github/actions/package', 'installer-smoke.ps1', 'actions: read']) {
    assert.throws(() => validate(yaml.replaceAll(gate, 'removed')));
  }
  const smoke = read('tools/ci/installer-smoke.ps1');
  for (const rule of ['RUNNER_ENVIRONMENT', 'github-hosted', 'WaitForExit', 'libmpv-2.dll',
    'check-release-fake.ps1', 'uninstall.exe', 'Get-FileHash', '.digest', 'Upgrade']) {
    assert.ok(smoke.includes(rule), rule);
  }
});

test('CI README documents setup, branches, env, gate approval, compare and artifacts', () => {
  const errors = validateReadme(read('tools/ci/README.md'));
  assert.deepEqual(errors, []);
});

test('smoke and control-size matrix specs named by the workflow exist', () => {
  for (const rel of [
    'ui/tests/e2e/auth2b-login.spec.ts',
    'ui/tests/e2e/m2-browse.spec.ts',
    'ui/tests/e2e/journeys/j5-search.spec.ts',
    'ui/tests/e2e/m8b-player.spec.ts',
    'ui/tests/e2e/col1-collections.spec.ts',
    'ui/tests/e2e/cons-r16-control-size-matrix.spec.ts',
  ]) {
    assert.ok(read(rel).length > 0, `${rel} exists`);
  }
});

test('workflow is rejected when required triggers, permissions, jobs, setup or artifacts are malformed', () => {
  const valid = read('.github/workflows/ci.yml');
  const mutations = [
    ['missing pull_request trigger', valid.replace(/^  pull_request:\s*$/m, '')],
    ['missing int/** push branch', valid.replace(/\s*-\s*['"]?int\/\*\*['"]?\s*\n/, '\n')],
    ['base input not required', valid.replace(/required:\s*true/, 'required: false')],
    ['renamed input base-sha', valid.replace(/^      base:/gm, '      base-sha:')],
    ['missing workflow_dispatch trigger', valid.replace(/^  workflow_dispatch:\s*$/m, '  manual-only:')],
    ['write permission', valid.replace(/contents:\s*read/, 'contents: write')],
    ['no ci-required job', valid.replace(/^  ci-required:\s*$/m, '  not-required:')],
    ['missing timeout', valid.replace(/^(\s*)timeout-minutes:\s*\d+\s*$/m, '$1')],
    ['shallow checkout', valid.replace(/fetch-depth:\s*0/, 'fetch-depth: 1')],
    ['secret reference', valid.replace(/permissions:/, 'env:\n  TOKEN: ${{ secrets.TOKEN }}\npermissions:')],
    ['missing base resolver call', valid.replace(/tools\/ci\/ci-base\.mjs/g, 'tools/ci/missing.mjs')],
    ['missing visual compare', valid.replace(/tools\/visual\/compare\.mjs/g, 'tools/visual/missing.mjs')],
    [
      'ui job uses shared setup',
      valid.replace(
        '      - name: UI typecheck\n',
        '      - name: Shared setup\n        uses: ./.github/actions/setup\n\n      - name: UI typecheck\n'
      ),
    ],
    ['ui job missing include-hidden-files', valid.replace(/\n *include-hidden-files:\s*true\s*\n/, '\n')],
    [
      'hidden flag only in a comment',
      valid.replace(/\n *include-hidden-files:\s*true\s*\n/, '\n          # include-hidden-files: true\n'),
    ],
    [
      'ui artifact paths widened',
      valid.replace('          path: .shots\n', '          path: .\n'),
    ],
    [
      'e2e artifact paths widened',
      valid.replace('            ui/dist/playwright\n', '            .\n'),
    ],
    [
      'missing MPV env in workflow',
      valid.replace(/\n *MPV_ARCHIVE_URL:\s*\$\{\{\s*vars\.MPV_ARCHIVE_URL\s*\}\}\s*\n/g, '\n'),
    ],
    [
      'rust-lint job missing UI build',
      valid.replace(
        '      - name: Build UI app bundle\n        run: npm --prefix ui run build\n\n      - name: Rust format check',
        '      - name: Rust format check'
      ),
    ],
    [
      'rust-tests UI build missing desktop guard',
      valid.replace("        if: matrix.part == 'desktop'\n", ''),
    ],
    [
      'plan job wrong base input',
      valid.replace(/INPUT_BASE:\s*\$\{\{\s*inputs\.base\s*\}\}/, "INPUT_BASE: ${{ inputs['base-sha'] }}"),
    ],
    [
      'plan missing ci-plan upload',
      valid.replace(/name:\s*ci-plan-\$\{\{\s*github\.run_attempt\s*\}\}/, 'name: other-plan'),
    ],
    [
      'plan ci-plan short retention',
      valid.replace(/^          retention-days:\s*30\s*$/m, '          retention-days: 14'),
    ],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateWorkflow(mutated).length > 0, `malformed workflow rejected: ${label}`);
  }
});

test('setup action is rejected when Node, Rust, Tauri, MPV, fail-fast or secrets are malformed', () => {
  const valid = read('.github/actions/setup/action.yml');
  const mutations = [
    ['not composite', valid.replace(/using:\s*composite/, 'using: node24')],
    ['adds inputs', valid.replace(/runs:/, 'inputs:\n  foo:\n    required: false\nruns:')],
    ['node not 24', valid.replace(/node-version:\s*['"]?24['"]?/, "node-version: '20'")],
    ['missing npm ci', valid.replace(/npm --prefix ui ci/, 'npm --prefix ui install')],
    ['unpinned Rust', valid.replace(/RUST_VERSION:\s*['"]?1\.\d+\.\d+['"]?/, 'RUST_VERSION: stable')],
    ['wrong Rust pin', valid.replace(/'1\.100\.0'/, "'1.92.0'")],
    ['missing Rust version verification', valid.replace(/-notmatch/, '-match')],
    ['unpinned Tauri', valid.replace(/TAURI_CLI_VERSION:\s*['"]?2\.\d+\.\d+['"]?/, 'TAURI_CLI_VERSION: latest')],
    ['wrong Tauri pin', valid.replace(/'2\.12\.6'/, "'2.12.7'")],
    ['stale Tauri cache key', valid.replace(/-2\.12\.6/, '-2.12.7')],
    ['missing Tauri force', valid.replace(/\s+--force\b/, '')],
    ['force only in a comment', valid.replace(/\s+--force\b/, '\n        # --force')],
    ['missing Tauri version comparison', valid.replace(/\$installed\s+-ne\s+\$env:TAURI_CLI_VERSION/, '$installed -ne ""')],
    ['missing MPV guard', valid.replace(/IsNullOrWhiteSpace\(\$env:MPV_ARCHIVE_URL\)/, 'IsNullOrWhiteSpace($env.OTHER_URL)')],
    ['vars context in composite', valid.replace(/runs:/, 'env:\n  MPV_ARCHIVE_URL: ${{ vars.MPV_ARCHIVE_URL }}\nruns:')],
    ['missing vendor script', valid.replace(/scripts\/vendor-libmpv\.ps1/g, 'scripts/missing.ps1')],
    ['secret reference', valid.replace(/runs:/, 'env:\n  TOKEN: ${{ secrets.TOKEN }}\nruns:')],
    ['missing fail-fast preference', valid.replace(/\$ErrorActionPreference\s*=\s*'Stop'\r?\n/g, '')],
    ['missing native exit checks', valid.replace(/\$LASTEXITCODE\s*-ne\s*0/g, '$LASTEXITCODE -ne 42')],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateSetupAction(mutated).length > 0, `malformed setup action rejected: ${label}`);
  }
});

test('CI README rejects stale base-sha wording and comment-only documentation', () => {
  const valid = read('tools/ci/README.md');
  const stale = valid.replace('# CI (GitHub Actions)', '# CI (GitHub Actions)\n\nbase-sha');
  assert.notEqual(stale, valid);
  assert.ok(validateReadme(stale).length > 0, 'base-sha wording rejected');

  const commented = `${valid.replace(/include-hidden-files/g, 'hidden flag')}\n<!-- include-hidden-files -->\n`;
  assert.notEqual(commented, valid);
  assert.ok(validateReadme(commented).length > 0, 'comment-only documentation rejected');
});

test('base SHA resolves from workflow_call input and manual release workflow_dispatch input', () => {
  for (const eventName of ['workflow_call', 'workflow_dispatch']) {
    assert.equal(resolveBaseSha({ eventName, inputBase: sha }), sha);
    assert.throws(
      () => resolveBaseSha({ eventName, inputBase: '' }),
      new RegExp(`${eventName} requires base`)
    );
    assert.throws(
      () => resolveBaseSha({ eventName, inputBase: 'not-a-sha' }),
      /40-character hex SHA/
    );
  }
  // Regression: a reusable workflow called from a manually dispatched release
  // workflow receives workflow_dispatch, not workflow_call.
  assert.equal(resolveBaseSha({ eventName: 'workflow_dispatch', inputBase: sha }), sha);
});

test('base SHA resolves from push before', () => {
  assert.equal(
    resolveBaseSha({ eventName: 'push', pushBefore: sha }),
    sha
  );
  assert.throws(
    () => resolveBaseSha({ eventName: 'push', pushBefore: '0'.repeat(40), runGit: () => ({ status: 128, stdout: '', stderr: 'no master' }) }),
    /cannot resolve push base/
  );
  assert.equal(
    resolveBaseSha({
      eventName: 'push',
      pushBefore: '0'.repeat(40),
      runGit: (args) => {
        assert.deepEqual(args, ['merge-base', 'origin/master', 'HEAD']);
        return { status: 0, stdout: `${sha}\n`, stderr: '' };
      },
    }),
    sha
  );
});

test('base SHA resolves from PR merge-base via git', () => {
  let called = null;
  const result = resolveBaseSha({
    eventName: 'pull_request',
    prBaseRef: 'int/0.12.0',
    runGit: (args) => {
      called = args;
      return { status: 0, stdout: `${sha}\n`, stderr: '' };
    },
  });
  assert.equal(result, sha);
  assert.deepEqual(called, ['merge-base', 'origin/int/0.12.0', 'HEAD']);
  assert.throws(
    () => resolveBaseSha({ eventName: 'pull_request', prBaseRef: '', runGit: () => ({ status: 0, stdout: sha, stderr: '' }) }),
    /pull_request requires GITHUB_BASE_REF/
  );
  assert.throws(
    () => resolveBaseSha({
      eventName: 'pull_request',
      prBaseRef: 'master',
      runGit: () => ({ status: 128, stdout: '', stderr: 'fatal: no merge base' }),
    }),
    /git merge-base failed/
  );
  assert.throws(
    () => resolveBaseSha({
      eventName: 'pull_request',
      prBaseRef: 'master',
      runGit: () => ({ status: 0, stdout: 'bogus\n', stderr: '' }),
    }),
    /40-character hex SHA/
  );
});

test('unsupported events and malformed SHA inputs are rejected', () => {
  assert.throws(() => resolveBaseSha({ eventName: 'issues' }), /unsupported CI event/);
  assert.throws(() => resolveBaseSha({ eventName: 'push', pushBefore: '1234' }), /40-character hex SHA/);
});

test('setup defaults to the verified LGPL archive when no mirror is configured', () => {
  assert.ok(read('.github/actions/setup/action.yml').includes("$env:MPV_ARCHIVE_URL = 'https://github.com/zhongfly/mpv-winbuild/releases/download/2026-12-24-af4a2cd749/mpv-dev-lgpl-x86_64-20261224-git-af4a2cd749.7z'"));
});

test('CI-B3 ui-browser composite enforced', () => {
  const valid = read('.github/actions/ui-browser/action.yml');
  assert.deepEqual(validateUiBrowserAction(valid), []);
  const mutations = [
    ['not composite', valid.replace(/using:\s*composite/, 'using: node24')],
    ['adds inputs', valid.replace(/runs:/, 'inputs:\n  foo:\n    required: false\nruns:')],
    ['reads inputs', valid.replace('npm --prefix ui ci --no-audit --no-fund', 'npm --prefix ui ci ${{ inputs.mode }}')],
    ['vars context', valid.replace(/runs:/, 'env:\n  FOO: ${{ vars.FOO }}\nruns:')],
    ['secret reference', valid.replace(/runs:/, 'env:\n  TOKEN: ${{ secrets.TOKEN }}\nruns:')],
    ['missing npm ci', valid.replace(/npm --prefix ui ci[^\n]*/, 'npm --prefix ui install')],
    ['wrong font URL', valid.replace('165c01b46ea533872e002e0785ff17e44f6d97d8', '0'.repeat(40))],
    ['wrong font hash', valid.replace('D68BAFCB48A2707749396AA12BBBD833CB70401F3A9A689FD2902C7E0D295964', '0'.repeat(64))],
    ['missing font registration', valid.replaceAll('AddFontResourceW', 'AddFontResourceX')],
    ['missing chromium install', valid.replace('playwright install chromium', 'playwright install firefox')],
    ['missing fail-fast preference', valid.replaceAll("$ErrorActionPreference = 'Stop'\n", '')],
    ['missing exit checks', valid.replaceAll('$LASTEXITCODE -ne 0', '$LASTEXITCODE -ne 42')],
    ['shell not pwsh', valid.replaceAll('shell: pwsh', 'shell: bash')],
    ['wrong node version', valid.replace(/node-version:\s*'24'/, "node-version: '20'")],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateUiBrowserAction(mutated).length > 0, `malformed ui-browser action rejected: ${label}`);
  }

  const workflow = read('.github/workflows/ci.yml');
  assert.deepEqual(validateWorkflow(workflow), []);
  const workflowMutations = [
    [
      'direct font install in ui-unit',
      workflow.replace(
        '      - name: UI typecheck\n',
        "      - name: Font\n        run: Invoke-WebRequest 'https://raw.githubusercontent.com/notofonts/noto-cjk/165c01b46ea533872e002e0785ff17e44f6d97d8/Sans/Variable/TTF/Subset/NotoSansSC-VF.ttf' -OutFile $env:RUNNER_TEMP\\NotoSansSC-VF.ttf\n\n      - name: UI typecheck\n"
      ),
    ],
    [
      'direct Playwright install in rust',
      workflow.replace(
        '      - name: Rust format check\n',
        '      - name: Chromium\n        run: npx --prefix ui playwright install chromium\n\n      - name: Rust format check\n'
      ),
    ],
    [
      'ui-unit without ui-browser',
      workflow.replace(
        '      - name: Shared UI browser setup\n        uses: ./.github/actions/ui-browser\n\n      - name: UI typecheck',
        '      - name: UI typecheck'
      ),
    ],
    [
      'e2e without ui-browser',
      workflow.replace(
        '      - name: Shared UI browser setup\n        uses: ./.github/actions/ui-browser\n\n      - name: Compute previous attempt',
        '      - name: Compute previous attempt'
      ),
    ],
  ];
  for (const [label, mutated] of workflowMutations) {
    assert.notEqual(mutated, workflow, `mutation applied: ${label}`);
    assert.ok(validateWorkflow(mutated).length > 0, `malformed workflow rejected: ${label}`);
  }
});

test('CI-B3 e2e matrix is sharded, isolated and fail-slow', () => {
  const valid = read('.github/workflows/ci.yml');
  assert.deepEqual(validateWorkflow(valid), []);
  const mutations = [
    ['drop fail-fast false', valid.replace('      fail-fast: false\n', '')],
    ['fail-fast true', valid.replace('      fail-fast: false\n', '      fail-fast: true\n')],
    [
      'matrix not from fromJSON',
      valid.replace(
        '        shard: ${{ fromJSON(needs.plan.outputs.e2e_shards_list) }}\n',
        '        shard: [1, 2, 3, 4]\n'
      ),
    ],
    ['drop e2e-shards filter', valid.replace('node tools/ci/e2e-shards.mjs ${{ matrix.shard }} $env:E2E_SHARDS', 'echo broken')],
    ['re-add --shard= in full step', valid.replace('--reporter=dot,json $filter @extra\n', '--shard=${{ matrix.shard }}/$env:E2E_SHARDS --reporter=dot,json $filter @extra\n')],
    ['set --workers=2', valid.replaceAll('--workers=1', '--workers=2')],
    [
      'drop the base of the scoped spec filter',
      valid.replace(
        '      E2E_BASE: ${{ needs.plan.outputs.e2e_base }}\n      E2E_SHARDS:',
        '      E2E_SHARDS:'
      ),
    ],
    ['drop E2E_SHARDS env', valid.replace('      E2E_SHARDS: ${{ needs.plan.outputs.e2e_shards }}\n', '')],
    [
      'drop PLAYWRIGHT_JSON_OUTPUT_NAME',
      valid.replace('      PLAYWRIGHT_JSON_OUTPUT_NAME: dist/playwright-report-${{ matrix.shard }}.json\n', ''),
    ],
    [
      'time report path counted from the repository root',
      valid.replace('PLAYWRIGHT_JSON_OUTPUT_NAME: dist/', 'PLAYWRIGHT_JSON_OUTPUT_NAME: ui/dist/'),
    ],
    [
      'missing time report goes unnoticed',
      valid.replace("{ throw 'Missing time report of this shard' }", '{ exit 0 }'),
    ],
    [
      'drop scoped spec filter',
      valid.replace(
        'npx --prefix ui playwright test --config ui/playwright.config.ts --workers=1 --reporter=dot,json $filter @extra',
        'npx --prefix ui playwright test --config ui/playwright.config.ts --workers=1 --reporter=dot,json'
      ),
    ],
    [
      'drop e2e artifact name',
      valid.replace(
        '          name: ui-e2e-${{ github.run_attempt }}-shard-${{ matrix.shard }}',
        '          name: ui-e2e-${{ github.run_attempt }}'
      ),
    ],
    [
      'drop competing workers comment',
      valid.replace('        # Avoid competing Chromium workers during first-paint measurements.\n', ''),
    ],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateWorkflow(mutated).length > 0, `malformed workflow rejected: ${label}`);
  }
});

test('CI-B3 UI full aggregates unit, visual and every shard', () => {
  const valid = read('.github/workflows/ci.yml');
  assert.deepEqual(validateWorkflow(valid), []);
  const mutations = [
    [
      'drop aggregator always()',
      valid.replace(
        "    if: always() && needs.plan.result == 'success'",
        "    if: needs.plan.result == 'success'"
      ),
    ],
    [
      'drop aggregator plan success check',
      valid.replace(
        "    if: always() && needs.plan.result == 'success'",
        '    if: always()'
      ),
    ],
    [
      'drop e2e from aggregator needs',
      valid.replace('    needs: [plan, ui-unit, ui-visual, e2e]\n', '    needs: [plan, ui-unit, ui-visual]\n'),
    ],
    [
      'aggregator ignores e2e',
      valid.replace(
        "            @{ Name = 'e2e'; Flag = $env:RUN_E2E; Result = $env:E2E_RESULT }\n",
        ''
      ),
    ],
    [
      'aggregator interpolates results',
      valid.replace(
        'Write-Host "UI FAILED: $($bad -join \', \')"',
        'Write-Host "UI FAILED: ui-unit=${{ needs.ui-unit.result }}"'
      ),
    ],
    [
      'aggregator wrong runner',
      valid.replace('    runs-on: ubuntu-latest\n', '    runs-on: windows-2025\n'),
    ],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateWorkflow(mutated).length > 0, `malformed workflow rejected: ${label}`);
  }
});

test('F5 ui-visual does not run redundant UI preview build', () => {
  const valid = read('.github/workflows/ci.yml');
  assert.deepEqual(validateWorkflow(valid), []);
  const readded = valid.replace(
    '      - name: Visual compare against base SHA\n',
    '      - name: UI preview build\n        run: npm --prefix ui run build:preview\n\n      - name: Visual compare against base SHA\n'
  );
  assert.notEqual(readded, valid);
  assert.ok(validateWorkflow(readded).length > 0);
});

function extractJobScript(yaml, jobKey) {
  const lines = yaml.replace(/\r\n/g, '\n').split('\n');
  const jobHeader = `  ${jobKey}:`;
  const jobStart = lines.findIndex((line) => line === jobHeader);
  assert.ok(jobStart >= 0, `missing job ${jobKey}`);
  let jobEnd = lines.length;
  for (let i = jobStart + 1; i < lines.length; i += 1) {
    if (/^  [a-zA-Z0-9_-]+:\s*$/.test(lines[i])) {
      jobEnd = i;
      break;
    }
  }
  const jobLines = lines.slice(jobStart + 1, jobEnd);
  const runIdx = jobLines.findIndex((line) => /^\s+run:\s*\|\s*$/.test(line));
  assert.ok(runIdx >= 0, `missing run: | in job ${jobKey}`);
  const runIndent = /^ */.exec(jobLines[runIdx])[0].length;
  const body = [];
  for (let i = runIdx + 1; i < jobLines.length; i += 1) {
    const line = jobLines[i];
    if (line.trim() === '') {
      body.push('');
      continue;
    }
    if (/^ */.exec(line)[0].length <= runIndent) break;
    body.push(line);
  }
  const minIndent = Math.min(
    ...body.filter((line) => line.trim() !== '').map((line) => /^ */.exec(line)[0].length)
  );
  return body.map((line) => (line.trim() === '' ? '' : line.slice(minIndent))).join('\n');
}

test('F6 UI full and ci-required PowerShell scripts enforce planned/reused/empty/failure cases', (t) => {
  const probe = spawnSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command', '$PSVersionTable.PSVersion.ToString()'], {
    encoding: 'utf8',
  });
  if (probe.error?.code === 'ENOENT') {
    t.skip('pwsh is not installed');
    return;
  }
  assert.equal(probe.status, 0, probe.stderr);

  const yaml = read('.github/workflows/ci.yml');
  const uiFullScript = extractJobScript(yaml, 'ui');
  const rustFullScript = extractJobScript(yaml, 'rust');
  const ciRequiredScript = extractJobScript(yaml, 'ci-required');

  const runPwsh = (script, extraEnv) =>
    spawnSync('pwsh', ['-NoProfile', '-NonInteractive', '-Command', script], {
      env: { ...process.env, ...extraEnv },
      encoding: 'utf8',
    });

  // UI full cases
  const uiCases = [
    ['all success', { RUN_UNIT: 'true', RUN_VISUAL: 'true', RUN_E2E: 'true', UI_UNIT_RESULT: 'success', UI_VISUAL_RESULT: 'success', E2E_RESULT: 'success' }, 0],
    ['planned failure', { RUN_UNIT: 'true', RUN_VISUAL: 'true', RUN_E2E: 'true', UI_UNIT_RESULT: 'failure', UI_VISUAL_RESULT: 'success', E2E_RESULT: 'success' }, 1],
    ['planned skipped', { RUN_UNIT: 'true', RUN_VISUAL: 'true', RUN_E2E: 'true', UI_UNIT_RESULT: 'success', UI_VISUAL_RESULT: 'skipped', E2E_RESULT: 'success' }, 1],
    ['planned cancelled', { RUN_UNIT: 'true', RUN_VISUAL: 'true', RUN_E2E: 'true', UI_UNIT_RESULT: 'success', UI_VISUAL_RESULT: 'success', E2E_RESULT: 'cancelled' }, 1],
    ['reused skipped', { RUN_UNIT: 'false', RUN_VISUAL: 'true', RUN_E2E: 'false', UI_UNIT_RESULT: 'skipped', UI_VISUAL_RESULT: 'success', E2E_RESULT: 'skipped' }, 0],
    ['reused success', { RUN_UNIT: 'false', RUN_VISUAL: 'true', RUN_E2E: 'true', UI_UNIT_RESULT: 'success', UI_VISUAL_RESULT: 'success', E2E_RESULT: 'success' }, 1],
    ['empty flag', { RUN_UNIT: '', RUN_VISUAL: 'true', RUN_E2E: 'true', UI_UNIT_RESULT: 'success', UI_VISUAL_RESULT: 'success', E2E_RESULT: 'success' }, 1],
  ];
  for (const [label, env, expected] of uiCases) {
    const res = runPwsh(uiFullScript, env);
    assert.equal(res.status, expected, `UI full ${label}: stdout=${res.stdout} stderr=${res.stderr}`);
  }

  // Rust full cases
  for (const [label, env, expected] of [
    ['both success', { RUST_LINT_RESULT: 'success', RUST_TESTS_RESULT: 'success' }, 0],
    ['lint failed', { RUST_LINT_RESULT: 'failure', RUST_TESTS_RESULT: 'success' }, 1],
    ['tests failed', { RUST_LINT_RESULT: 'success', RUST_TESTS_RESULT: 'failure' }, 1],
    ['lint skipped', { RUST_LINT_RESULT: 'skipped', RUST_TESTS_RESULT: 'success' }, 1],
    ['tests cancelled', { RUST_LINT_RESULT: 'success', RUST_TESTS_RESULT: 'cancelled' }, 1],
  ]) {
    const res = runPwsh(rustFullScript, env);
    assert.equal(res.status, expected, `Rust full ${label}: stdout=${res.stdout} stderr=${res.stderr}`);
  }

  // ci-required cases
  const makeNeeds = ({
    plan = 'success',
    fast = 'success',
    ui = 'success',
    rust = 'success',
    app = 'success',
    run_unit = 'true',
    run_visual = 'true',
    run_e2e = 'true',
    run_rust = 'true',
    pkg = 'true',
  } = {}) =>
    JSON.stringify({
      plan: { result: plan, outputs: { run_unit, run_visual, run_e2e, run_rust, package: pkg } },
      fast: { result: fast },
      ui: { result: ui },
      rust: { result: rust },
      app: { result: app },
    });

  const ciCases = [
    ['all success', makeNeeds(), 0],
    ['plan failure', makeNeeds({ plan: 'failure', fast: 'skipped', ui: 'skipped', rust: 'skipped', app: 'skipped' }), 1],
    ['planned failure', makeNeeds({ rust: 'failure' }), 1],
    ['planned skipped', makeNeeds({ app: 'skipped' }), 1],
    ['planned cancelled', makeNeeds({ ui: 'cancelled' }), 1],
    ['reused skipped', makeNeeds({ run_rust: 'false', rust: 'skipped', pkg: 'false', app: 'skipped' }), 0],
    ['reused success', makeNeeds({ run_rust: 'false', rust: 'success' }), 1],
    ['empty flag', makeNeeds({ run_unit: '' }), 1],
    ['fast failure', makeNeeds({ fast: 'failure' }), 1],
  ];
  for (const [label, needsJson, expected] of ciCases) {
    const res = runPwsh(ciRequiredScript, { NEEDS_JSON: needsJson });
    assert.equal(res.status, expected, `ci-required ${label}: stdout=${res.stdout} stderr=${res.stderr}`);
  }
});

test('CSP-01..04 CSP-07 PR-8 workflow and package mutations reject missing wiring or debug overrides', () => {
  const valid = read('.github/workflows/ci.yml');
  assert.deepEqual(validateWorkflow(valid), []);
  const mutations = [
    ['plan runs npm ci', valid.replace('      - name: Resolve base SHA\n', '      - name: Install\n        run: npm --prefix ui ci\n\n      - name: Resolve base SHA\n')],
    ['rust-tests fail-fast true', valid.replace('  rust-tests:\n    name: Rust tests ${{ matrix.part }}\n    needs: plan\n    if: needs.plan.outputs.run_rust == \'true\'\n    strategy:\n      fail-fast: false', '  rust-tests:\n    name: Rust tests ${{ matrix.part }}\n    needs: plan\n    if: needs.plan.outputs.run_rust == \'true\'\n    strategy:\n      fail-fast: true')],
    ['rust-tests adds --test filter', valid.replace('cargo test @pkgArgs --no-fail-fast -- --show-output', 'cargo test @pkgArgs --test backend_foundation --no-fail-fast -- --show-output')],
    ['rust-lint missing debug=0', valid.replace("      CARGO_PROFILE_DEV_DEBUG: '0'\n", '')],
    ['rust-tests missing test debug=0', valid.replace("    env:\n      MPV_ARCHIVE_URL: ${{ vars.MPV_ARCHIVE_URL }}\n      CARGO_PROFILE_DEV_DEBUG: '0'\n      CARGO_PROFILE_TEST_DEBUG: '0'\n    steps:\n      - name: Checkout (full history)\n        uses: actions/checkout@v4\n        with:\n          fetch-depth: 0\n          persist-credentials: false\n\n      - name: Shared Windows setup\n        uses: ./.github/actions/setup\n\n      - name: Rust build cache\n        uses: Swatinem/rust-cache@v2\n        with:\n          key: rust-${{ matrix.part }}", "    env:\n      MPV_ARCHIVE_URL: ${{ vars.MPV_ARCHIVE_URL }}\n      CARGO_PROFILE_DEV_DEBUG: '0'\n    steps:\n      - name: Checkout (full history)\n        uses: actions/checkout@v4\n        with:\n          fetch-depth: 0\n          persist-credentials: false\n\n      - name: Shared Windows setup\n        uses: ./.github/actions/setup\n\n      - name: Rust build cache\n        uses: Swatinem/rust-cache@v2\n        with:\n          key: rust-${{ matrix.part }}")],
    ['app sets CARGO_PROFILE_DEV_DEBUG', valid.replace('  app:\n    name: Windows app build\n    needs: plan\n    if: needs.plan.outputs.package == \'true\'\n    runs-on: windows-2025\n    timeout-minutes: 120\n    env:\n      MPV_ARCHIVE_URL: ${{ vars.MPV_ARCHIVE_URL }}\n', '  app:\n    name: Windows app build\n    needs: plan\n    if: needs.plan.outputs.package == \'true\'\n    runs-on: windows-2025\n    timeout-minutes: 120\n    env:\n      MPV_ARCHIVE_URL: ${{ vars.MPV_ARCHIVE_URL }}\n      CARGO_PROFILE_DEV_DEBUG: \'0\'\n')],
    ['temporary files stay on the system drive', valid.replaceAll('"TEMP=$env:RUNNER_TEMP"', '"TEMP=$env:TEMP"')],
    ['rust aggregator drops run_rust guard', valid.replace("    if: always() && needs.plan.result == 'success' && needs.plan.outputs.run_rust == 'true'", "    if: always() && needs.plan.result == 'success'")],
  ];
  for (const [label, mutated] of mutations) {
    assert.notEqual(mutated, valid, `mutation applied: ${label}`);
    assert.ok(validateWorkflow(mutated).length > 0, `malformed workflow rejected: ${label}`);
  }

  const pkg = read('.github/actions/package/action.yml');
  assert.ok(validatePackageAction(pkg + "\nenv:\n  CARGO_PROFILE_DEV_DEBUG: '0'\n").length > 0);
  const rel = read('.github/workflows/release.yml');
  assert.ok(validateReleaseWorkflow(rel + "\nenv:\n  CARGO_PROFILE_TEST_DEBUG: '0'\n").length > 0);
});