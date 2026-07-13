const test = require('node:test')
const assert = require('node:assert/strict')
const {
  responseIsCurrent,
  uniqueNewFiles,
} = require('../renderer/request-state')

test('older generations and different view keys cannot overwrite the current renderer view', () => {
  const current = { generation: 8, viewKey: 'folder:new' }
  assert.strictEqual(responseIsCurrent({ generation: 7, viewKey: 'folder:new' }, current), false)
  assert.strictEqual(responseIsCurrent({ generation: 8, viewKey: 'folder:old' }, current), false)
  assert.strictEqual(responseIsCurrent({ generation: 8, viewKey: 'folder:new' }, current), true)
})

test('pagination append drops ids from earlier pages and duplicates within the new page', () => {
  const appended = uniqueNewFiles(
    [{ id: 'a', name: 'A' }],
    [{ id: 'a', name: 'A again' }, { id: 'b', name: 'B' }, { id: 'b', name: 'B twice' }]
  )
  assert.deepStrictEqual(appended, [{ id: 'b', name: 'B' }])
})
