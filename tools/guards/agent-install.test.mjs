import test from 'node:test';
import assert from 'node:assert/strict';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

// Fixture repos must never inherit a caller's git hook variables (GIT_DIR, GIT_INDEX_FILE, ...):
// run from a hook they would write to the real repository (2026-12-17 incident).
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];
delete process.env.CI;
delete process.env.GITHUB_ACTIONS;

const here = path.dirname(fileURLToPath(import.meta.url));
const installer = path.join(here, 'agent', 'install.mjs');

const EXPECTED = [
  {
    file: '.claude/settings.json',
    preEvent: 'PreToolUse',
    postEvent: 'PostToolUse',
    pre: ['Bash', 'PowerShell', 'Edit', 'Write', 'MultiEdit'],
    edit: ['Edit', 'Write', 'MultiEdit'],
  },
  {
    file: '.qwen/settings.json',
    preEvent: 'PreToolUse',
    postEvent: 'PostToolUse',
    pre: ['Bash', 'PowerShell', 'Edit', 'Write', 'MultiEdit', 'run_shell_command', 'write_file', 'edit', 'replace'],
    edit: ['Edit', 'Write', 'MultiEdit', 'write_file', 'edit', 'replace'],
  },
  {
    file: '.qoder/settings.json',
    preEvent: 'PreToolUse',
    postEvent: 'PostToolUse',
    pre: ['Bash', 'Edit', 'Write', 'run_in_terminal', 'create_file', 'edit_file', 'search_replace', 'delete_file'],
    edit: ['Edit', 'Write', 'create_file', 'edit_file', 'search_replace', 'delete_file'],
  },
  {
    file: '.codex/hooks.json',
    preEvent: 'PreToolUse',
    postEvent: 'PostToolUse',
    pre: ['Bash', 'apply_patch'],
    edit: ['apply_patch'],
  },
  {
    file: '.gemini/settings.json',
    preEvent: 'BeforeTool',
    postEvent: 'AfterTool',
    pre: ['run_shell_command', 'write_file', 'replace'],
    edit: ['write_file', 'replace'],
  },
];

const CONFIG_DIRS = ['.claude', '.qwen', '.qoder', '.codex', '.gemini'];

function cleanEnv() {
  const env = { ...process.env };
  for (const key of Object.keys(env)) if (/^GIT_/i.test(key)) delete env[key];
  delete env.CI;
  delete env.GITHUB_ACTIONS;
  return env;
}

function fullPath(root, rel) {
  return path.join(root, ...rel.split('/'));
}

function writeFixtureFile(root, rel, content) {
  const full = fullPath(root, rel);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content, 'utf8');
  return full;
}

function makeFixture(files = {}, { entry = true } = {}) {
  const root = mkdtempSync(path.join(tmpdir(), 'agent-install-'));
  mkdirSync(path.join(root, '.git'), { recursive: true });
  for (const [rel, content] of Object.entries(files)) writeFixtureFile(root, rel, content);
  const entryPath = path.join(root, 'tools', 'guards', 'agent', 'hook.mjs');
  if (entry) writeFixtureFile(root, 'tools/guards/agent/hook.mjs', '// stub hook\n');
  return {
    root,
    entry: entryPath,
    cleanup() {
      rmSync(root, { recursive: true, force: true });
    },
  };
}

function runCli(root, args, { cwd = root } = {}) {
  return spawnSync(process.execPath, [installer, ...args], {
    cwd,
    encoding: 'utf8',
    env: cleanEnv(),
  });
}

function install(fixture) {
  return runCli(fixture.root, ['--root', fixture.root, '--entry', fixture.entry, '--install']);
}

function check(fixture) {
  return runCli(fixture.root, ['--root', fixture.root, '--entry', fixture.entry, '--check']);
}

function readJson(root, rel) {
  return JSON.parse(readFileSync(fullPath(root, rel), 'utf8'));
}

function listConfigFiles(root) {
  const files = [];
  const walk = (dir) => {
    if (!existsSync(dir)) return;
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else files.push(path.relative(root, full).replace(/\\/g, '/'));
    }
  };
  for (const dir of CONFIG_DIRS) walk(path.join(root, dir));
  return files.sort();
}

test('dispatch_matrix_installs_expected_registrations', () => {
  const fixture = makeFixture();
  try {
    const res = install(fixture);
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const entrySlash = fixture.entry.replace(/\\/g, '/');
    for (const expected of EXPECTED) {
      const config = readJson(fixture.root, expected.file);
      assert.deepEqual(
        Object.keys(config.hooks).sort(),
        [expected.preEvent, expected.postEvent].sort(),
        `${expected.file} events`
      );
      const preGroups = config.hooks[expected.preEvent];
      const postGroups = config.hooks[expected.postEvent];
      assert.equal(preGroups.length, 1, `${expected.file} pre groups`);
      assert.equal(postGroups.length, 1, `${expected.file} post groups`);

      const preGroup = preGroups[0];
      const postGroup = postGroups[0];
      assert.equal(preGroup.matcher, expected.pre.join('|'));
      assert.equal(postGroup.matcher, expected.edit.join('|'));

      const preRe = new RegExp(`^(?:${preGroup.matcher})$`);
      const postRe = new RegExp(`^(?:${postGroup.matcher})$`);
      for (const tool of expected.pre) assert.ok(preRe.test(tool), `${expected.file} pre matches ${tool}`);
      for (const tool of expected.edit) assert.ok(postRe.test(tool), `${expected.file} post matches ${tool}`);
      const commandOnly = expected.pre.filter((tool) => !expected.edit.includes(tool));
      assert.ok(commandOnly.length > 0, `${expected.file} has command-only tools`);
      for (const tool of commandOnly) {
        assert.ok(!postRe.test(tool), `${expected.file} post must not match ${tool}`);
      }
      assert.ok(!preRe.test('Read'), `${expected.file} pre must not match unrelated tool`);
      assert.ok(!postRe.test('Read'), `${expected.file} post must not match unrelated tool`);
      assert.deepEqual(preGroup.hooks, [
        { type: 'command', command: `node "${entrySlash}" pre` },
      ]);
      assert.deepEqual(postGroup.hooks, [
        { type: 'command', command: `node "${entrySlash}" post` },
      ]);
    }
    const ok = check(fixture);
    assert.equal(ok.status, 0, ok.stdout + ok.stderr);
  } finally {
    fixture.cleanup();
  }
});

test('install_is_idempotent_and_preserves_unrelated_config', () => {
  const claude = {
    permissions: { allow: ['Bash(git status)'] },
    env: { KEEP: '1' },
    hooks: {
      PreToolUse: [
        {
          matcher: 'Bash',
          hooks: [{ type: 'command', command: 'node "C:/hooks/block-gate-bypass.mjs"' }],
        },
      ],
      Notification: [
        { matcher: 'x', hooks: [{ type: 'command', command: 'echo hi' }] },
      ],
    },
  };
  const gemini = {
    theme: 'Default',
    hooksConfig: { enabled: true },
    hooks: {
      BeforeTool: [
        { matcher: 'custom', hooks: [{ type: 'command', command: 'node keep.mjs' }] },
      ],
    },
  };
  const codex = {
    hooks: {
      PreToolUse: [
        { matcher: 'Bash', hooks: [{ type: 'command', command: 'node "C:/hooks/other.mjs"' }] },
      ],
    },
  };
  const originalClaude = `${JSON.stringify(claude, null, 2)}\n`;
  const fixture = makeFixture({
    '.claude/settings.json': originalClaude,
    '.gemini/settings.json': `${JSON.stringify(gemini, null, 2)}\n`,
    '.codex/hooks.json': `${JSON.stringify(codex, null, 2)}\n`,
  });
  try {
    const first = install(fixture);
    assert.equal(first.status, 0, first.stdout + first.stderr);
    const firstContents = Object.fromEntries(
      EXPECTED.map((expected) => [expected.file, readFileSync(fullPath(fixture.root, expected.file), 'utf8')])
    );

    const savedClaude = readJson(fixture.root, '.claude/settings.json');
    assert.deepEqual(savedClaude.permissions, claude.permissions);
    assert.deepEqual(savedClaude.env, claude.env);
    assert.deepEqual(savedClaude.hooks.PreToolUse[0], claude.hooks.PreToolUse[0]);
    assert.deepEqual(savedClaude.hooks.Notification, claude.hooks.Notification);
    assert.equal(
      readFileSync(fullPath(fixture.root, '.claude/settings.json.bak'), 'utf8'),
      originalClaude
    );

    const savedGemini = readJson(fixture.root, '.gemini/settings.json');
    assert.equal(savedGemini.theme, 'Default');
    assert.deepEqual(savedGemini.hooksConfig, { enabled: true });
    assert.deepEqual(savedGemini.hooks.BeforeTool[0], gemini.hooks.BeforeTool[0]);

    const savedCodex = readJson(fixture.root, '.codex/hooks.json');
    assert.deepEqual(savedCodex.hooks.PreToolUse[0], codex.hooks.PreToolUse[0]);

    // Backup files are ignored even when they contain malformed JSON.
    writeFileSync(fullPath(fixture.root, '.claude/settings.json.bak'), '{broken', 'utf8');

    const second = install(fixture);
    assert.equal(second.status, 0, second.stdout + second.stderr);
    for (const expected of EXPECTED) {
      assert.equal(
        readFileSync(fullPath(fixture.root, expected.file), 'utf8'),
        firstContents[expected.file],
        `${expected.file} changed on rerun`
      );
      const config = readJson(fixture.root, expected.file);
      for (const event of [expected.preEvent, expected.postEvent]) {
        const managed = config.hooks[event]
          .flatMap((group) => group.hooks)
          .filter(
            (hook) =>
              typeof hook.command === 'string' &&
              hook.command.toLowerCase().includes(fixture.entry.replace(/\\/g, '/').toLowerCase())
          );
        assert.equal(managed.length, 1, `${expected.file} ${event} managed count`);
      }
    }
    const ok = check(fixture);
    assert.equal(ok.status, 0, ok.stdout + ok.stderr);
  } finally {
    fixture.cleanup();
  }
});

test('malformed_config_fails_before_writes', () => {
  const validClaude = '{"permissions":{"allow":["Read"]}}\n';
  const fixture = makeFixture({
    '.claude/settings.json': validClaude,
    '.qwen/settings.json': '{ this is broken',
  });
  try {
    const before = listConfigFiles(fixture.root);
    const res = install(fixture);
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stderr + res.stdout, /malformed|JSON/i);
    assert.deepEqual(listConfigFiles(fixture.root), before);
    assert.equal(
      readFileSync(fullPath(fixture.root, '.claude/settings.json'), 'utf8'),
      validClaude
    );
  } finally {
    fixture.cleanup();
  }
});

test('malformed_shapes_fail_before_writes', () => {
  const cases = [
    ['.claude/settings.json', '[]\n'],
    ['.qwen/settings.json', '{"hooks":[]}\n'],
    ['.qoder/settings.json', '{"hooks":{"PreToolUse":{}}}\n'],
    ['.codex/hooks.json', '{"hooks":{"PreToolUse":[{"matcher":1,"hooks":[]}]}}\n'],
    ['.gemini/settings.json', '{"hooks":{"BeforeTool":[{"hooks":[null]}]}}\n'],
  ];
  for (const [rel, content] of cases) {
    const fixture = makeFixture({ [rel]: content });
    try {
      const before = listConfigFiles(fixture.root);
      const res = install(fixture);
      assert.notEqual(res.status, 0, `${rel}: ${res.stdout}${res.stderr}`);
      assert.match(res.stderr + res.stdout, /malformed/i);
      assert.deepEqual(listConfigFiles(fixture.root), before, `${rel} unchanged`);
      assert.equal(readFileSync(fullPath(fixture.root, rel), 'utf8'), content);
    } finally {
      fixture.cleanup();
    }
  }
});

test('missing_entry_fails_without_writes', () => {
  const fixture = makeFixture({}, { entry: false });
  try {
    const before = listConfigFiles(fixture.root);
    const res = install(fixture);
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stderr + res.stdout, /entry/i);
    assert.deepEqual(listConfigFiles(fixture.root), before);
    const chk = check(fixture);
    assert.notEqual(chk.status, 0, chk.stdout + chk.stderr);
    assert.match(chk.stderr + chk.stdout, /entry/i);
  } finally {
    fixture.cleanup();
  }
});

test('check_detects_disabled_invalid_and_duplicate_entries', () => {
  const fixture = makeFixture();
  try {
    assert.equal(install(fixture).status, 0);
    const mutate = (rel, fn) => {
      const data = JSON.parse(readFileSync(fullPath(fixture.root, rel), 'utf8'));
      fn(data);
      writeFileSync(fullPath(fixture.root, rel), `${JSON.stringify(data, null, 2)}\n`, 'utf8');
    };

    mutate('.claude/settings.json', (data) => {
      data.disableAllHooks = true;
    });
    let res = check(fixture);
    assert.notEqual(res.status, 0);
    assert.match(res.stderr + res.stdout, /disabled/i);
    mutate('.claude/settings.json', (data) => {
      delete data.disableAllHooks;
    });
    assert.equal(check(fixture).status, 0);

    mutate('.claude/settings.json', (data) => {
      data.hooks.PreToolUse.at(-1).hooks[0].enabled = false;
    });
    res = check(fixture);
    assert.notEqual(res.status, 0);
    assert.match(res.stderr + res.stdout, /disabled/i);
    mutate('.claude/settings.json', (data) => {
      delete data.hooks.PreToolUse.at(-1).hooks[0].enabled;
    });
    assert.equal(check(fixture).status, 0);

    mutate('.qwen/settings.json', (data) => {
      const group = data.hooks.PreToolUse[0];
      group.matcher = 'Bash';
      group.hooks[0].type = 'prompt';
    });
    res = check(fixture);
    assert.notEqual(res.status, 0);
    assert.match(res.stderr + res.stdout, /invalid|matcher|type/i);
    assert.equal(install(fixture).status, 0);
    assert.equal(check(fixture).status, 0);

    mutate('.gemini/settings.json', (data) => {
      data.hooksConfig = { enabled: false };
    });
    res = check(fixture);
    assert.notEqual(res.status, 0);
    assert.match(res.stderr + res.stdout, /disabled/i);
    mutate('.gemini/settings.json', (data) => {
      delete data.hooksConfig;
    });
    assert.equal(check(fixture).status, 0);

    mutate('.qoder/settings.json', (data) => {
      data.hooks.PreToolUse.push(JSON.parse(JSON.stringify(data.hooks.PreToolUse[0])));
    });
    res = check(fixture);
    assert.notEqual(res.status, 0);
    assert.match(res.stderr + res.stdout, /duplicate/i);
    assert.equal(install(fixture).status, 0);
    assert.equal(check(fixture).status, 0);

    mutate('.codex/hooks.json', (data) => {
      data.hooks.PostToolUse = [];
    });
    res = check(fixture);
    assert.notEqual(res.status, 0);
    assert.match(res.stderr + res.stdout, /missing/i);
  } finally {
    fixture.cleanup();
  }
});

test('requires_git_worktree_and_refuses_symlink_configs', (t) => {
  const plain = mkdtempSync(path.join(tmpdir(), 'agent-install-plain-'));
  try {
    const entry = path.join(plain, 'hook.mjs');
    writeFileSync(entry, '// stub\n', 'utf8');
    const res = runCli(plain, ['--root', plain, '--entry', entry, '--install']);
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stderr + res.stdout, /worktree|\.git/i);
  } finally {
    rmSync(plain, { recursive: true, force: true });
  }

  const fixture = makeFixture();
  try {
    mkdirSync(path.join(fixture.root, '.claude'), { recursive: true });
    const target = path.join(fixture.root, 'target.json');
    writeFileSync(target, '{"keep":true}\n', 'utf8');
    try {
      symlinkSync(target, path.join(fixture.root, '.claude', 'settings.json'), 'file');
    } catch (error) {
      if (process.platform === 'win32' && ['EPERM', 'EACCES'].includes(error.code)) {
        const folder = path.join(fixture.root, 'other-config');
        mkdirSync(folder);
        symlinkSync(folder, path.join(fixture.root, '.codex'), 'junction');
        const blocked = install(fixture);
        assert.notEqual(blocked.status, 0);
        assert.match(blocked.stderr, /symlink/i);
        assert.equal(existsSync(path.join(folder, 'hooks.json')), false);
        return;
      }
      if (['EPERM', 'EACCES', 'ENOSYS', 'EINVAL', 'UNKNOWN'].includes(error.code)) {
        t.skip(`symlink unavailable: ${error.code}`);
        return;
      }
      throw error;
    }
    const res = install(fixture);
    assert.notEqual(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stderr + res.stdout, /symlink/i);
    assert.equal(readFileSync(target, 'utf8'), '{"keep":true}\n');
  } finally {
    fixture.cleanup();
  }
});

test('cli_validation_and_default_root', () => {
  const fixture = makeFixture();
  try {
    let res = runCli(fixture.root, ['--root', fixture.root, '--entry', fixture.entry]);
    assert.notEqual(res.status, 0);
    res = runCli(fixture.root, [
      '--root',
      fixture.root,
      '--entry',
      fixture.entry,
      '--install',
      '--check',
    ]);
    assert.notEqual(res.status, 0);
    res = runCli(fixture.root, [
      '--root',
      fixture.root,
      '--entry',
      'tools/guards/agent/hook.mjs',
      '--install',
    ]);
    assert.notEqual(res.status, 0);
    assert.match(res.stderr + res.stdout, /absolute/i);

    res = runCli(fixture.root, ['--entry', fixture.entry, '--install'], { cwd: fixture.root });
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.equal(existsSync(fullPath(fixture.root, '.claude/settings.json')), true);
  } finally {
    fixture.cleanup();
  }
});

test('bootstrap replaces the local snapshot once and keeps the original backup', () => {
  const fixture = makeFixture({ '.claude/settings.json': '{}' });
  try {
    const snap = writeFixtureFile(fixture.root, '.local/tools/guards/agent/hook.mjs', '// snapshot');
    assert.equal(runCli(fixture.root, ['--entry', snap, '--install']).status, 0);
    assert.equal(install(fixture).status, 0);
    assert.equal(check(fixture).status, 0);
    assert.equal(readJson(fixture.root, '.claude/settings.json').hooks.PreToolUse.length, 1);
    assert.equal(readFileSync(fullPath(fixture.root, '.claude/settings.json.bak'), 'utf8'), '{}');
  } finally { fixture.cleanup(); }
});