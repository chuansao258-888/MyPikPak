import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

import { resolveBaseSha } from './ci-base.mjs';
import { validateSetupAction, validateWorkflow, validateReadme } from './ci-config.mjs';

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
    ['missing rust cache in rust job', valid.replace(rustCacheStep('rust-full'), '')],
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
      valid.replace(
        '          path: |\n            ui/dist/playwright\n            .shots\n',
        '          path: |\n            .\n'
      ),
    ],
    [
      'missing MPV env in workflow',
      valid.replace(/\n *MPV_ARCHIVE_URL:\s*\$\{\{\s*vars\.MPV_ARCHIVE_URL\s*\}\}\s*\n/g, '\n'),
    ],
    [
      'rust job missing UI build',
      valid.replace(
        '      - name: Build UI app bundle\n        run: npm --prefix ui run build\n\n      - name: Rust format check',
        '      - name: Rust format check'
      ),
    ],
    [
      'fast job wrong base input',
      valid.replace(/INPUT_BASE:\s*\$\{\{\s*inputs\.base\s*\}\}/, "INPUT_BASE: ${{ inputs['base-sha'] }}"),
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
  assert.ok(read('.github/actions/setup/action.yml').includes("$env:MPV_ARCHIVE_URL = 'https://github.com/zhongfly/mpv-winbuild/releases/download/2026-11-24-35efcf53d5/mpv-dev-lgpl-x86_64-20261124-git-35efcf53d5.7z'"));
});