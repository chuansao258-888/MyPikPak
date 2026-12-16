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
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const gate = path.join(here, 'eslint-gate.mjs');
const repoRoot = path.resolve(here, '..', '..');
const realConfig = path.join(repoRoot, 'ui', 'eslint.config.js');
const realNodeModules = path.join(repoRoot, 'ui', 'node_modules');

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
  writeFixtureFile(
    dir,
    'tools/guards/eslint-baseline.json',
    `${JSON.stringify(baseline, null, 2)}\n`
  );
  return dir;
}

function runGate(dir, ...args) {
  return spawnSync(process.execPath, [gate, ...args], {
    cwd: dir,
    encoding: 'utf8',
  });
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
    {
      'no-restricted-syntax': {
        'ui/src/features/demo/BaselineButton.tsx': 1,
      },
    }
  );
  try {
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
