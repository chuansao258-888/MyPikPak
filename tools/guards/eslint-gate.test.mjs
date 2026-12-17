import test from 'node:test';
import assert from 'node:assert/strict';
import {
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { validateEslintRestrictedMessages } from './foundation-gate.mjs';

// Fixture repos must never inherit a caller's git hook variables (GIT_DIR, GIT_INDEX_FILE, ...):
// run from a hook they would write to the real repository (2026-12-17 incident).
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];

const here = path.dirname(fileURLToPath(import.meta.url));
const gate = path.join(here, 'eslint-gate.mjs');
const repoRoot = path.resolve(here, '..', '..');
const realConfig = path.join(repoRoot, 'ui', 'eslint.config.js');
const realNodeModules = path.join(repoRoot, 'ui', 'node_modules');
const BASELINE_REL = 'tools/guards/eslint-baseline.json';

function writeFixtureFile(dir, rel, content) {
  const full = path.join(dir, rel);
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content);
}

function makeFixture(featureFiles, baseline) {
  const dir = mkdtempSync(path.join(tmpdir(), 'eslint-gate-'));
  writeFixtureFile(
    dir,
    'ui/eslint.config.js',
    readFileSync(realConfig, 'utf8')
  );
  symlinkSync(
    realNodeModules,
    path.join(dir, 'ui', 'node_modules'),
    process.platform === 'win32' ? 'junction' : 'dir'
  );
  for (const [rel, content] of Object.entries(featureFiles)) {
    writeFixtureFile(dir, `ui/src/features/${rel}`, content);
  }
  if (baseline !== null) {
    writeFixtureFile(dir, BASELINE_REL, `${JSON.stringify(baseline, null, 2)}\n`);
  }
  return dir;
}

function runGate(dir, ...args) {
  return spawnSync(process.execPath, [gate, ...args], {
    cwd: dir,
    encoding: 'utf8',
  });
}

function runGit(dir, ...args) {
  return spawnSync('git', ['-C', dir, ...args], { encoding: 'utf8' });
}

test('eslint_gate_fails_on_new_raw_button', () => {
  const dir = makeFixture(
    {
      'demo/NewButton.tsx':
        'export function NewButton() {\n  return <button type="button">go</button>;\n}\n',
    },
    {}
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/NewButton\.tsx: baseline 0 → now 1/
    );
    assert.match(res.stdout, /fix:/);
    assert.match(res.stdout, /Button from ui\/src\/components\/index\.ts/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('eslint_gate_passes_baseline', () => {
  const dir = makeFixture(
    {
      'demo/BaselineButton.tsx':
        'export function BaselineButton() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const res = runGate(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('eslint_gate_flags_literal_style_and_ipc_import', () => {
  const dir = makeFixture(
    {
      'demo/Styled.tsx':
        'import { client } from "../../ipc/client";\nexport function Styled() {\n  void client;\n  return <div style={{ zIndex: 5, transition: "opacity 200ms" }}>x</div>;\n}\n',
    },
    {}
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE FAIL no-restricted-imports ui\/src\/features\/demo\/Styled\.tsx: baseline 0 → now 1/);
    assert.match(res.stdout, /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/Styled\.tsx: baseline 0 → now 2/);
    assert.match(res.stdout, /Literal zIndex/);
    assert.match(res.stdout, /transition\/animation duration/);
    assert.match(res.stdout, /ui\/src\/components\/index\.ts/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('same_file_site_substitution_fails', () => {
  const dir = makeFixture(
    {
      'demo/SiteButton.tsx':
        'export function SiteButton() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    writeFixtureFile(
      dir,
      'ui/src/features/demo/SiteButton.tsx',
      'export function SiteButton() {\n  return <img src="/x.png" alt="" />;\n}\n'
    );
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/SiteButton\.tsx: baseline 1 → now 1/
    );
    assert.match(res.stdout, /Raw <img>/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

function rewriteConfigMessage(dir, from, to) {
  const configPath = path.join(dir, 'ui', 'eslint.config.js');
  const source = readFileSync(configPath, 'utf8');
  assert.ok(source.includes(from), `fixture config lacks: ${from}`);
  writeFileSync(configPath, source.replace(from, to));
}

test('eslint_baseline_reword_is_not_growth', () => {
  const dir = makeFixture(
    {
      'demo/Reword.tsx':
        'export function Reword() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify(
        {
          'no-restricted-syntax': {
            'ui/src/features/demo/Reword.tsx': ['G7'],
          },
        },
        null,
        2
      )}\n`
    );
    rewriteConfigMessage(
      dir,
      'Raw <button> is restricted in ui/src/features/** (G7). fix: use Button from ui/src/components/index.ts',
      'Raw <button> is restricted in ui/src/features/** (G7). fix: reworded guidance still points at ui/src/components/index.ts'
    );
    const res = runGate(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('eslint_baseline_tag_count_growth_fails', () => {
  const dir = makeFixture(
    {
      'demo/TwoButtons.tsx':
        'export function TwoButtons() {\n  return <><button type="button">a</button><button type="button">b</button></>;\n}\n',
    },
    {
      'no-restricted-syntax': {
        'ui/src/features/demo/TwoButtons.tsx': ['G7'],
      },
    }
  );
  try {
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/TwoButtons\.tsx: baseline 1 → now 2/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('eslint_message_without_tag_fails', () => {
  const dir = makeFixture(
    {
      'demo/Untagged.tsx':
        'export function Untagged() {\n  return <button type="button">go</button>;\n}\n',
    },
    {
      'no-restricted-syntax': {
        'ui/src/features/demo/Untagged.tsx': ['G7'],
      },
    }
  );
  try {
    rewriteConfigMessage(
      dir,
      'Raw <button> is restricted in ui/src/features/** (G7).',
      'Raw <button> is restricted in ui/src/features/**.'
    );
    const res = runGate(dir, '--check');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(res.stdout + res.stderr, /ui\/eslint\.config\.js/);
    assert.match(res.stdout + res.stderr, /exactly one rule tag/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('eslint_config_messages_have_exactly_one_tag', async () => {
  const configModule = await import(`${pathToFileURL(realConfig).href}?t=${Date.now()}`);
  const config = configModule.default ?? configModule;
  assert.deepEqual(validateEslintRestrictedMessages(config), []);
});

test('eslint_line_shift_preserves_sites', () => {
  const dir = makeFixture(
    {
      'demo/ShiftedButton.tsx':
        'export function ShiftedButton() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    writeFixtureFile(
      dir,
      'ui/src/features/demo/ShiftedButton.tsx',
      '// header 1\n// header 2\n// header 3\nexport function ShiftedButton() {\n  return <button type="button">go</button>;\n}\n'
    );
    const res = runGate(dir, '--check');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    assert.match(res.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('staged_mode_uses_index_baseline', () => {
  const dir = makeFixture(
    {
      'demo/StagedButton.tsx':
        'export function StagedButton() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const raisedBaseline = readFileSync(path.join(dir, BASELINE_REL), 'utf8');
    writeFixtureFile(dir, BASELINE_REL, '{}\n');
    assert.equal(runGit(dir, '-c', 'core.autocrlf=false', 'init', '-q').status, 0);
    assert.equal(
      runGit(
        dir,
        'add',
        'ui/src/features/demo/StagedButton.tsx',
        BASELINE_REL
      ).status,
      0
    );
    writeFixtureFile(dir, BASELINE_REL, raisedBaseline);
    const res = runGate(dir, '--check', '--staged');
    assert.equal(res.status, 1, res.stdout + res.stderr);
    assert.match(
      res.stdout,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/StagedButton\.tsx: baseline 0 → now 1/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
