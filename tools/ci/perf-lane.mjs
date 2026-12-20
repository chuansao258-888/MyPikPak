// Runs every `#[ignore = "perf: ..."]` Rust test in release profile and proves each
// one ran: `cargo test` exits 0 when a filter matches nothing, so the exit code alone
// says little. The list comes from the sources, there is no second copy to forget.
//   node tools/ci/perf-lane.mjs [--list]
import { spawn } from 'node:child_process';
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const IGNORED = /^[ \t]*#\[ignore\s*=\s*"perf: [^"]*"\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+(\w+)/gm;

function rustFiles(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return rustFiles(full);
    return entry.name.endsWith('.rs') ? [full] : [];
  });
}

/** `crates/<crate>/src/**` runs with --lib, `crates/<crate>/tests/<target>[/..]` with --test. */
export function targetOf(rel) {
  const [, crate, kind, first] = rel.split('/');
  if (kind === 'src') return { crate, target: '--lib' };
  if (kind === 'tests') return { crate, target: `--test ${first.replace(/\.rs$/, '')}` };
  throw new Error(`${rel}: a perf test must live under src/ or tests/`);
}

/** Map of crate -> { targets, names } for the given [relative path, source] pairs. */
export function planLane(files) {
  const plan = new Map();
  for (const [rel, source] of files) {
    for (const [, name] of source.matchAll(IGNORED)) {
      const { crate, target } = targetOf(rel);
      const entry = plan.get(crate) ?? { targets: new Set(), names: [] };
      entry.targets.add(target);
      entry.names.push(name);
      plan.set(crate, entry);
    }
  }
  return plan;
}

/** Problems between the expected names and what libtest printed. */
export function checkRun(names, output) {
  const ok = [];
  for (const [, full] of output.matchAll(/^test (\S+) \.\.\. ok\r?$/gm)) ok.push(full.split('::').pop());
  const problems = [];
  for (const name of new Set([...names, ...ok])) {
    const expected = names.filter((item) => item === name).length;
    const passed = ok.filter((item) => item === name).length;
    if (passed < expected) problems.push(`${name} did not pass (${passed} of ${expected})`);
    if (passed > expected) problems.push(`${name} ran but is not a perf test`);
  }
  return problems;
}

export function repositoryFiles(root = ROOT) {
  return rustFiles(path.join(root, 'crates')).map((full) => [
    path.relative(root, full).replaceAll('\\', '/'),
    readFileSync(full, 'utf8'),
  ]);
}

function run(args) {
  return new Promise((resolve, reject) => {
    const child = spawn('cargo', args, { cwd: ROOT, stdio: ['ignore', 'pipe', 'inherit'] });
    let output = '';
    child.stdout.on('data', (chunk) => {
      output += chunk;
      process.stdout.write(chunk);
    });
    child.on('error', reject);
    child.on('close', (code) => resolve({ code, output }));
  });
}

async function main() {
  const plan = planLane(repositoryFiles());
  if (plan.size === 0) throw new Error('no perf test found');
  const problems = [];
  let total = 0;
  for (const [crate, { targets, names }] of plan) {
    total += names.length;
    const args = [
      'test', '--release', '-p', `mypikpak-${crate}`, '--no-fail-fast',
      ...[...targets].flatMap((target) => target.split(' ')),
      '--', '--ignored', '--show-output', '--test-threads=1', ...names,
    ];
    console.log(`cargo ${args.join(' ')}`);
    if (process.argv.includes('--list')) continue;
    const { code, output } = await run(args);
    if (code !== 0) problems.push(`${crate}: cargo exited ${code}`);
    problems.push(...checkRun(names, output).map((problem) => `${crate}: ${problem}`));
  }
  for (const problem of problems) console.log(`PERF FAIL ${problem}`);
  if (problems.length > 0) process.exit(1);
  console.log(`PERF OK ${total} budgets`);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
