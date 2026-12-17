import test from 'node:test';
import assert from 'node:assert/strict';
import {
  mkdirSync,
  mkdtempSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { checkEdits } from './agent/edit.mjs';

// Fixture repos must never inherit a caller's git hook variables (GIT_DIR, GIT_INDEX_FILE, ...).
for (const key of Object.keys(process.env)) if (/^GIT_/i.test(key)) delete process.env[key];

function cleanEnv() {
  const env = {};
  for (const [key, value] of Object.entries(process.env)) {
    if (!/^GIT_/i.test(key)) env[key] = value;
  }
  return env;
}

function writeFixtureFile(root, rel, content) {
  const full = path.join(root, ...rel.split('/'));
  mkdirSync(path.dirname(full), { recursive: true });
  writeFileSync(full, content);
}

function repoPath(root, rel) {
  return path.join(root, ...rel.split('/'));
}

function makeRepo(files = {}) {
  const root = mkdtempSync(path.join(tmpdir(), 'agent-edit-'));
  for (const [rel, content] of Object.entries({ 'README.md': 'fixture\n', ...files })) {
    writeFixtureFile(root, rel, content);
  }
  const git = (...args) => {
    const res = spawnSync('git', ['-C', root, ...args], {
      encoding: 'utf8',
      env: cleanEnv(),
    });
    assert.equal(res.status, 0, `git ${args.join(' ')} failed: ${res.stderr}`);
    return res;
  };
  git('init', '-q', '-b', 'master');
  git('config', 'user.name', 'agent edit test');
  git('config', 'user.email', 'agent-edit-test@local');
  git('config', 'core.autocrlf', 'false');
  git('config', 'commit.gpgsign', 'false');
  git('add', '-A');
  git('commit', '-q', '-m', 'init');
  return {
    root,
    git,
    write(rel, content) {
      writeFixtureFile(root, rel, content);
    },
    cleanup() {
      rmSync(root, { recursive: true, force: true });
    },
  };
}

test('raw HTML controls and inline geometry are flagged on new feature files', async () => {
  const repo = makeRepo();
  try {
    const rel = 'ui/src/features/demo/NewView.tsx';
    repo.write(
      rel,
      [
        'export function NewView() {',
        '  return (',
        '    <div>',
        '      <button type="button">Go</button>',
        '      <Button',
        '        style={{ height: 24, paddingInline: 4 }}',
        '      >x</Button>',
        '      <IconButton style={{ fontSize: 11 }}>y</IconButton>',
        '    </div>',
        '  );',
        '}',
      ].join('\n') + '\n',
    );
    const out = await checkEdits(repo.root, [repoPath(repo.root, rel)]);
    assert.ok(
      out.some((m) => /G7/.test(m) && /raw <button>/.test(m) && /ui\/src\/components\/index\.ts/.test(m)),
      out.join('\n'),
    );
    assert.ok(
      out.some((m) => /CONS-R16/.test(m) && /Button/.test(m) && /height/.test(m)),
      out.join('\n'),
    );
    assert.ok(
      out.some((m) => /CONS-R16/.test(m) && /padding-inline/.test(m)),
      out.join('\n'),
    );
    assert.ok(
      out.some((m) => /CONS-R16/.test(m) && /IconButton/.test(m) && /font-size/.test(m)),
      out.join('\n'),
    );
    assert.ok(out.every((m) => !m.includes(repo.root)), 'messages must use repo-relative paths');
  } finally {
    repo.cleanup();
  }
});

test('shared control CSS overrides are flagged and layout-only rules pass', async () => {
  const repo = makeRepo({ 'ui/src/features/demo/demo.css': '.mp-library-list { margin: 0; }\n' });
  try {
    const rel = 'ui/src/features/demo/demo.css';
    repo.write(
      rel,
      [
        '.mp-library-list { margin: 0; }',
        '.mp-btn {',
        '  height: 40px;',
        '  margin-left: auto;',
        '}',
        '.mp-panel { display: flex; gap: 8px; }',
      ].join('\n') + '\n',
    );
    const out = await checkEdits(repo.root, [repoPath(repo.root, rel)]);
    assert.equal(out.length, 1, out.join('\n'));
    assert.match(out[0], /CONS-R16/);
    assert.match(out[0], /\.mp-btn/);
    assert.match(out[0], /height/);
  } finally {
    repo.cleanup();
  }
});

test('backend shortcuts are flagged on changed Rust lines', async () => {
  const repo = makeRepo({ 'crates/core/src/demo.rs': 'pub fn ok() -> i32 { 1 }\n' });
  try {
    const rel = 'crates/core/src/demo.rs';
    repo.write(
      rel,
      [
        'pub fn ok() -> i32 { 1 }',
        'pub fn bad() {',
        '    let _ = std::thread::spawn(|| {});',
        '    let _ = "x".parse::<i32>().unwrap();',
        '    println!("debug");',
        '    let _ = reqwest::Client::new();',
        '    if code.status() == 401 {}',
        '}',
      ].join('\n') + '\n',
    );
    const out = await checkEdits(repo.root, [repoPath(repo.root, rel)]);
    for (const id of ['BE-R4', 'BE-R8', 'BE-R6', 'BE-R9', 'BE-R1']) {
      assert.ok(out.some((m) => m.includes(id)), `${id}\n${out.join('\n')}`);
    }
    assert.ok(out.some((m) => /BE-R4/.test(m) && /tasks\.rs/.test(m)), out.join('\n'));
  } finally {
    repo.cleanup();
  }
});

test('harmless adjacent edit on legacy violations produces no findings', async () => {
  const repo = makeRepo({
    'ui/src/features/demo/Legacy.tsx': [
      'export function Legacy() {',
      '  return <button type="button">old</button>;',
      '}',
    ].join('\n') + '\n',
    'ui/src/features/demo/legacy.css': '.mp-btn { height: 40px; }\n',
    'crates/core/src/legacy.rs':
      'pub fn legacy() { println!("old"); let _ = Some(1).unwrap(); }\n',
  });
  try {
    repo.write(
      'ui/src/features/demo/Legacy.tsx',
      [
        'export function Legacy() {',
        '  const harmless = 1;',
        '  return <button type="button">old</button>;',
        '}',
      ].join('\n') + '\n',
    );
    repo.write(
      'ui/src/features/demo/legacy.css',
      [
        '.mp-btn { height: 40px; }',
        '.mp-panel { display: flex; }',
      ].join('\n') + '\n',
    );
    repo.write(
      'crates/core/src/legacy.rs',
      [
        'pub fn legacy() { println!("old"); let _ = Some(1).unwrap(); }',
        '// harmless note',
      ].join('\n') + '\n',
    );
    const out = await checkEdits(repo.root, [
      repoPath(repo.root, 'ui/src/features/demo/Legacy.tsx'),
      repoPath(repo.root, 'ui/src/features/demo/legacy.css'),
      repoPath(repo.root, 'crates/core/src/legacy.rs'),
    ]);
    assert.deepEqual(out, []);
  } finally {
    repo.cleanup();
  }
});

test('new definitions matching the reuse catalog are flagged by exact name', async () => {
  const catalog = {
    entries: [
      {
        kind: 'ts-component',
        name: 'Button',
        path: 'ui/src/components/Button.tsx',
        line: 24,
        signature: '',
        doc: '',
      },
      {
        kind: 'rust-fn',
        name: 'parse_magnet_link',
        path: 'crates/core/src/clipboard/magnet_link.rs',
        line: 22,
        signature: '',
        doc: '',
      },
      {
        kind: 'rust-fn',
        name: 'new',
        path: 'crates/core/src/other.rs',
        line: 3,
        signature: '',
        doc: '',
      },
    ],
  };
  const repo = makeRepo({
    'tools/guards/reuse-catalog.json': `${JSON.stringify(catalog, null, 2)}\n`,
  });
  try {
    repo.write(
      'ui/src/features/demo/Dup.tsx',
      'export function Button() {\n  return <div />;\n}\n',
    );
    repo.write(
      'crates/core/src/dup.rs',
      'pub fn parse_magnet_link() {}\n\npub fn new() {}\n',
    );
    const out = await checkEdits(repo.root, [
      repoPath(repo.root, 'ui/src/features/demo/Dup.tsx'),
      repoPath(repo.root, 'crates/core/src/dup.rs'),
    ]);
    const button = out.find((m) => /Button/.test(m));
    assert.ok(button, out.join('\n'));
    assert.match(button, /REUSE/);
    assert.match(button, /G10/);
    assert.match(button, /ui\/src\/components\/Button\.tsx:24/);
    const magnet = out.find((m) => /parse_magnet_link/.test(m));
    assert.ok(magnet, out.join('\n'));
    assert.match(magnet, /crates\/core\/src\/clipboard\/magnet_link\.rs:22/);
    assert.ok(!out.some((m) => m.includes('other.rs')), out.join('\n'));
  } finally {
    repo.cleanup();
  }
});

test('unrelated, test, binary, symlink and comment lines are skipped', async () => {
  const repo = makeRepo();
  const outside = mkdtempSync(path.join(tmpdir(), 'agent-edit-outside-'));
  try {
    repo.write(
      'ui/src/components/NotScope.tsx',
      'export function X() { return <button>x</button>; }\n',
    );
    repo.write(
      'crates/core/src/demo_tests.rs',
      'pub fn t() { println!("x"); let _ = Some(1).unwrap(); }\n',
    );
    repo.write('crates/core/src/tests/helper.rs', 'pub fn t() { println!("x"); }\n');
    repo.write('docs/note.md', '<button>\n');
    repo.write(
      'ui/src/features/demo/blob.tsx',
      Buffer.from([0, 1, 2, 0, 60, 98, 117, 116, 116, 111, 110]),
    );
    repo.write(
      'ui/src/features/demo/Notes.tsx',
      '// <button> inside a comment\nexport const note = "x";\n',
    );
    repo.write(
      'crates/core/src/notes.rs',
      '// println!("no") and .unwrap()\n/* tokio::spawn( */\npub const X: i32 = 1;\n',
    );
    writeFixtureFile(outside, 'Out.tsx', 'export function O() { return <button>x</button>; }\n');
    writeFixtureFile(outside, 'Link.tsx', 'export function L() { return <button>x</button>; }\n');

    const out = await checkEdits(repo.root, [
      repoPath(repo.root, 'ui/src/components/NotScope.tsx'),
      repoPath(repo.root, 'crates/core/src/demo_tests.rs'),
      repoPath(repo.root, 'crates/core/src/tests/helper.rs'),
      repoPath(repo.root, 'docs/note.md'),
      repoPath(repo.root, 'ui/src/features/demo/blob.tsx'),
      repoPath(repo.root, 'ui/src/features/demo/Notes.tsx'),
      repoPath(repo.root, 'crates/core/src/notes.rs'),
      repoPath(outside, 'Out.tsx'),
    ]);
    assert.deepEqual(out, []);

    const linkRel = 'ui/src/features/demo/Link.tsx';
    try {
      symlinkSync(repoPath(outside, 'Link.tsx'), repoPath(repo.root, linkRel), 'file');
      const linked = await checkEdits(repo.root, [repoPath(repo.root, linkRel)]);
      assert.deepEqual(linked, []);
    } catch (err) {
      if (!['EPERM', 'EACCES', 'ENOTSUP', 'UNKNOWN'].includes(err?.code)) throw err;
    }
  } finally {
    rmSync(outside, { recursive: true, force: true });
    repo.cleanup();
  }
});

test('windows-style absolute paths normalize to repo-relative paths', async () => {
  const repo = makeRepo({ 'ui/src/features/demo/Win.tsx': 'export const ok = 1;\n' });
  try {
    const rel = 'ui/src/features/demo/Win.tsx';
    repo.write(rel, 'export const ok = 1;\nexport const bad = <button type="button">x</button>;\n');
    const abs = repoPath(repo.root, rel);
    const variants = [abs];
    if (process.platform === 'win32') {
      variants.push(abs.replace(/\\/g, '/'));
      variants.push(abs.replace(/^([A-Za-z]):/, (_, drive) => `${drive.toLowerCase()}:`));
    }
    for (const variant of variants) {
      const out = await checkEdits(repo.root, [variant]);
      assert.equal(out.length, 1, out.join('\n'));
      assert.match(out[0], /^G7 ui\/src\/features\/demo\/Win\.tsx:2 /);
      assert.ok(!out[0].includes(repo.root));
    }
  } finally {
    repo.cleanup();
  }
});

test('git child processes ignore inherited GIT_DIR and GIT_INDEX_FILE', async () => {
  const repo = makeRepo({
    'ui/src/features/demo/Env.tsx': [
      'export function Env() {',
      '  return <button type="button">legacy</button>;',
      '}',
    ].join('\n') + '\n',
  });
  try {
    const rel = 'ui/src/features/demo/Env.tsx';
    repo.write(
      rel,
      [
        'export function Env() {',
        '  const added = 1;',
        '  return <button type="button">legacy</button>;',
        '}',
      ].join('\n') + '\n',
    );
    const prevDir = process.env.GIT_DIR;
    const prevIndex = process.env.GIT_INDEX_FILE;
    process.env.GIT_DIR = path.join(repo.root, 'does-not-exist');
    process.env.GIT_INDEX_FILE = path.join(repo.root, 'no-index');
    try {
      const out = await checkEdits(repo.root, [repoPath(repo.root, rel)]);
      assert.deepEqual(out, []);
    } finally {
      if (prevDir === undefined) delete process.env.GIT_DIR;
      else process.env.GIT_DIR = prevDir;
      if (prevIndex === undefined) delete process.env.GIT_INDEX_FILE;
      else process.env.GIT_INDEX_FILE = prevIndex;
    }
  } finally {
    repo.cleanup();
  }
});

test('unchanged tracked files and oversized files return no findings', async () => {
  const repo = makeRepo({
    'ui/src/features/demo/Legacy.tsx':
      'export function Legacy() {\n  return <button type="button">x</button>;\n}\n',
  });
  try {
    const unchanged = await checkEdits(repo.root, [
      repoPath(repo.root, 'ui/src/features/demo/Legacy.tsx'),
    ]);
    assert.deepEqual(unchanged, []);
    const hugeRel = 'ui/src/features/demo/Huge.tsx';
    repo.write(hugeRel, '<button>x</button>\n'.repeat(70000));
    const huge = await checkEdits(repo.root, [repoPath(repo.root, hugeRel)]);
    assert.deepEqual(huge, []);
  } finally {
    repo.cleanup();
  }
});
