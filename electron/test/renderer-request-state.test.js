const test = require('node:test')
const assert = require('node:assert/strict')
const {
  responseIsCurrent,
  uniqueNewFiles,
  createLatestTaskRunner,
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

test('latest task runner serializes work and lets an in-flight task observe supersession', async () => {
  let releaseFirst
  let markFirstStarted
  const firstGate = new Promise((resolve) => { releaseFirst = resolve })
  const firstStarted = new Promise((resolve) => { markFirstStarted = resolve })
  const calls = []
  const runLatest = createLatestTaskRunner()
  let firstTicket = 0
  let secondTicket = 0

  const first = runLatest(async ({ ticket, isCurrent }) => {
    firstTicket = ticket
    calls.push('first:start')
    markFirstStarted()
    await firstGate
    calls.push(`first:current=${isCurrent()}`)
  })
  await firstStarted
  assert.strictEqual(runLatest.isCurrent(firstTicket), true)
  const second = runLatest(async ({ ticket, isCurrent }) => {
    secondTicket = ticket
    calls.push(`second:current=${isCurrent()}`)
  })
  assert.strictEqual(runLatest.isCurrent(firstTicket), false, 'supersession is visible before the next task starts')

  releaseFirst()
  await Promise.all([first, second])
  assert.deepStrictEqual(calls, [
    'first:start',
    'first:current=false',
    'second:current=true',
  ])
  assert.strictEqual(runLatest.isCurrent(secondTicket), true)
})

test('latest task runner skips queued work superseded before it starts', async () => {
  let releaseFirst
  let markFirstStarted
  const firstGate = new Promise((resolve) => { releaseFirst = resolve })
  const firstStarted = new Promise((resolve) => { markFirstStarted = resolve })
  const calls = []
  const runLatest = createLatestTaskRunner()
  const first = runLatest(async () => { calls.push('first'); markFirstStarted(); await firstGate })
  await firstStarted
  const skipped = runLatest(async () => { calls.push('skipped') })
  const latest = runLatest(async () => { calls.push('latest') })
  releaseFirst()
  await Promise.all([first, skipped, latest])
  assert.deepStrictEqual(calls, ['first', 'latest'])
})
