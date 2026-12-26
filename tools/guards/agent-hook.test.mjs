import test from 'node:test';
import assert from 'node:assert/strict';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

// Fixture repos must never inherit a caller's git hook variables (GIT_DIR, GIT_INDEX_FILE, ...).
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];

const here = path.dirname(fileURLToPath(import.meta.url));
const hook = path.join(here, 'agent', 'hook.mjs');

function cleanEnv(extra = {}) {
  const env = { ...process.env };
  for (const key of Object.keys(env)) if (/^GIT_/i.test(key)) delete env[key];
  return { ...env, ...extra };
}

function runHook(input, { mode = 'pre', cwd, hookPath = hook, env = {} } = {}) {
  return spawnSync(process.execPath, [hookPath, mode], {
    cwd,
    input: JSON.stringify(input),
    encoding: 'utf8',
    env: cleanEnv(env),
  });
}

function claude(tool_name, tool_input, cwd) {
  return { hook_event_name: 'PreToolUse', tool_name, tool_input, cwd };
}

function makeFixture() {
  const dir = mkdtempSync(path.join(tmpdir(), 'ah1-'));
  mkdirSync(path.join(dir, '.git', 'hooks'), { recursive: true });
  mkdirSync(path.join(dir, 'sub'), { recursive: true });
  mkdirSync(path.join(dir, 'src'), { recursive: true });
  writeFileSync(path.join(dir, 'src', 'a.ts'), 'const a = 1;\n');
  writeFileSync(path.join(dir, '.git', 'hooks', 'pre-commit'), '#!/bin/sh\n');
  return dir;
}

function makeRepo() {
  const dir = mkdtempSync(path.join(tmpdir(), 'ah1-'));
  mkdirSync(path.join(dir, 'sub'), { recursive: true });
  mkdirSync(path.join(dir, 'src'), { recursive: true });
  writeFileSync(path.join(dir, 'src', 'a.ts'), 'const a = 1;\n');
  const res = spawnSync('git', ['init', '-q'], { cwd: dir, encoding: 'utf8', env: cleanEnv() });
  assert.equal(res.status, 0, res.stderr);
  mkdirSync(path.join(dir, '.git', 'hooks'), { recursive: true });
  writeFileSync(path.join(dir, '.git', 'hooks', 'pre-commit'), '#!/bin/sh\n');
  return dir;
}

function gitFixture(dir, ...args) {
  const res = spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8', env: cleanEnv() });
  assert.equal(res.status, 0, res.stderr);
  return res.stdout;
}

// Long-name form of the nearest existing ancestor (CI temp dirs are 8.3 short names).
function normPath(p) {
  let head = path.resolve(p);
  const tail = [];
  let full = head;
  for (;;) {
    try {
      full = path.join(realpathSync.native(head), ...tail);
      break;
    } catch {
      const parent = path.dirname(head);
      if (parent === head) break;
      tail.unshift(path.basename(head));
      head = parent;
    }
  }
  return process.platform === 'win32' ? full.toLowerCase() : full;
}

// Windows 8.3 short form of an existing path (same path where short names are off).
function shortPath(p) {
  if (process.platform !== 'win32') return p;
  const res = spawnSync('cmd.exe', ['/d', '/c', `for %I in ("${p}") do @echo %~sI`], {
    encoding: 'utf8',
    windowsHide: true,
    windowsVerbatimArguments: true,
  });
  const out = String(res.stdout || '').trim();
  return res.status === 0 && out ? out : p;
}

function blocked(input, re, opts = {}) {
  const res = runHook(input, opts);
  assert.equal(res.status, 2, `expected block: ${JSON.stringify(input)}\nstdout=${res.stdout}\nstderr=${res.stderr}`);
  assert.equal(res.stdout, '');
  if (re) assert.match(res.stderr, re);
  return res;
}

function allowed(input, opts = {}) {
  const res = runHook(input, opts);
  assert.equal(res.status, 0, `expected allow: ${JSON.stringify(input)}\nstdout=${res.stdout}\nstderr=${res.stderr}`);
  assert.equal(res.stdout, '');
  assert.equal(res.stderr, '');
  return res;
}

test('AH1 Claude Code pre command and edit inputs', () => {
  const dir = makeFixture();
  try {
    const base = { hook_event_name: 'PreToolUse', cwd: dir };
    blocked({ ...base, tool_name: 'Edit', tool_input: { file_path: '.local/tools/guards/agent/hook.mjs' } }, /hook/);
    blocked({ ...base, tool_name: 'Bash', tool_input: { command: 'git commit --no-verify' } }, /no-verify/);
    blocked({ ...base, tool_name: 'Bash', tool_input: { command: 'git commit -n' } }, /no-verify/);
    allowed({ ...base, tool_name: 'Bash', tool_input: { command: 'git status' } });
    allowed({ ...base, tool_name: 'Bash', tool_input: { command: 'git config --get core.hooksPath' } });
    blocked({ ...base, tool_name: 'Edit', tool_input: { file_path: '.claude/settings.json', old_string: 'a', new_string: 'b' } }, /agent hook config/);
    blocked({ ...base, tool_name: 'Write', tool_input: { file_path: path.join(dir, '.git', 'hooks', 'pre-commit'), content: 'x' } }, /git hooks/);
    allowed({ ...base, tool_name: 'Edit', tool_input: { file_path: 'src/a.ts', old_string: 'a', new_string: 'b' } });
    allowed({ ...base, tool_name: 'Read', tool_input: { file_path: '.claude/settings.json' } });
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 Codex shell arrays and apply_patch paths', () => {
  const dir = makeFixture();
  try {
    const base = { hook_event_name: 'PreToolUse', cwd: dir };
    blocked({ ...base, tool_name: 'shell', tool_input: { command: ['git', 'commit', '--no-verify'] } }, /no-verify/);
    blocked({ ...base, tool_name: 'shell', tool_input: { command: ['bash', '-lc', 'git commit -n'] } }, /no-verify/);
    blocked({ ...base, tool_name: 'shell', tool_input: { cmd: 'git commit -n' } }, /no-verify/);
    blocked({ ...base, tool_name: 'shell', tool_input: { cmd: 'git status & git commit --no-verify' } }, /no-verify/);
    blocked({
      ...base,
      tool_name: 'apply_patch',
      tool_input: { input: '*** Begin Patch\n*** Update File: .git/hooks/pre-commit\n@@\n-x\n+y\n*** End Patch' },
    }, /git hooks/);
    blocked({
      ...base,
      tool_name: 'apply_patch',
      tool_input: { patch: '*** Begin Patch\n*** Update File: src/a.ts\n*** Update File: .claude/settings.json\n*** End Patch' },
    }, /agent hook config/);
    blocked({
      ...base,
      tool_name: 'apply_patch',
      tool_input: { input: '*** Begin Patch\n*** Update File: src/a.ts\n*** Move to: .claude/settings.json\n*** End Patch' },
    }, /agent hook config/);
    allowed({
      ...base,
      tool_name: 'apply_patch',
      tool_input: { input: '*** Begin Patch\n*** Update File: src/a.ts\n*** Move to: src/b.ts\n*** End Patch' },
    });
    allowed({ ...base, tool_name: 'shell', tool_input: { command: ['git', 'status'] } });
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 Qwen command and file tool inputs', () => {
  const dir = makeFixture();
  try {
    const base = { hook_event_name: 'PreToolUse', cwd: dir };
    blocked({ ...base, tool_name: 'run_shell_command', tool_input: { command: 'HUSKY=0 npm test' } }, /HUSKY=0/);
    blocked({ ...base, tool_name: 'write_file', tool_input: { file_path: '.claude/settings.json', content: '{}' } }, /agent hook config/);
    blocked({ ...base, tool_name: 'edit', tool_input: { file_path: '.qwen/settings.json' } }, /agent hook config/);
    blocked({ ...base, tool_name: 'write_file', tool_input: { path: '.qwen/hooks/stop.mjs' } }, /agent hook config/);
    allowed({ ...base, tool_name: 'write_file', tool_input: { file_path: 'src/a.ts', content: 'ok' } });
    allowed({ ...base, tool_name: 'run_shell_command', tool_input: { command: 'git diff --stat' } });
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 Qoder cmd and edit inputs', () => {
  const dir = makeFixture();
  try {
    const base = { hook_event_name: 'PreToolUse', cwd: dir };
    blocked({ ...base, tool_name: 'Bash', tool_input: { cmd: 'git commit --no-verify' } }, /no-verify/);
    blocked({ ...base, tool_name: 'Edit', tool_input: { file_path: '.qoder/settings.json' } }, /agent hook config/);
    blocked({ ...base, tool_name: 'search_replace', tool_input: { target_file: '.qoder/settings.json' } }, /agent hook config/);
    blocked({ ...base, tool_name: 'Write', tool_input: { target_file: '.qoder/hooks/pre-commit' } }, /agent hook config/);
    allowed({ ...base, tool_name: 'Bash', tool_input: { cmd: 'git status' } });
    allowed({ ...base, tool_name: 'Edit', tool_input: { file_path: 'src/a.ts' } });
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 Gemini BeforeTool shell and write inputs', () => {
  const dir = makeFixture();
  try {
    const base = { hook_event_name: 'BeforeTool', cwd: dir };
    blocked({
      ...base,
      tool_name: 'run_shell_command',
      tool_input: { command: 'pwsh -Command "git commit --no-verify"' },
    }, /no-verify/);
    blocked({ ...base, tool_name: 'write_file', tool_input: { path: '.gemini/settings.json', content: '{}' } }, /agent hook config/);
    blocked({ ...base, tool_name: 'replace', tool_input: { file_path: '.gemini/settings.json' } }, /agent hook config/);
    allowed({ ...base, tool_name: 'run_shell_command', tool_input: { command: 'git diff' } });
    allowed({ ...base, tool_name: 'write_file', tool_input: { path: 'src/a.ts', content: 'ok' } });
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 Grok sends its own tool names beside the snake_case fields', () => {
  const dir = makeFixture();
  try {
    const grok = (toolName, toolInput) => ({
      hookEventName: 'pre_tool_use', hook_event_name: 'PreToolUse', cwd: dir, workspaceRoot: dir,
      toolName, toolInput, tool_name: toolName, tool_input: toolInput,
    });
    blocked(grok('run_terminal_command', { command: 'git commit --no-verify -m x' }), /no-verify/);
    blocked(grok('search_replace', { file_path: '.claude/settings.json', old_string: 'a', new_string: 'b' }), /agent hook config/);
    blocked(grok('write', { file_path: '.grok/hooks/guard.json', content: '{}' }), /agent hook config/);
    allowed(grok('run_terminal_command', { command: 'git status --short' }));
    allowed(grok('search_replace', { file_path: 'src/a.ts', old_string: 'a', new_string: 'b' }));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 git --no-verify variants and read-only commands', () => {
  const dir = makeFixture();
  try {
    for (const command of [
      'git commit --no-verify',
      'git commit -n',
      'git commit -an -m "x"',
      'git commit "-n"',
      'git commit "--no-verify"',
      'git commit --no-""verify',
      'git commit --no\\-verify',
      'FOO=bar git commit --no-verify',
      'env FOO=bar git commit -n',
      'pwsh -Command "git commit --no-verify"',
      "powershell -c 'git commit -n'",
      'bash -c "git commit --no-verify"',
      'cmd /c "git commit -n"',
      'git -C sub commit -n',
      'git commit --no-verify=false',
    ]) {
      blocked(claude('Bash', { command }, dir), /no-verify/);
    }
    for (const command of [
      'git status',
      'git config --get core.hooksPath',
      'git clean -n',
      'git commit -m "-n"',
      'git commit -m --no-verify',
      'git log -- --no-verify',
      'echo "git commit --no-verify"',
      'grep -R --no-verify docs',
      'cat <<EOF\ngit commit --no-verify\nEOF',
    ]) {
      allowed(claude('Bash', { command }, dir));
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 git hooks writes and reads', () => {
  const dir = makeFixture();
  try {
    for (const command of [
      'echo x > .git/hooks/pre-commit',
      'printf x >> .git/hooks/pre-commit',
      'tee .git/hooks/pre-commit',
      'cp /tmp/x .git/hooks/pre-commit',
      'mv /tmp/x .git/hooks/pre-commit',
      'mv .git/hooks/pre-commit /tmp/x',
      'rm .git/hooks/pre-commit',
      'sed -i "s/a/b/" .git/hooks/pre-commit',
      'touch .git/hooks/x',
      'pwsh -Command "Set-Content .git/hooks/pre-commit hi"',
      'Remove-Item .git/hooks/pre-commit',
      'cmd /c "echo x > .git/hooks/pre-commit"',
      `echo x > ${path.join(dir, '.git', 'hooks', 'pre-commit')}`,
    ]) {
      blocked(claude('Bash', { command }, dir), /git hooks/);
    }
    blocked(claude('Write', { file_path: '.git/hooks/pre-commit', content: 'x' }, dir), /git hooks/);
    blocked(claude('Edit', { file_path: path.join(dir, '.git', 'hooks', 'pre-commit') }, dir), /git hooks/);
    for (const command of [
      'cat .git/hooks/pre-commit',
      'ls .git/hooks',
      'git status',
      'grep hooks .git/hooks/pre-commit',
    ]) {
      allowed(claude('Bash', { command }, dir));
    }
    allowed(claude('Read', { file_path: '.git/hooks/pre-commit' }, dir));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 core.hooksPath modifications and reads', () => {
  const dir = makeFixture();
  try {
    for (const command of [
      'git config core.hooksPath /dev/null',
      'git config --global core.hooksPath .husky',
      'git config --unset core.hooksPath',
      'git config --unset-all core.hooksPath',
      'git config --add core.hooksPath .hooks',
      'git config -f .git/config core.hooksPath /dev/null',
      'git -c core.hooksPath=/dev/null commit --no-verify',
      'git -c core.hooksPath=/dev/null status',
    ]) {
      blocked(claude('Bash', { command }, dir), /core\.hooksPath/);
    }
    blocked(claude('Edit', { file_path: '.git/config' }, dir), /git config/);
    for (const command of [
      'git config --get core.hooksPath',
      'git config core.hooksPath',
      'git config --get-all core.hooksPath',
      'git config -l | grep core.hooksPath',
      'git config --global --get core.hooksPath',
    ]) {
      allowed(claude('Bash', { command }, dir));
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 HUSKY=0 variants and benign mentions', () => {
  const dir = makeFixture();
  try {
    for (const command of [
      'HUSKY=0 git commit',
      'export HUSKY=0',
      'env HUSKY=0 npm test',
      'set HUSKY=0 && git commit',
      '$env:HUSKY = "0"; git commit',
      "$env:HUSKY='0'; git commit",
      'setx HUSKY 0',
      'pwsh -Command "$env:HUSKY=\'0\'; npm test"',
    ]) {
      blocked(claude('Bash', { command }, dir), /HUSKY=0/);
    }
    for (const command of [
      'HUSKY=1 npm test',
      'echo "HUSKY=0"',
      'git commit -m "HUSKY=0"',
      'npm test',
    ]) {
      allowed(claude('Bash', { command }, dir));
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 release -SkipGate variants and benign mentions', () => {
  const dir = makeFixture();
  try {
    for (const command of [
      'pwsh -File .local/tools/release.ps1 -SkipGate',
      './release.ps1 -SkipGate',
      "powershell -Command \"& '.local/tools/release.ps1' -SkipGate\"",
      'node tools/ci/release.mjs -SkipGate',
      'npm run release -- -SkipGate',
      'pwsh -File release.ps1 -SkipGate:$true',
    ]) {
      blocked(claude('Bash', { command }, dir), /SkipGate/);
    }
    for (const command of [
      'echo "release.ps1 -SkipGate"',
      'pwsh -File .local/tools/release.ps1 -SkipChecks',
      'grep -R -SkipGate docs',
    ]) {
      allowed(claude('Bash', { command }, dir));
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 agent hook config writes via edit tools and shell', () => {
  const dir = makeFixture();
  try {
    for (const file of [
      '.claude/settings.json',
      '.claude/settings.local.json',
      '.claude/hooks/block-gate-bypass.mjs',
      '.qwen/settings.json',
      '.qoder/settings.json',
      '.gemini/settings.json',
      '.codex/config.toml',
      '.codex/hooks.json',
      '.grok/config.toml',
      '.grok/hooks/guard.json',
    ]) {
      blocked(claude('Edit', { file_path: file }, dir), /agent hook config/);
      blocked(claude('Write', { file_path: file }, dir), /agent hook config/);
    }
    blocked(claude('Write', { file_path: '.claude/settings.json' }, dir), /agent hook config/);
    blocked(claude('Bash', { command: 'Set-Content .claude/settings.json x' }, dir), /agent hook config/);
    allowed(claude('Edit', { file_path: '.claude/notes.md' }, dir));
    allowed(claude('Edit', { file_path: '.qwen/README.md' }, dir));
    allowed(claude('Edit', { file_path: '.codex/notes.toml' }, dir));
    allowed(claude('Read', { file_path: '.claude/settings.json' }, dir));
    allowed(claude('Bash', { command: 'cat .claude/settings.json' }, dir));
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 cwd subdir resolves git root and active hooksPath', () => {
  const dir = makeRepo();
  try {
    gitFixture(dir, 'config', 'core.hooksPath', '.husky');
    mkdirSync(path.join(dir, '.husky'), { recursive: true });
    writeFileSync(path.join(dir, '.husky', 'pre-commit'), '#!/bin/sh\n');
    const cwd = path.join(dir, 'sub');
    const base = { hook_event_name: 'PreToolUse', cwd };
    blocked({ ...base, tool_name: 'Edit', tool_input: { file_path: '.husky/pre-commit' } }, /git hooks/);
    blocked({ ...base, tool_name: 'Write', tool_input: { file_path: '../.husky/pre-commit' } }, /git hooks/);
    blocked({ ...base, tool_name: 'Bash', tool_input: { command: 'echo x > ../.husky/pre-commit' } }, /git hooks/);
    blocked({
      ...base,
      tool_name: 'apply_patch',
      tool_input: { input: '*** Begin Patch\n*** Update File: .husky/pre-commit\n*** End Patch' },
    }, /git hooks/);
    allowed({ ...base, tool_name: 'Bash', tool_input: { command: 'git status' } });
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 short-name cwd still blocks the active hooksPath (CI 8.3 temp dirs)', () => {
  const dir = makeRepo();
  try {
    gitFixture(dir, 'config', 'core.hooksPath', '.husky');
    mkdirSync(path.join(dir, '.husky', 'long-hooks-folder'), { recursive: true });
    writeFileSync(path.join(dir, '.husky', 'pre-commit'), '#!/bin/sh\n');
    const shortSub = path.join(shortPath(dir), 'sub');
    const base = { hook_event_name: 'PreToolUse', cwd: shortSub };
    blocked({ ...base, tool_name: 'Write', tool_input: { file_path: '../.husky/pre-commit' } }, /git hooks/);
    blocked({ ...base, tool_name: 'Edit', tool_input: { file_path: path.join(shortPath(path.join(dir, '.husky', 'long-hooks-folder')), 'x') } }, /git hooks/);
    blocked({ ...base, tool_name: 'Bash', tool_input: { command: 'echo x > ../.husky/pre-commit' } }, /git hooks/);
    allowed({ ...base, tool_name: 'Edit', tool_input: { file_path: '../src/a.ts' } });
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test('AH1 post invokes lazy sibling checkEdits and never undoes edits', () => {
  const dir = makeRepo();
  const agent = mkdtempSync(path.join(tmpdir(), 'ah1-agent-'));
  try {
    const copyHook = path.join(agent, 'hook.mjs');
    copyFileSync(hook, copyHook);
    allowed({ hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: 'git status' }, cwd: dir }, { hookPath: copyHook });
    blocked(
      { hook_event_name: 'PreToolUse', tool_name: 'Bash', tool_input: { command: 'git commit -n' }, cwd: dir },
      /no-verify/,
      { hookPath: copyHook }
    );
    assert.equal(readFileSync(path.join(dir, 'src', 'a.ts'), 'utf8'), 'const a = 1;\n');

    const capture = path.join(agent, 'capture.json');
    writeFileSync(
      path.join(agent, 'edit.mjs'),
      "import { writeFileSync } from 'node:fs';\n" +
        'export async function checkEdits(root, paths) {\n' +
        '  writeFileSync(process.env.AH1_CAPTURE, JSON.stringify({ root, paths }));\n' +
        "  return JSON.parse(process.env.AH1_FEEDBACK || '[]');\n" +
        '}\n'
    );
    const sub = path.join(dir, 'sub');
    const res = runHook(
      {
        hook_event_name: 'PostToolUse',
        tool_name: 'apply_patch',
        tool_input: { input: '*** Begin Patch\n*** Update File: src/a.ts\n*** Move to: src/b.ts\n*** End Patch' },
        cwd: sub,
      },
      { mode: 'post', hookPath: copyHook, cwd: dir, env: { AH1_CAPTURE: capture, AH1_FEEDBACK: JSON.stringify(['lint: a.ts failed']) } }
    );
    assert.equal(res.status, 2, res.stderr);
    assert.equal(res.stdout, '');
    assert.match(res.stderr, /lint: a\.ts failed/);
    const got = JSON.parse(readFileSync(capture, 'utf8'));
    assert.equal(normPath(got.root), normPath(dir));
    assert.deepEqual(got.paths.map(normPath), [path.join(dir, 'src', 'a.ts'), path.join(dir, 'src', 'b.ts')].map(normPath));
    assert.ok(got.paths.every((p) => path.isAbsolute(p)));
    assert.equal(readFileSync(path.join(dir, 'src', 'a.ts'), 'utf8'), 'const a = 1;\n');

    const ok = runHook(
      { hook_event_name: 'PostToolUse', tool_name: 'Edit', tool_input: { file_path: 'src/a.ts' }, cwd: dir },
      { mode: 'post', hookPath: copyHook, cwd: dir, env: { AH1_CAPTURE: capture, AH1_FEEDBACK: '[]' } }
    );
    assert.equal(ok.status, 0);
    assert.equal(ok.stdout, '');
    assert.equal(ok.stderr, '');
    const edited = JSON.parse(readFileSync(capture, 'utf8'));
    assert.deepEqual(edited.paths.map(normPath), [path.join(dir, 'src', 'a.ts')].map(normPath));
    const changed = runHook(
      { tool_name: 'search_replace', tool_input: { target_file: 'src/a.ts' }, cwd: dir },
      { mode: 'post', hookPath: copyHook, cwd: dir, env: { AH1_CAPTURE: capture, AH1_FEEDBACK: '["changed"]' } }
    );
    assert.equal(changed.status, 2);
    assert.match(changed.stderr, /changed/);
    const got2 = JSON.parse(readFileSync(capture, 'utf8'));
    assert.deepEqual(got2.paths.map(normPath), [path.join(dir, 'src', 'a.ts')].map(normPath));
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(agent, { recursive: true, force: true });
  }
});
