const test = require('node:test')
const assert = require('node:assert/strict')

const { reconcileFileNodes, releaseFileThumbnail } = require('../renderer/file-dom-state')

class FakeNode {
  constructor(id, fingerprint) {
    this.dataset = { fileId: id }
    this.fingerprint = fingerprint
  }
}

class FakeContainer {
  constructor(children = []) {
    this.children = children.slice()
  }

  replaceChild(next, current) {
    const index = this.children.indexOf(current)
    assert.notStrictEqual(index, -1)
    this.children[index] = next
  }

  removeChild(node) {
    const index = this.children.indexOf(node)
    assert.notStrictEqual(index, -1)
    this.children.splice(index, 1)
  }

  insertBefore(node, current) {
    const oldIndex = this.children.indexOf(node)
    if (oldIndex !== -1) this.children.splice(oldIndex, 1)
    const nextIndex = current ? this.children.indexOf(current) : this.children.length
    this.children.splice(nextIndex < 0 ? this.children.length : nextIndex, 0, node)
  }
}

function reconcile(container, items, disposed = []) {
  return reconcileFileNodes(container, items, {
    keyFor: (item) => item.id,
    fingerprintFor: (item) => `${item.id}:${item.name}`,
    createNode: (item, key, fingerprint) => new FakeNode(key, fingerprint),
    disposeNode: (node) => disposed.push(node),
  })
}

test('file pagination appends nodes while reusing every unchanged node', () => {
  const container = new FakeContainer()
  reconcile(container, [{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }])
  const [a, b] = container.children

  const result = reconcile(container, [
    { id: 'a', name: 'A' },
    { id: 'b', name: 'B' },
    { id: 'c', name: 'C' },
  ])

  assert.strictEqual(container.children[0], a)
  assert.strictEqual(container.children[1], b)
  assert.deepStrictEqual(result, { created: 1, reused: 2, replaced: 0, removed: 0, moved: 0 })
})

test('file sorting moves keyed nodes without recreating them', () => {
  const container = new FakeContainer()
  reconcile(container, [
    { id: 'a', name: 'A' },
    { id: 'b', name: 'B' },
    { id: 'c', name: 'C' },
  ])
  const byId = new Map(container.children.map((node) => [node.dataset.fileId, node]))

  const result = reconcile(container, [
    { id: 'c', name: 'C' },
    { id: 'a', name: 'A' },
    { id: 'b', name: 'B' },
  ])

  assert.deepStrictEqual(container.children, [byId.get('c'), byId.get('a'), byId.get('b')])
  assert.strictEqual(result.created, 0)
  assert.strictEqual(result.reused, 3)
  assert.ok(result.moved > 0)
})

test('file changes replace only the changed key and dispose removed resources', () => {
  const disposed = []
  const container = new FakeContainer()
  reconcile(container, [{ id: 'a', name: 'A' }, { id: 'b', name: 'B' }], disposed)
  const [a, oldB] = container.children

  const result = reconcile(container, [{ id: 'a', name: 'A' }, { id: 'b', name: 'B2' }], disposed)
  assert.strictEqual(container.children[0], a)
  assert.notStrictEqual(container.children[1], oldB)
  assert.deepStrictEqual(disposed, [oldB])
  assert.strictEqual(result.replaced, 1)

  const currentB = container.children[1]
  const removed = reconcile(container, [{ id: 'b', name: 'B2' }], disposed)
  assert.deepStrictEqual(container.children, [currentB])
  assert.deepStrictEqual(disposed, [oldB, a])
  assert.strictEqual(removed.removed, 1)
})

test('duplicate file keys are rejected before corrupting the projection', () => {
  const container = new FakeContainer()
  assert.throws(() => reconcile(container, [
    { id: 'same', name: 'A' },
    { id: 'same', name: 'B' },
  ]), /duplicate file key/)
})

test('duplicate validation leaves an existing projection untouched', () => {
  const disposed = []
  const container = new FakeContainer()
  reconcile(container, [{ id: 'same', name: 'Original' }], disposed)
  const original = container.children[0]

  assert.throws(() => reconcile(container, [
    { id: 'same', name: 'Changed' },
    { id: 'same', name: 'Duplicate' },
  ], disposed), /duplicate file key/)
  assert.deepStrictEqual(container.children, [original])
  assert.deepStrictEqual(disposed, [])
})

test('thumbnail release revokes blob URLs once and always clears the source', () => {
  const revoked = []
  const thumbnail = {
    src: 'blob:thumbnail',
    getAttribute(name) {
      return name === 'src' ? this.src : null
    },
    removeAttribute(name) {
      if (name === 'src') this.src = ''
    },
  }
  releaseFileThumbnail(thumbnail, { revokeObjectURL: (url) => revoked.push(url) })
  assert.deepStrictEqual(revoked, ['blob:thumbnail'])
  assert.strictEqual(thumbnail.src, '')

  thumbnail.src = 'https://example.invalid/thumbnail.jpg'
  releaseFileThumbnail(thumbnail, { revokeObjectURL: (url) => revoked.push(url) })
  assert.deepStrictEqual(revoked, ['blob:thumbnail'])
  assert.strictEqual(thumbnail.src, '')
})

test('large file projections reuse all stable nodes and replace only changed rows', () => {
  const container = new FakeContainer()
  const files = Array.from({ length: 2000 }, (_, index) => ({ id: `file-${index}`, name: `File ${index}` }))
  reconcile(container, files)
  const stable = container.children[1500]
  const changed = files.map((file, index) => index === 1000 ? { ...file, name: 'Changed' } : file)

  const result = reconcile(container, changed)
  assert.strictEqual(container.children[1500], stable)
  assert.strictEqual(result.reused, 1999)
  assert.strictEqual(result.replaced, 1)
  assert.strictEqual(result.created, 0)
  assert.strictEqual(result.removed, 0)
})
