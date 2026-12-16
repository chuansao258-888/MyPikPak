#!/usr/bin/env node
import { existsSync } from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const HEAVY_PS1 = 'C:/Users/guany/Desktop/MyPikPak/.local/tools/heavy.ps1';
const USAGE =
  'node tools/guards/run-all.mjs [--staged | --check | --merge] [--commit-msg <file>]';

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
  const flags = { staged: false, check: false, merge: false, commitMsg: null };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--staged') flags.staged = true;
    else if (arg === '--check') flags.check = true;
    else if (arg === '--merge') flags.merge = true;
    else if (arg === '--commit-msg') {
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
  return flags;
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

function runSubGate(root, name, script, args) {
  const full = path.join(root, script);
  if (!existsSync(full)) {
    console.error(
      `GATE FAIL: sub-gate ${name} missing (${script}); fix: restore ${script} (the gate is incomplete without it)`
    );
    return false;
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
    const why = res.error ? `crashed: ${res.error.message}` : `failed (exit ${res.status})`;
    console.error(`GATE FAIL: sub-gate ${name} ${why}; fix: run node ${script} from the repository root`);
    return false;
  }
  return true;
}

function runUiGuards(root, includeArch) {
  const targets = ['tests/unit/guards'];
  if (includeArch) targets.push('tests/unit/architecture-boundaries.test.ts');
  const vitestEntry = path.join(root, 'ui', 'node_modules', 'vitest', 'vitest.mjs');
  if (!existsSync(vitestEntry)) {
    console.error(
      'GATE FAIL: UI guard runner missing (ui/node_modules/vitest/vitest.mjs); fix: run npm --prefix ui ci'
    );
    return false;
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
    const why = res.error ? `crashed: ${res.error.message}` : `failed (exit ${res.status})`;
    console.error(
      `GATE FAIL: UI guards ${why}; fix: run node ui/node_modules/vitest/vitest.mjs run --root ui tests/unit/guards from the repository root`
    );
    return false;
  }
  return true;
}

function runCargoTest(root, { name, packageName, test, testRel }) {
  const testFile = path.join(root, testRel);
  if (!existsSync(testFile)) {
    console.error(
      `GATE FAIL: ${name} test missing at ${testRel}; fix: restore ${testRel} (the merge gate is incomplete without it)`
    );
    return false;
  }
  if (!existsSync(HEAVY_PS1)) {
    console.error(
      `GATE FAIL: ${name} test exists but heavy.ps1 is missing at ${HEAVY_PS1}; fix: restore the heavy lock helper`
    );
    return false;
  }
  // heavy.ps1 is a PowerShell script: bare `-p` would be parsed as one of its
  // own parameters, so the cargo line goes through `cmd /c "..."` (PK-008).
  const cargoLine = `cargo test -p ${packageName} --test ${test}`;
  const powershellArgs = ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', HEAVY_PS1, 'cmd', '/c', cargoLine];
  let res = spawnSync('pwsh', powershellArgs, {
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
  if (res.stdout) process.stdout.write(res.stdout);
  if (res.stderr) process.stderr.write(res.stderr);
  if (res.error || res.status !== 0) {
    const why = res.error ? `crashed: ${res.error.message}` : `failed (exit ${res.status})`;
    console.error(`GATE FAIL: ${name} test ${why}`);
    return false;
  }
  return true;
}

function main() {
  const flags = parseArgs(process.argv.slice(2));
  const root = findRepoRoot(process.cwd());
  const mode = flags.staged ? 'staged' : flags.merge ? 'merge' : 'check';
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
    checks.push(['foundation-gate', 'tools/guards/foundation-gate.mjs', ['--check']]);
    checks.push(['eslint-gate', 'tools/guards/eslint-gate.mjs', ['--check']]);
    checks.push(['cpd-diff', 'tools/guards/cpd-diff.mjs', ['--check']]);
    checks.push(['reuse-dup', 'tools/guards/reuse.mjs', ['dup-check']]);
    checks.push(['reuse-catalog', 'tools/guards/reuse-catalog.mjs', ['--check']]);
  }
  let ok = true;
  for (const [name, script, args] of checks) {
    if (!runSubGate(root, name, script, args)) ok = false;
  }
  let uiRun = mode !== 'staged';
  let includeArch = mode !== 'staged';
  if (mode === 'staged') {
    const staged = stagedNames(root);
    uiRun = staged.some((p) => /^ui\/(?:src\/|tests\/unit\/guards\/)/.test(p));
    includeArch = staged.some((p) => /^ui\/src\//.test(p));
  }
  if (uiRun && !runUiGuards(root, includeArch)) ok = false;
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
    ];
    for (const gate of cargoGates) {
      if (!runCargoTest(root, gate)) ok = false;
    }
  }
  if (!ok) {
    console.error('GATE FAIL: run-all failed');
    process.exitCode = 1;
    return;
  }
  console.log('GATE OK');
}

try {
  main();
} catch (err) {
  console.error(`GATE FAIL: ${err.message}`);
  process.exitCode = 1;
}
