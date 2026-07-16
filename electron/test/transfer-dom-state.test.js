const test = require('node:test')
const assert = require('node:assert')
const { reconcileKeyedRows } = require('../renderer/transfer-dom-state')

class FakeContainer {
  constructor(children = []) { this.children = children }
  replaceChild(next, current) { this.children[this.children.indexOf(current)] = next }
  removeChild(node) { this.children.splice(this.children.indexOf(node), 1) }
  insertBefore(node, current) {
    const previous = this.children.indexOf(node)
    if (previous >= 0) this.children.splice(previous, 1)
    const index = current ? this.children.indexOf(current) : this.children.length
    this.children.splice(index < 0 ? this.children.length : index, 0, node)
  }
}

function node(id, value) { return { id, value } }

test('keyed transfer rows reuse unchanged nodes and only replace, add, or remove affected ids', () => {
  const a = node('a', 1)
  const b = node('b', 1)
  const container = new FakeContainer([a, b])
  const result = reconcileKeyedRows(container, [{ id: 'b', value: 2 }, { id: 'c', value: 1 }], {
    keyFor: (item) => item.id,
    keyFromNode: (item) => item.id,
    render: (item, current) => current && current.value === item.value ? current : node(item.id, item.value),
  })

  assert.deepStrictEqual(result, { created: 1, replaced: 1, removed: 1 })
  assert.deepStrictEqual(container.children.map((item) => [item.id, item.value]), [['b', 2], ['c', 1]])
  assert.notStrictEqual(container.children[0], b)
})
