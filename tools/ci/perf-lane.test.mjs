import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkRun, planLane, repositoryFiles, targetOf } from './perf-lane.mjs';

test('perf lane plans every perf test under its own cargo target', () => {
  const source = `
    #[test]
    #[ignore = "perf: 1M rows"]
    fn slow() {}
    #[ignore = "perf: async"]
    #[tokio::test]
    async fn slow_async() {}
    #[ignore = "tool: rewrites a file"]
    fn regenerate() {}
  `;
  const plan = planLane([
    ['crates/foo/src/a/b.rs', source],
    ['crates/foo/tests/big.rs', source],
    ['crates/foo/tests/big/part.rs', '#[ignore = "perf: part"] fn part() {}'],
    ['crates/bar/tests/none.rs', 'fn plain() {}'],
  ]);
  assert.deepEqual([...plan.keys()], ['foo']);
  assert.deepEqual([...plan.get('foo').targets], ['--lib', '--test big']);
  assert.deepEqual(plan.get('foo').names, ['slow', 'slow_async', 'slow', 'slow_async', 'part']);
  assert.throws(() => targetOf('crates/foo/benches/x.rs'));
});

test('perf lane fails when a budget is skipped, missing, failed or a tool ran', () => {
  const line = (name, result) => `test m::${name} ... ${result}\r\n`;
  assert.deepEqual(checkRun(['a', 'b'], line('a', 'ok') + line('b', 'ok')), []);
  assert.equal(checkRun(['a'], 'running 0 tests\n\ntest result: ok. 0 passed').length, 1);
  assert.equal(checkRun(['a', 'b'], line('a', 'ok') + line('b', 'FAILED')).length, 1);
  assert.equal(checkRun(['a', 'a'], line('a', 'ok')).length, 1);
  assert.match(checkRun(['a'], line('a', 'ok') + line('regenerate', 'ok'))[0], /not a perf test/);
});

test('perf lane finds the repository budgets', () => {
  const plan = planLane(repositoryFiles());
  assert.deepEqual([...plan.keys()].sort(), ['core', 'desktop', 'storage-sqlite']);
  // Guard fixtures under tests/support are strings, not budgets.
  assert.deepEqual([...plan.get('desktop').targets], ['--lib', '--test bef_overhead']);
  const total = [...plan.values()].reduce((sum, { names }) => sum + names.length, 0);
  assert.ok(total >= 18, `only ${total} perf tests found`);
});
