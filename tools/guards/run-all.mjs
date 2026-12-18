#!/usr/bin/env node
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const USAGE =
  'node tools/guards/run-all.mjs [--staged | --check | --merge] [--base <sha>] [--commit-msg <file>]';

function git(args, cwd) {
  return spawnSync('git', ['-C', cwd, ...args], {
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
  });
}

function findRepoRoot(startDir) {
  const res = git(['rev-parse', '--show-toplevel'], startDir);
  if (res.status === 0 && res.stdout.trim()) return res.stdout.trim();
  return startDir;
}

function parseArgs(argv) {
  const flags = { staged: false, check: false, merge: false, commitMsg: null, base: null };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--staged') flags.staged = true;
    else if (arg === '--check') flags.check = true;
    else if (arg === '--merge') flags.merge = true;
    else if (arg === '--base') {
      const value = argv[i + 1];
      if (!value || value.startsWith('--')) {
        console.error(`GATE FAIL: missing value for --base\nfix: run ${USAGE}`);
        process.exit(2);
      }
      flags.base = value;
      i += 1;
    } else if (arg.startsWith('--base=')) {
      const value = arg.slice('--base='.length);
      if (!value || value.startsWith('--')) {
        console.error(`GATE FAIL: missing value for --base\nfix: run ${USAGE}`);
        process.exit(2);
      }
      flags.base = value;
    } else if (arg === '--commit-msg') {
      const value = argv[i + 1];
      if (!value) {
        console.error(`GATE FAIL: missing value for --commit-msg\nfix: run ${USAGE}`);
        process.exit(2);
      }
      flags.commitMsg = value;
      i += 1;
    } else {
      console.error(`GATE FAIL: unknown argument ${arg}\nfix: run ${USAGE}`);
      process.exit(2);
    }
  }
  const modes = [flags.staged, flags.check, flags.merge].filter(Boolean).length;
  if (modes > 1) {
    console.error(`GATE FAIL: choose one of --staged, --check, --merge\nfix: run ${USAGE}`);
    process.exit(2);
  }
  if (flags.staged && flags.base) {
    console.error(`GATE FAIL: --base is only valid with --check or --merge\nfix: run ${USAGE}`);
    process.exit(2);
  }
  return flags;
}

function isCi(env = process.env) {
  return env.CI === 'true' || env.CI === '1' || env.GITHUB_ACTIONS === 'true';
}

function isGitHubHostedWindows(env = process.env) {
  return (
    env.GITHUB_ACTIONS === 'true' &&
    env.RUNNER_OS === 'Windows' &&
    env.RUNNER_ENVIRONMENT !== 'self-hosted'
  );
}

function localMainRoot(root) {
  const res = git(['rev-parse', '--path-format=absolute', '--git-common-dir'], root);
  if (res.status !== 0 || res.error) return root;
  const common = res.stdout.trim();
  if (!common) return root;
  return path.dirname(path.resolve(common));
}

function heavyPs1Path(root, env = process.env) {
  const override = env.MYPIKPAK_HEAVY_PS1;
  if (override && override.trim()) return path.resolve(root, override.trim());
  return path.join(localMainRoot(root), '.local', 'tools', 'heavy.ps1');
}

function resolveBase(root, flags, mode) {
  if (flags.base) {
    const verify = git(['rev-parse', '--verify', '--quiet', `${flags.base}^{commit}`], root);
    if (verify.error || verify.status !== 0 || !verify.stdout.trim()) {
      console.error(`GATE FAIL: invalid --base ref ${JSON.stringify(flags.base)}\nfix: run ${USAGE}`);
      process.exit(2);
    }
    return verify.stdout.trim();
  }
  if (mode === 'staged') return null;
  if (isCi()) {
    console.error(`GATE FAIL: CI requires --base <sha> for --${mode}\nfix: run ${USAGE}`);
    process.exit(2);
  }
  if (mode !== 'merge') return null;
  if (currentBranch(root) === 'master') {
    // Include committed work since the previous release, even on a clean master.
    const tag = git(['describe', '--tags', '--abbrev=0', '--match', 'v[0-9]*', 'HEAD^'], root);
    const previous = git(['rev-parse', '--verify', tag.status === 0 ? tag.stdout.trim() + '^{commit}' : 'HEAD^'], root);
    if (previous.status === 0 && previous.stdout.trim()) return previous.stdout.trim();
    const head = git(['rev-parse', '--verify', 'HEAD'], root);
    if (head.status === 0 && head.stdout.trim()) return head.stdout.trim();
  }
  const mergeBase = git(['merge-base', 'HEAD', 'master'], root);
  if (mergeBase.status === 0 && mergeBase.stdout.trim()) return mergeBase.stdout.trim();
  console.error(
    `GATE FAIL: cannot determine local --merge base (merge-base HEAD master failed); pass --base <sha>\nfix: run ${USAGE}`
  );
  process.exit(2);
}

function stagedNames(root) {
  const res = git(['diff', '--cached', '--name-only', '--diff-filter=ACMR'], root);
  if (res.status !== 0 || res.error) {
    const detail = (res.stderr || res.error?.message || 'git failed').trim();
    throw new Error(`git diff --cached failed: ${detail}`);
  }
  return res.stdout
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

function wipDowngradeWarning(name) {
  console.log(
    `GATE WARN: wip( snapshot on lane branch; ${name} failed (downgraded)`
  );
}

function runSubGate(root, name, script, args, { downgrade = false } = {}) {
  const full = path.join(root, script);
  if (!existsSync(full)) {
    console.error(
      `GATE FAIL: sub-gate ${name} missing (${script}); fix: restore ${script} (the gate is incomplete without it)`
    );
    if (downgrade) {
      wipDowngradeWarning(name);
      return 'downgraded';
    }
    return 'failed';
  }
  const res = spawnSync(process.execPath, [full, ...args], {
    cwd: root,
    encoding: 'utf8',
    timeout: 600000,
    maxBuffer: 64 * 1024 * 1024,
  });
  if (res.stdout) process.stdout.write(res.stdout);
  if (res.stderr) process.stderr.write(res.stderr);
  if (res.error || res.status !== 0) {
    if (downgrade) {
      wipDowngradeWarning(name);
      return 'downgraded';
    }
    const why = res.error ? `crashed: ${res.error.message}` : `failed (exit ${res.status})`;
    console.error(`GATE FAIL: sub-gate ${name} ${why}; fix: run node ${script} from the repository root`);
    return 'failed';
  }
  return 'ok';
}

function runUiGuards(root, includeArch, { downgrade = false } = {}) {
  const name = 'ui-guards';
  const targets = ['tests/unit/guards'];
  if (includeArch) targets.push('tests/unit/architecture-boundaries.test.ts');
  const vitestEntry = path.join(root, 'ui', 'node_modules', 'vitest', 'vitest.mjs');
  if (!existsSync(vitestEntry)) {
    console.error(
      'GATE FAIL: UI guard runner missing (ui/node_modules/vitest/vitest.mjs); fix: run npm --prefix ui ci'
    );
    if (downgrade) {
      wipDowngradeWarning(name);
      return 'downgraded';
    }
    return 'failed';
  }
  const res = spawnSync(
    process.execPath,
    [vitestEntry, 'run', '--root', 'ui', ...targets],
    {
      cwd: root,
      encoding: 'utf8',
      timeout: 600000,
      maxBuffer: 64 * 1024 * 1024,
    }
  );
  if (res.stdout) process.stdout.write(res.stdout);
  if (res.stderr) process.stderr.write(res.stderr);
  if (res.error || res.status !== 0) {
    if (downgrade) {
      wipDowngradeWarning(name);
      return 'downgraded';
    }
    const why = res.error ? `crashed: ${res.error.message}` : `failed (exit ${res.status})`;
    console.error(
      `GATE FAIL: UI guards ${why}; fix: run node ui/node_modules/vitest/vitest.mjs run --root ui tests/unit/guards from the repository root`
    );
    return 'failed';
  }
  return 'ok';
}

function runCargo(root, name, cargoArgs, cargoLine) {
  let res;
  if (isGitHubHostedWindows()) {
    res = spawnSync('cargo', cargoArgs, {
      cwd: root,
      encoding: 'utf8',
      timeout: 1800000,
      maxBuffer: 64 * 1024 * 1024,
    });
  } else {
    const heavyPs1 = heavyPs1Path(root);
    if (!existsSync(heavyPs1)) {
      console.error(
        `GATE FAIL: ${name} gate needs heavy.ps1 at ${heavyPs1}; fix: restore ${heavyPs1} or set MYPIKPAK_HEAVY_PS1 to an existing heavy.ps1 (cargo gates are never skipped)`
      );
      return false;
    }
    // heavy.ps1 is a PowerShell script: bare `-p` would be parsed as one of its
    // own parameters, so the cargo line goes through `cmd /c "..."` (PK-008).
    const powershellArgs = ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', heavyPs1, 'cmd', '/c', cargoLine];
    res = spawnSync('pwsh', powershellArgs, {
      cwd: root,
      encoding: 'utf8',
      timeout: 1800000,
      maxBuffer: 64 * 1024 * 1024,
    });
    if (res.error && res.error.code === 'ENOENT') {
      res = spawnSync('powershell', powershellArgs, {
        cwd: root,
        encoding: 'utf8',
        timeout: 1800000,
        maxBuffer: 64 * 1024 * 1024,
      });
    }
  }
  if (res.stdout) process.stdout.write(res.stdout);
  if (res.stderr) process.stderr.write(res.stderr);
  if (res.error || res.status !== 0) {
    const why = res.error ? `crashed: ${res.error.message}` : `failed (exit ${res.status})`;
    console.error(`GATE FAIL: ${name} gate ${why}`);
    return false;
  }
  return true;
}

function runCargoTest(root, { name, packageName, test, testRel, filter = null }) {
  const testFile = path.join(root, testRel);
  if (!existsSync(testFile)) {
    console.error(
      `GATE FAIL: ${name} test missing at ${testRel}; fix: restore ${testRel} (the merge gate is incomplete without it)`
    );
    return false;
  }
  const cargoArgs = ['test', '-p', packageName, '--test', test, ...(filter ? [filter] : [])];
  const cargoLine = `cargo test -p ${packageName} --test ${test}${filter ? ` ${filter}` : ''}`;
  return runCargo(root, name, cargoArgs, cargoLine);
}

function runCargoClippy(root) {
  const cargoArgs = ['clippy', '--workspace', '--all-targets', '--', '-D', 'warnings'];
  const cargoLine = 'cargo clippy --workspace --all-targets -- -D warnings';
  return runCargo(root, 'clippy', cargoArgs, cargoLine);
}

// Release builds compile the debug-only modules out (debug_assertions=false,
// no dev-fake), so the dev-profile clippy gate never sees their dead limits.
function runCargoClippyReleaseCfg(root) {
  const config = 'profile.dev.debug-assertions=false';
  const cargoArgs = ['clippy', '-p', 'mypikpak-desktop', '--lib', '--config', config, '--', '-D', 'warnings'];
  const cargoLine = `cargo clippy -p mypikpak-desktop --lib --config ${config} -- -D warnings`;
  return runCargo(root, 'clippy_release_cfg', cargoArgs, cargoLine);
}

// Merge-only node gates (2026-12-17: a lane merged a test that broke `tsc`, and an
// entry-path change broke a guard self-test, both unseen by the merge gate).
function runNodeGate(root, name, args, cwd, fix) {
  // A nested `node --test` under a parent test runner reports to the parent and
  // exits 0 when NODE_TEST_CONTEXT is inherited; the gate needs its own exit code.
  // Inside a git hook, git exports GIT_DIR / GIT_INDEX_FILE / …: fixture repos
  // created by the guard self-tests would then write to the real repository
  // (2026-12-17 incident: shared config set bare, worktree HEAD moved). Strip them.
  const env = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (/^GIT_/i.test(key) || key === 'NODE_TEST_CONTEXT') continue;
    env[key] = value;
  }
  const res = spawnSync(process.execPath, args, {
    env,
    cwd,
    encoding: 'utf8',
    timeout: 1800000,
    maxBuffer: 64 * 1024 * 1024,
  });
  if (res.error || res.status !== 0) {
    if (res.stdout) process.stdout.write(res.stdout.split(/\r?\n/).slice(-60).join('\n') + '\n');
    if (res.stderr) process.stderr.write(res.stderr.split(/\r?\n/).slice(-30).join('\n') + '\n');
    const why = res.error ? `crashed: ${res.error.message}` : `failed (exit ${res.status})`;
    console.error(`GATE FAIL: ${name} gate ${why}; fix: ${fix}`);
    return false;
  }
  console.log(`GATE OK ${name}`);
  return true;
}

function runUiTypecheck(root) {
  const uiDir = path.join(root, 'ui');
  if (!existsSync(path.join(uiDir, 'package.json'))) return true;
  const tsc = path.join(uiDir, 'node_modules', 'typescript', 'bin', 'tsc');
  if (!existsSync(tsc)) {
    console.error('GATE FAIL: ui-typecheck gate needs ui/node_modules; fix: run npm --prefix ui ci');
    return false;
  }
  return runNodeGate(root, 'ui-typecheck', [tsc, '--noEmit'], uiDir, 'run npm --prefix ui run typecheck and fix the type errors');
}

function runGuardSelfTests(root) {
  const dir = path.join(root, 'tools', 'guards');
  const files = existsSync(dir)
    ? readdirSync(dir).filter((name) => name.endsWith('.test.mjs')).map((name) => path.join('tools', 'guards', name))
    : [];
  if (files.length === 0) return true;
  return runNodeGate(
    root,
    'guard-selftests',
    ['--test', '--test-reporter=dot', ...files],
    root,
    'run node --test tools/guards/*.test.mjs and fix the failing guard test (a gate change must keep its own tests green)'
  );
}

function currentBranch(root) {
  const res = git(['symbolic-ref', '--short', 'HEAD'], root);
  return res.status === 0 ? res.stdout.trim() : '';
}

function commitMessageSubject(msgFile) {
  let message;
  try {
    message = readFileSync(msgFile, 'utf8');
  } catch {
    return '';
  }
  const line = message.split(/\r?\n/).find((raw) => !raw.startsWith('#')) || '';
  return line.trim();
}

async function isWipDowngradeMode(root, flags) {
  if (!flags.staged) return false;
  let isProtectedBranch;
  try {
    const mod = await import('./foundation-gate.mjs');
    isProtectedBranch = mod.isProtectedBranch;
  } catch {
    return false;
  }
  if (typeof isProtectedBranch !== 'function') return false;
  const branch = currentBranch(root);
  if (isProtectedBranch(branch)) return false;
  if (flags.commitMsg) {
    return /^wip\(/.test(commitMessageSubject(flags.commitMsg));
  }
  return process.env.MYPIKPAK_WIP_SNAPSHOT === '1';
}

async function main() {
  const flags = parseArgs(process.argv.slice(2));
  const root = findRepoRoot(process.cwd());
  const mode = flags.staged ? 'staged' : flags.merge ? 'merge' : 'check';
  const base = resolveBase(root, flags, mode);
  const wipMode = await isWipDowngradeMode(root, flags);
  const checks = [];
  if (mode === 'staged') {
    const foundationArgs = flags.commitMsg
      ? ['--hook', 'commit-msg', flags.commitMsg]
      : ['--hook', 'pre-commit'];
    checks.push(['foundation-gate', 'tools/guards/foundation-gate.mjs', foundationArgs]);
    checks.push(['eslint-gate', 'tools/guards/eslint-gate.mjs', ['--staged']]);
    checks.push(['cpd-diff', 'tools/guards/cpd-diff.mjs', ['--staged']]);
    checks.push(['reuse-dup', 'tools/guards/reuse.mjs', ['dup-check', '--staged']]);
    checks.push(['reuse-catalog', 'tools/guards/reuse-catalog.mjs', ['--check']]);
  } else {
    if (base) checks.push(['range', 'tools/guards/range.mjs', ['--base', base]]);
    checks.push(['foundation-gate', 'tools/guards/foundation-gate.mjs', ['--check']]);
    checks.push(['eslint-gate', 'tools/guards/eslint-gate.mjs', ['--check']]);
    checks.push(['cpd-diff', 'tools/guards/cpd-diff.mjs', base ? ['--check', '--base', base] : ['--check']]);
    checks.push(['reuse-dup', 'tools/guards/reuse.mjs', base ? ['dup-check', '--base', base] : ['dup-check']]);
    checks.push(['reuse-catalog', 'tools/guards/reuse-catalog.mjs', ['--check']]);
  }
  let ok = true;
  let downgraded = 0;
  for (const [name, script, args] of checks) {
    const downgrade = wipMode && name !== 'foundation-gate';
    const result = runSubGate(root, name, script, args, { downgrade });
    if (result === 'failed') ok = false;
    else if (result === 'downgraded') downgraded += 1;
  }
  let uiRun = mode !== 'staged';
  let includeArch = mode !== 'staged';
  if (mode === 'staged') {
    const staged = stagedNames(root);
    uiRun = staged.some((p) => /^ui\/(?:src\/|tests\/unit\/guards\/)/.test(p));
    includeArch = staged.some((p) => /^ui\/src\//.test(p));
  }
  if (uiRun) {
    const result = runUiGuards(root, includeArch, { downgrade: wipMode });
    if (result === 'failed') ok = false;
    else if (result === 'downgraded') downgraded += 1;
  }
  if (mode === 'merge') {
    const cargoGates = [
      {
        name: 'backend_foundation',
        packageName: 'mypikpak-desktop',
        test: 'backend_foundation',
        testRel: 'crates/desktop/tests/backend_foundation.rs',
      },
      {
        name: 'migrations_append_only',
        packageName: 'mypikpak-storage-sqlite',
        test: 'migrations_append_only',
        testRel: 'crates/storage-sqlite/tests/migrations_append_only.rs',
      },
      {
        name: 'bindings_are_current',
        packageName: 'mypikpak-desktop',
        test: 'ipc_permissions',
        testRel: 'crates/desktop/tests/ipc_permissions.rs',
        filter: 'bindings_are_current',
      },
      {
        name: 'clippy_gate_fixtures',
        packageName: 'mypikpak-desktop',
        test: 'clippy_gate_fixtures',
        testRel: 'crates/desktop/tests/clippy_gate_fixtures.rs',
      },
    ];
    for (const gate of cargoGates) {
      if (!runCargoTest(root, gate)) ok = false;
    }
    if (!runCargoClippy(root)) ok = false;
    if (!runCargoClippyReleaseCfg(root)) ok = false;
    if (!runUiTypecheck(root)) ok = false;
    if (!runGuardSelfTests(root)) ok = false;
  }
  if (!ok) {
    console.error('GATE FAIL: run-all failed');
    process.exitCode = 1;
    return;
  }
  if (downgraded > 0) {
    console.log(
      `GATE WARN: wip( snapshot on lane branch; ${downgraded} check(s) downgraded`
    );
  }
  console.log('GATE OK');
}

main().catch((err) => {
  console.error(`GATE FAIL: ${err.message}`);
  process.exitCode = 1;
});
