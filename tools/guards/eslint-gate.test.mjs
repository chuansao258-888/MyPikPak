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
import {
  eslintBaselineHasIncrease,
  eslintEntryIdentity,
  validateEslintRestrictedMessages,
} from './foundation-gate.mjs';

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

function initFixtureRepo(dir) {
  assert.equal(runGit(dir, 'init', '-q').status, 0);
  assert.equal(runGit(dir, 'config', 'user.name', 'test').status, 0);
  assert.equal(runGit(dir, 'config', 'user.email', 'dev@local').status, 0);
  assert.equal(runGit(dir, 'config', 'core.autocrlf', 'false').status, 0);
  assert.equal(runGit(dir, 'config', 'commit.gpgsign', 'false').status, 0);
}

function stageFixture(dir, ...paths) {
  const res = runGit(dir, 'add', '--', ...paths);
  assert.equal(res.status, 0, res.stdout + res.stderr);
}

function commitFixture(dir, message = 'init') {
  const res = runGit(dir, 'commit', '-q', '-m', message);
  assert.equal(res.status, 0, res.stdout + res.stderr);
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
    initFixtureRepo(dir);
    stageFixture(
      dir,
      'ui/eslint.config.js',
      'ui/src/features/demo/StagedButton.tsx',
      BASELINE_REL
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

test('site_keyed_entries_keep_tag_identity', () => {
  const g7 = '(G7) site:0123456789abcdef01234567';
  const uiR30 = '(UI-R30) site:89abcdef0123456789abcdef';
  assert.match(g7, /^\(G7\) site:[a-f0-9]{24}$/);
  assert.match(uiR30, /^\(UI-R30\) site:[a-f0-9]{24}$/);
  assert.equal(eslintEntryIdentity(g7), 'G7');
  assert.equal(eslintEntryIdentity(uiR30), 'UI-R30');
  const legacy = {
    'no-restricted-syntax': {
      'ui/src/features/demo/A.tsx': ['G7', 'UI-R30'],
    },
  };
  const keyed = {
    'no-restricted-syntax': {
      'ui/src/features/demo/A.tsx': [g7, uiR30],
    },
  };
  assert.equal(eslintBaselineHasIncrease(legacy, keyed), false);
  // Back to a bare tag would let the slot cover a different site.
  assert.equal(eslintBaselineHasIncrease(keyed, legacy), true);
});

test('stale_baseline_entry_fails_check', () => {
  const dir = makeFixture(
    {
      'demo/Stale.tsx': 'export function Stale() {\n  return <span>ok</span>;\n}\n',
      'demo/Fresh.tsx':
        'export function Fresh() {\n  return <button type="button">go</button>;\n}\n',
    },
    {
      'no-restricted-syntax': {
        'ui/src/features/demo/Stale.tsx': [
          '(G7) site:0123456789abcdef01234567',
        ],
      },
    }
  );
  try {
    const res = runGate(dir, '--check');
    const out = res.stdout + res.stderr;
    assert.equal(res.status, 1, out);
    assert.match(
      out,
      /GATE SHRINK no-restricted-syntax ui\/src\/features\/demo\/Stale\.tsx: baseline 1 → now 0/
    );
    assert.match(out, /node tools\/guards\/eslint-gate\.mjs --shrink/);
    assert.match(
      out,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/Fresh\.tsx: baseline 0 → now 1/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('stale_baseline_entry_fails_staged', () => {
  const dir = makeFixture(
    {
      'demo/Stale.tsx': 'export function Stale() {\n  return <span>ok</span>;\n}\n',
      'demo/Fresh.tsx':
        'export function Fresh() {\n  return <button type="button">go</button>;\n}\n',
    },
    {
      'no-restricted-syntax': {
        'ui/src/features/demo/Stale.tsx': [
          '(G7) site:0123456789abcdef01234567',
        ],
      },
    }
  );
  try {
    initFixtureRepo(dir);
    stageFixture(
      dir,
      'ui/eslint.config.js',
      'ui/src/features/demo/Stale.tsx',
      'ui/src/features/demo/Fresh.tsx',
      BASELINE_REL
    );
    const res = runGate(dir, '--check', '--staged');
    const out = res.stdout + res.stderr;
    assert.equal(res.status, 1, out);
    assert.match(
      out,
      /GATE SHRINK no-restricted-syntax ui\/src\/features\/demo\/Stale\.tsx: baseline 1 → now 0/
    );
    assert.match(out, /node tools\/guards\/eslint-gate\.mjs --shrink/);
    assert.match(
      out,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/Fresh\.tsx: baseline 0 → now 1/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('same_file_same_tag_substitution_fails', () => {
  const rel = 'ui/src/features/demo/Substitute.tsx';
  const dir = makeFixture(
    {
      'demo/Substitute.tsx':
        'export function Substitute() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const baseline = JSON.parse(
      readFileSync(path.join(dir, BASELINE_REL), 'utf8')
    );
    const entries = baseline['no-restricted-syntax'][rel];
    assert.equal(entries.length, 1);
    assert.match(entries[0], /^\(G7\) site:[a-f0-9]{24}$/);
    writeFixtureFile(
      dir,
      rel,
      'export function Substitute() {\n  return <input type="text" />;\n}\n'
    );
    const res = runGate(dir, '--check');
    const out = res.stdout + res.stderr;
    assert.equal(res.status, 1, out);
    assert.match(
      out,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/Substitute\.tsx: baseline 1 → now 1/
    );
    assert.match(out, /Raw <input>/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('staged_baseline_only_change_is_checked', () => {
  const rel = 'ui/src/features/demo/Check.tsx';
  const dir = makeFixture(
    {
      'demo/Check.tsx':
        'export function Check() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const liveBaseline = JSON.parse(
      readFileSync(path.join(dir, BASELINE_REL), 'utf8')
    );
    initFixtureRepo(dir);
    stageFixture(dir, 'ui/eslint.config.js', rel, BASELINE_REL);
    commitFixture(dir);
    const clean = runGate(dir, '--check', '--staged');
    assert.equal(clean.status, 0, clean.stdout + clean.stderr);
    assert.match(clean.stdout, /GATE OK/);

    const staleBaseline = {
      'no-restricted-syntax': {
        ...liveBaseline['no-restricted-syntax'],
        'ui/src/features/demo/Gone.tsx': [
          '(G7) site:0123456789abcdef01234567',
        ],
      },
    };
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify(staleBaseline, null, 2)}\n`
    );
    stageFixture(dir, BASELINE_REL);
    const stale = runGate(dir, '--check', '--staged');
    const staleOut = stale.stdout + stale.stderr;
    assert.equal(stale.status, 1, staleOut);
    assert.match(
      staleOut,
      /GATE SHRINK no-restricted-syntax ui\/src\/features\/demo\/Gone\.tsx: baseline 1 → now 0/
    );
    assert.match(staleOut, /node tools\/guards\/eslint-gate\.mjs --shrink/);

    writeFixtureFile(dir, BASELINE_REL, '{}\n');
    stageFixture(dir, BASELINE_REL);
    const removed = runGate(dir, '--check', '--staged');
    const removedOut = removed.stdout + removed.stderr;
    assert.equal(removed.status, 1, removedOut);
    assert.match(
      removedOut,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/Check\.tsx: baseline 0 → now 1/
    );
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('staged_delete_leaves_stale_entries', () => {
  const rel = 'ui/src/features/demo/Deleted.tsx';
  const dir = makeFixture(
    {
      'demo/Deleted.tsx':
        'export function Deleted() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    initFixtureRepo(dir);
    stageFixture(dir, 'ui/eslint.config.js', rel, BASELINE_REL);
    commitFixture(dir);
    const removed = runGit(dir, 'rm', '-q', rel);
    assert.equal(removed.status, 0, removed.stdout + removed.stderr);
    const res = runGate(dir, '--check', '--staged');
    const out = res.stdout + res.stderr;
    assert.equal(res.status, 1, out);
    assert.match(
      out,
      /GATE SHRINK no-restricted-syntax ui\/src\/features\/demo\/Deleted\.tsx: baseline 1 → now 0/
    );
    assert.match(out, /node tools\/guards\/eslint-gate\.mjs --shrink/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('staged_rename_moves_sites', () => {
  const oldRel = 'ui/src/features/demo/OldName.tsx';
  const newRel = 'ui/src/features/demo/NewName.tsx';
  const dir = makeFixture(
    {
      'demo/OldName.tsx':
        'export function OldName() {\n  return <button type="button">go</button>;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const liveBaseline = JSON.parse(
      readFileSync(path.join(dir, BASELINE_REL), 'utf8')
    );
    initFixtureRepo(dir);
    stageFixture(dir, 'ui/eslint.config.js', oldRel, BASELINE_REL);
    commitFixture(dir);
    const moved = runGit(dir, 'mv', oldRel, newRel);
    assert.equal(moved.status, 0, moved.stdout + moved.stderr);
    const res = runGate(dir, '--check', '--staged');
    const out = res.stdout + res.stderr;
    assert.equal(res.status, 1, out);
    assert.match(
      out,
      /GATE SHRINK no-restricted-syntax ui\/src\/features\/demo\/OldName\.tsx: baseline 1 → now 0/
    );
    assert.match(
      out,
      /GATE FAIL no-restricted-syntax ui\/src\/features\/demo\/NewName\.tsx: baseline 0 → now 1/
    );
    assert.match(out, /node tools\/guards\/eslint-gate\.mjs --shrink/);

    const movedBaseline = {
      'no-restricted-syntax': {
        [newRel]: liveBaseline['no-restricted-syntax'][oldRel],
      },
    };
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify(movedBaseline, null, 2)}\n`
    );
    stageFixture(dir, BASELINE_REL);
    const fixed = runGate(dir, '--check', '--staged');
    assert.equal(fixed.status, 0, fixed.stdout + fixed.stderr);
    assert.match(fixed.stdout, /GATE OK/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('staged_ignores_unstaged_and_untracked', () => {
  const rel = 'ui/src/features/demo/Tracked.tsx';
  const buttonSource =
    'export function Tracked() {\n  return <button type="button">go</button>;\n}\n';
  const cleanSource =
    'export function Tracked() {\n  return <span>ok</span>;\n}\n';
  const dir = makeFixture({ 'demo/Tracked.tsx': buttonSource }, null);
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    initFixtureRepo(dir);
    stageFixture(dir, 'ui/eslint.config.js', rel, BASELINE_REL);
    commitFixture(dir);

    writeFixtureFile(dir, rel, cleanSource);
    writeFixtureFile(dir, 'ui/src/features/demo/Untracked.tsx', buttonSource);
    const configPath = path.join(dir, 'ui', 'eslint.config.js');
    const originalConfig = readFileSync(configPath, 'utf8');
    assert.ok(
      originalConfig.includes('JSXOpeningElement[name.name="button"]'),
      'fixture config lacks the raw button selector'
    );
    writeFileSync(
      configPath,
      originalConfig.replace(
        'JSXOpeningElement[name.name="button"]',
        'JSXOpeningElement[name.name="button-unused"]'
      )
    );
    const ignored = runGate(dir, '--check', '--staged');
    assert.equal(ignored.status, 0, ignored.stdout + ignored.stderr);
    assert.match(ignored.stdout, /GATE OK/);

    stageFixture(dir, 'ui/eslint.config.js');
    const configOnly = runGate(dir, '--check', '--staged');
    const out = configOnly.stdout + configOnly.stderr;
    assert.equal(configOnly.status, 1, out);
    assert.match(
      out,
      /GATE SHRINK no-restricted-syntax ui\/src\/features\/demo\/Tracked\.tsx: baseline 1 → now 0/
    );
    assert.match(out, /node tools\/guards\/eslint-gate\.mjs --shrink/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test('shrink_never_adds_entries_or_files', () => {
  const keptRel = 'ui/src/features/demo/Kept.tsx';
  const addedRel = 'ui/src/features/demo/Added.tsx';
  const dir = makeFixture(
    {
      'demo/Kept.tsx':
        'export function Kept() {\n  return <button type="button">go</button>;\n}\n',
      'demo/Added.tsx':
        'export function Added() {\n  return <input type="text" />;\n}\n',
    },
    null
  );
  try {
    const write = runGate(dir, '--write-baseline');
    assert.equal(write.status, 0, write.stdout + write.stderr);
    const before = JSON.parse(
      readFileSync(path.join(dir, BASELINE_REL), 'utf8')
    );
    const keptEntries = before['no-restricted-syntax'][keptRel];
    const staleBaseline = {
      'no-restricted-syntax': {
        [keptRel]: keptEntries,
        'ui/src/features/demo/Gone.tsx': [
          '(G7) site:0123456789abcdef01234567',
        ],
      },
    };
    writeFixtureFile(
      dir,
      BASELINE_REL,
      `${JSON.stringify(staleBaseline, null, 2)}\n`
    );
    const res = runGate(dir, '--shrink');
    assert.equal(res.status, 0, res.stdout + res.stderr);
    const after = JSON.parse(readFileSync(path.join(dir, BASELINE_REL), 'utf8'));
    assert.deepEqual(after, {
      'no-restricted-syntax': { [keptRel]: keptEntries },
    });
    assert.ok(!after['no-restricted-syntax'][addedRel]);
    const countEntries = (baseline) =>
      Object.values(baseline).reduce(
        (sum, byFile) =>
          sum +
          Object.values(byFile).reduce((fileSum, list) => fileSum + list.length, 0),
        0
      );
    const countFiles = (baseline) =>
      new Set(
        Object.values(baseline).flatMap((byFile) => Object.keys(byFile))
      ).size;
    assert.ok(countEntries(after) <= countEntries(staleBaseline));
    assert.ok(countFiles(after) <= countFiles(staleBaseline));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
