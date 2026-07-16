const test = require('node:test')
const assert = require('node:assert')
const { createTransferProjection } = require('../renderer/transfer-projection')

function deferred() {
  let resolve
  let reject
  const promise = new Promise((yes, no) => { resolve = yes; reject = no })
  return { promise, resolve, reject }
}

test('transfer projection buffers deltas that race the initial snapshot and replays continuously', async () => {
  const snapshot = deferred()
  const changes = []
  const projection = createTransferProjection({
    requestSnapshot: () => snapshot.promise,
    onChange: (entries, revision) => changes.push({ entries, revision }),
  })

  const sync = projection.synchronize()
  projection.receive({ kind: 'delta', revision: 2, upserts: [{ id: 'a', done: 2 }], removedIds: [] })
  snapshot.resolve({ kind: 'snapshot', revision: 1, entries: [{ id: 'a', done: 1 }] })
  await sync

  assert.deepStrictEqual(projection.entries(), [{ id: 'a', done: 2 }])
  assert.strictEqual(projection.status().revision, 2)
  assert.deepStrictEqual(changes.map((change) => change.revision), [1, 2])
})

test('transfer projection ignores duplicates, handles removal, and deduplicates gap resync', async () => {
  const gapSnapshot = deferred()
  let requests = 0
  const projection = createTransferProjection({
    requestSnapshot: () => {
      requests += 1
      return requests === 1
        ? { kind: 'snapshot', revision: 1, entries: [{ id: 'a', done: 1 }, { id: 'b' }] }
        : gapSnapshot.promise
    },
  })
  await projection.synchronize()

  projection.receive({ kind: 'delta', revision: 3, upserts: [{ id: 'a', done: 3 }], removedIds: [] })
  projection.receive({ kind: 'delta', revision: 4, upserts: [], removedIds: ['b'] })
  projection.receive({ kind: 'delta', revision: 3, upserts: [{ id: 'a', done: 30 }], removedIds: [] })
  await Promise.resolve()
  assert.strictEqual(requests, 2)
  assert.strictEqual(projection.status().resyncing, true)

  gapSnapshot.resolve({ kind: 'snapshot', revision: 2, entries: [{ id: 'a', done: 2 }, { id: 'b' }] })
  await new Promise((resolve) => setImmediate(resolve))

  assert.deepStrictEqual(projection.entries(), [{ id: 'a', done: 3 }])
  assert.strictEqual(projection.status().revision, 4)
  assert.strictEqual(requests, 2)
})

test('hidden transfer projection advances revision without rendering and renders latest state once shown', async () => {
  let visible = false
  let renders = 0
  const changes = []
  const projection = createTransferProjection({
    requestSnapshot: async () => ({ kind: 'snapshot', revision: 1, entries: [{ id: 'a', done: 1 }] }),
    isVisible: () => visible,
    onChange: (entries, revision) => changes.push({ entries, revision }),
    onRender: () => { renders += 1 },
  })
  await projection.synchronize()
  projection.receive({ kind: 'delta', revision: 2, upserts: [{ id: 'a', done: 2 }], removedIds: [] })
  projection.receive({ kind: 'delta', revision: 3, upserts: [{ id: 'a', done: 3 }], removedIds: [] })

  assert.strictEqual(renders, 0)
  assert.strictEqual(changes.at(-1).revision, 3)
  visible = true
  assert.strictEqual(projection.render(), true)
  assert.strictEqual(projection.render(), false)
  assert.strictEqual(renders, 1)
  assert.deepStrictEqual(projection.entries(), [{ id: 'a', done: 3 }])
})

test('a new window projection rebuilds atomically from its own snapshot baseline', async () => {
  const first = createTransferProjection({
    requestSnapshot: async () => ({ kind: 'snapshot', revision: 4, entries: [{ id: 'old' }] }),
  })
  await first.synchronize()
  const reloaded = createTransferProjection({
    requestSnapshot: async () => ({ kind: 'snapshot', revision: 8, entries: [{ id: 'current' }] }),
  })
  await reloaded.synchronize()

  assert.deepStrictEqual(first.entries(), [{ id: 'old' }])
  assert.deepStrictEqual(reloaded.entries(), [{ id: 'current' }])
  assert.strictEqual(reloaded.status().revision, 8)
})

test('failed gap resync preserves the current projection and remains explicitly retryable', async () => {
  let requests = 0
  const errors = []
  const projection = createTransferProjection({
    requestSnapshot: async () => {
      requests += 1
      if (requests === 1) return { kind: 'snapshot', revision: 1, entries: [{ id: 'a', done: 1 }] }
      if (requests === 2) throw new Error('resync unavailable')
      return { kind: 'snapshot', revision: 3, entries: [{ id: 'a', done: 3 }] }
    },
    onError: (error) => errors.push(error.message),
  })
  await projection.synchronize()

  projection.receive({ kind: 'delta', revision: 3, upserts: [{ id: 'a', done: 30 }], removedIds: [] })
  await new Promise((resolve) => setImmediate(resolve))

  assert.deepStrictEqual(projection.entries(), [{ id: 'a', done: 1 }])
  assert.deepStrictEqual(projection.status(), {
    revision: 1,
    initialized: true,
    resyncing: false,
    buffered: 1,
    dirty: false,
  })
  assert.deepStrictEqual(errors, ['resync unavailable'])

  await projection.synchronize()
  assert.strictEqual(requests, 3)
  assert.deepStrictEqual(projection.entries(), [{ id: 'a', done: 3 }])
  assert.strictEqual(projection.status().buffered, 0)
})
