const test = require('node:test')
const assert = require('node:assert/strict')
const {
  SORT_OPTIONS,
  serverSortFor,
  splitBreadcrumbs,
  sortFiles,
} = require('../renderer/file-browser-controls-state')

const folder = (id, name, extra = {}) => ({ id, name, kind: 'drive#folder', ...extra })
const file = (id, name, extra = {}) => ({ id, name, kind: 'drive#file', ...extra })

test('breadcrumb partition keeps shallow paths inline and collapses only earlier ancestors', () => {
  const root = { id: '', name: '全部文件' }
  const one = { id: 'one', name: '一级' }
  const two = { id: 'two', name: '二级' }
  const three = { id: 'three', name: '三级' }
  const crumbs = [root, one, two, three]

  assert.deepStrictEqual(splitBreadcrumbs([]), { hidden: [], visible: [] })
  assert.deepStrictEqual(splitBreadcrumbs([root, one]), { hidden: [], visible: [root, one] })
  assert.deepStrictEqual(splitBreadcrumbs(crumbs), {
    hidden: [root, one],
    visible: [two, three],
  })
  assert.deepStrictEqual(crumbs, [root, one, two, three], 'input breadcrumb array must not be mutated')
})

test('six public sort options are stable and expose the reviewed labels', () => {
  assert.deepStrictEqual(SORT_OPTIONS.map(({ key, label }) => ({ key, label })), [
    { key: 'nameAsc', label: 'A-Z' },
    { key: 'nameDesc', label: 'Z-A' },
    { key: 'modifiedDesc', label: '更新' },
    { key: 'modifiedAsc', label: '更旧' },
    { key: 'sizeDesc', label: '更大' },
    { key: 'sizeAsc', label: '更小' },
  ])

  const equal = [file('b', 'same', { modified: 2 }), file('a', 'same', { modified: 2 })]
  assert.deepStrictEqual(sortFiles(equal, { order: 'nameAsc', folderFirst: false }).map((item) => item.id), ['b', 'a'])
})

test('name, modified time, and size sort correctly in both directions without mutating input', () => {
  const items = [
    file('b', 'B', { modified: 20, size: 2 }),
    file('a', 'A', { modified: 30, size: 1 }),
    file('c', 'C', { modified: 10, size: 3 }),
  ]
  const before = items.slice()

  assert.deepStrictEqual(sortFiles(items, { order: 'nameAsc', folderFirst: false }).map((item) => item.id), ['a', 'b', 'c'])
  assert.deepStrictEqual(sortFiles(items, { order: 'nameDesc', folderFirst: false }).map((item) => item.id), ['c', 'b', 'a'])
  assert.deepStrictEqual(sortFiles(items, { order: 'modifiedDesc', folderFirst: false }).map((item) => item.id), ['a', 'b', 'c'])
  assert.deepStrictEqual(sortFiles(items, { order: 'modifiedAsc', folderFirst: false }).map((item) => item.id), ['c', 'b', 'a'])
  assert.deepStrictEqual(sortFiles(items, { order: 'sizeDesc', folderFirst: false }).map((item) => item.id), ['c', 'b', 'a'])
  assert.deepStrictEqual(sortFiles(items, { order: 'sizeAsc', folderFirst: false }).map((item) => item.id), ['a', 'b', 'c'])
  assert.deepStrictEqual(items, before)
})

test('folder-first grouping is independent from selected order and can be disabled', () => {
  const items = [
    file('file-a', 'A', { modified: 40 }),
    folder('folder-z', 'Z', { modified: 10 }),
    file('file-b', 'B', { modified: 30 }),
    folder('folder-y', 'Y', { modified: 20 }),
  ]

  assert.deepStrictEqual(
    sortFiles(items, { order: 'modifiedDesc', folderFirst: true }).map((item) => item.id),
    ['folder-y', 'folder-z', 'file-a', 'file-b']
  )
  assert.deepStrictEqual(
    sortFiles(items, { order: 'modifiedDesc', folderFirst: false }).map((item) => item.id),
    ['file-a', 'file-b', 'folder-y', 'folder-z']
  )
})

test('server sort mapping covers every public choice without changing the options contract', () => {
  assert.deepStrictEqual(serverSortFor('nameAsc'), { sort: 'name', sort_direction: 'asc' })
  assert.deepStrictEqual(serverSortFor('nameDesc'), { sort: 'name', sort_direction: 'desc' })
  assert.deepStrictEqual(serverSortFor('modifiedDesc'), { sort: 'modifiedTime', sort_direction: 'desc' })
  assert.deepStrictEqual(serverSortFor('modifiedAsc'), { sort: 'modifiedTime', sort_direction: 'asc' })
  assert.deepStrictEqual(serverSortFor('sizeDesc'), { sort: 'size', sort_direction: 'desc' })
  assert.deepStrictEqual(serverSortFor('sizeAsc'), { sort: 'size', sort_direction: 'asc' })
  assert.strictEqual(serverSortFor('unknown'), null)
  assert.strictEqual(serverSortFor('0'), null, 'sentinel 0 is not a legal sort key')
})

test('server-sorted pages preserve provider order and only apply stable folder-first grouping', () => {
  const providerOrder = [
    file('f2', 'z', { size: 1 }),
    folder('d1', 'a', { size: 99 }),
    file('f1', 'a', { size: 99 }),
    folder('d2', 'z', { size: 1 }),
  ]
  assert.deepStrictEqual(
    sortFiles(providerOrder, { order: 'nameAsc', folderFirst: true, serverSorted: true }).map((item) => item.id),
    ['d1', 'd2', 'f2', 'f1']
  )
  assert.deepStrictEqual(
    sortFiles(providerOrder, { order: 'nameAsc', folderFirst: false, serverSorted: true }).map((item) => item.id),
    ['f2', 'd1', 'f1', 'd2']
  )
})

test('malformed entries and unsupported sort keys use safe defaults', () => {
  const items = [null, file('known', 'Known', { modified: 5 }), { id: 'empty' }]
  assert.doesNotThrow(() => sortFiles(items, { order: 'unknown', folderFirst: false }))
  assert.deepStrictEqual(
    sortFiles(items, { order: 'unknown', folderFirst: false }).map((item) => item && item.id),
    ['known', null, 'empty']
  )
})
